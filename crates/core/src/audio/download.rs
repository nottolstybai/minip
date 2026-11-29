//! Трек играет, пока докачивается: декодер читает то, что уже пришло, и ждёт остальное.
//!
//! Байты идут во временный файл, а не в память процесса: трек на 320 кбит/с весит
//! 2,4 МБ в минуту, часовой микс — 144 МБ. Свежие данные всё равно лежат в кэше
//! системы, а файл удаляется, как только трек больше не нужен.
//!
//! Ждать здесь можно: читает поток декодера, а не звуковой колбэк (см. `player.rs`).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use crate::Result;

/// Сколько байтов читать из сети за раз.
const CHUNK: usize = 64 * 1024;

#[derive(Default)]
struct State {
    /// Сколько байтов уже в файле.
    have: u64,
    done: bool,
    error: Option<String>,
    /// Трек больше не нужен: читатель не ждёт, загрузка останавливается.
    cancelled: bool,
}

struct Shared {
    file: File,
    #[cfg(test)]
    path: std::path::PathBuf,
    state: Mutex<State>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Отмена загрузки со стороны плеера: будит декодер, если тот ждёт байтов (например,
/// после перемотки за скачанное), и останавливает загрузку. Не держит поток живым.
#[derive(Clone, Default)]
pub struct Cancel(Weak<Shared>);

impl Cancel {
    pub fn cancel(&self) {
        if let Some(shared) = self.0.upgrade() {
            shared.lock().cancelled = true;
            shared.cv.notify_all();
        }
    }
}

/// Читатель потока для декодера. Пока он жив, загрузка идёт; когда трек сменили
/// и декодер выбросили, фоновая загрузка останавливается, а файл удаляется.
pub struct Stream {
    shared: Arc<Shared>,
    len: Option<u64>,
    pos: u64,
}

impl Stream {
    /// Начать загрузку. Возвращается сразу после ответа сервера, тело качается в фоне.
    /// Ответы 4xx/5xx агент сам превращает в ошибку.
    pub fn open(url: &str) -> Result<Self> {
        let resp = crate::http::media_agent().get(url).call()?;
        let len = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        Self::spawn(resp.into_body().into_reader(), len)
    }

    /// Качать из `body` в фоновом потоке.
    fn spawn(body: impl Read + Send + 'static, len: Option<u64>) -> Result<Self> {
        let (file, _path) = temp_file()?;
        let shared = Arc::new(Shared {
            file,
            #[cfg(test)]
            path: _path,
            state: Mutex::default(),
            cv: Condvar::new(),
        });
        let bg = shared.clone();
        std::thread::Builder::new()
            .name("download".into())
            .spawn(move || download(bg, body))?;
        Ok(Self {
            shared,
            len,
            pos: 0,
        })
    }

    pub fn byte_len(&self) -> Option<u64> {
        self.len
    }

    pub fn canceller(&self) -> Cancel {
        Cancel(Arc::downgrade(&self.shared))
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let have = {
            let mut st = self.shared.lock();
            // Ждём, пока байты по нашей позиции докачаются (или загрузка кончится).
            while st.have <= self.pos && !st.done && !st.cancelled {
                st = self
                    .shared
                    .cv
                    .wait(st)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if st.cancelled {
                return Err(io::Error::other("трек отменён"));
            }
            if self.pos >= st.have {
                return match &st.error {
                    Some(e) => Err(io::Error::other(format!("загрузка оборвалась: {e}"))),
                    None => Ok(0),
                };
            }
            st.have
        };
        // Читаем без замка: эти байты уже записаны и больше не меняются.
        let n = (buf.len() as u64).min(have - self.pos) as usize;
        let n = read_at(&self.shared.file, &mut buf[..n], self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Stream {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
            SeekFrom::End(d) => {
                let len = self
                    .len
                    .ok_or_else(|| io::Error::other("длина потока неизвестна"))?;
                len.checked_add_signed(d)
            }
        };
        self.pos = new.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "позиция до начала потока")
        })?;
        Ok(self.pos)
    }
}

/// Поток загрузки: дописывает тело в файл и будит читателя после каждого куска.
fn download(shared: Arc<Shared>, mut body: impl Read) {
    let mut chunk = vec![0u8; CHUNK];
    loop {
        // Читателя больше нет или трек отменили: качать незачем.
        if Arc::strong_count(&shared) == 1 {
            return;
        }
        let have = {
            let st = shared.lock();
            if st.cancelled {
                return;
            }
            st.have
        };
        let res = match body.read(&mut chunk) {
            Ok(n) => write_all_at(&shared.file, &chunk[..n], have).map(|()| n),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => Err(e),
        };
        let mut st = shared.lock();
        match res {
            Ok(0) => st.done = true,
            Ok(n) => st.have += n as u64,
            Err(e) => {
                st.error = Some(e.to_string());
                st.done = true;
            }
        }
        let done = st.done;
        drop(st);
        shared.cv.notify_all();
        if done {
            return;
        }
    }
}

/// Временный файл, который исчезнет сам, когда его закроют (или упадёт процесс).
fn temp_file() -> io::Result<(File, std::path::PathBuf)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "{}-{}-{}.part",
        crate::APP_NAME,
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_DELETE_ON_CLOSE,
        };
        // Система удалит файл, когда закроется последний дескриптор.
        opts.custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0);
        // Держать в памяти и не сбрасывать на диск без нужды: иначе каждый трек
        // пишется на диск перед тем, как его удалить.
        opts.attributes(FILE_ATTRIBUTE_TEMPORARY.0);
    }
    let file = opts.open(&path)?;
    // На Unix открытый файл можно удалить сразу: место освободится после закрытия.
    #[cfg(unix)]
    std::fs::remove_file(&path)?;
    Ok((file, path))
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(f, buf, at)
}

#[cfg(unix)]
fn write_all_at(f: &File, buf: &[u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(f, buf, at)
}

#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(f, buf, at)
}

#[cfg(windows)]
fn write_all_at(f: &File, mut buf: &[u8], mut at: u64) -> io::Result<()> {
    while !buf.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(f, buf, at)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Тело ответа, которое отдаёт куски по команде теста, а потом конец или ошибку.
    struct Body(mpsc::Receiver<io::Result<Vec<u8>>>);

    impl Read for Body {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.0.recv() {
                Ok(Ok(chunk)) => {
                    buf[..chunk.len()].copy_from_slice(&chunk);
                    Ok(chunk.len())
                }
                Ok(Err(e)) => Err(e),
                Err(_) => Ok(0),
            }
        }
    }

    #[test]
    fn reader_waits_for_bytes_and_seeks_within_them() {
        let (tx, rx) = mpsc::channel();
        let mut s = Stream::spawn(Body(rx), Some(6)).unwrap();
        let reader = std::thread::spawn(move || {
            let mut out = [0u8; 6];
            s.read_exact(&mut out).unwrap();
            s.seek(SeekFrom::End(-2)).unwrap();
            let mut tail = Vec::new();
            s.read_to_end(&mut tail).unwrap();
            (out, tail)
        });
        // Читатель уже ждёт: байты приходят по частям.
        tx.send(Ok(b"abc".to_vec())).unwrap();
        tx.send(Ok(b"def".to_vec())).unwrap();
        drop(tx);
        let (out, tail) = reader.join().unwrap();
        assert_eq!(&out, b"abcdef");
        assert_eq!(tail, b"ef");
    }

    #[test]
    fn broken_download_is_an_error_not_a_short_track() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(b"abc".to_vec())).unwrap();
        tx.send(Err(io::Error::other("сброс соединения"))).unwrap();
        let mut s = Stream::spawn(Body(rx), None).unwrap();
        let mut buf = Vec::new();
        let err = s.read_to_end(&mut buf).unwrap_err();
        assert_eq!(buf, b"abc");
        assert!(err.to_string().contains("сброс соединения"), "{err}");
    }

    #[test]
    fn cancel_wakes_a_waiting_reader() {
        let (_tx, rx) = mpsc::channel::<io::Result<Vec<u8>>>();
        let mut s = Stream::spawn(Body(rx), None).unwrap();
        let cancel = s.canceller();
        let reader = std::thread::spawn(move || s.read(&mut [0u8; 4]));
        std::thread::sleep(std::time::Duration::from_millis(50));
        cancel.cancel();
        assert!(
            reader.join().unwrap().is_err(),
            "читатель не должен ждать вечно"
        );
    }

    #[test]
    fn temp_file_is_gone_when_the_track_is() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(b"abc".to_vec())).unwrap();
        drop(tx);
        let mut s = Stream::spawn(Body(rx), None).unwrap();
        let path = s.shared.path.clone();
        s.read_to_end(&mut Vec::new()).unwrap();
        drop(s);
        // Поток загрузки отпускает файл, когда видит, что читателя нет.
        for _ in 0..100 {
            if !path.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("временный файл остался: {}", path.display());
    }
}
