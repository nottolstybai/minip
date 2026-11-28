//! Трек играет, пока докачивается: декодер читает то, что уже пришло, и ждёт остальное.
//! mp3 на 320 кбит/с весит около 10 МБ, поэтому держим его целиком в памяти.
//!
//! Ждать здесь можно: читает поток декодера, а не звуковой колбэк (см. `player.rs`).

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use crate::Result;

/// Больше этого заранее не резервируем, даже если сервер обещает: защита от
/// абсурдного Content-Length.
const MAX_RESERVE: u64 = 64 * 1024 * 1024;

#[derive(Default)]
struct State {
    data: Vec<u8>,
    done: bool,
    error: Option<String>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Читатель потока для декодера. Пока он жив, загрузка идёт; когда трек сменили
/// и декодер выбросили, фоновая загрузка останавливается сама.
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
    fn spawn(mut body: impl Read + Send + 'static, len: Option<u64>) -> Result<Self> {
        let shared = Arc::new(Shared::default());
        shared
            .lock()
            .data
            .reserve(len.unwrap_or(0).min(MAX_RESERVE) as usize);
        let bg = shared.clone();
        std::thread::Builder::new()
            .name("download".into())
            .spawn(move || {
                let mut chunk = vec![0u8; 64 * 1024];
                loop {
                    // Читателя больше нет: трек сменили, качать незачем.
                    if Arc::strong_count(&bg) == 1 {
                        return;
                    }
                    let res = body.read(&mut chunk);
                    let mut st = bg.lock();
                    match res {
                        Ok(0) => st.done = true,
                        Ok(n) => st.data.extend_from_slice(&chunk[..n]),
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            st.error = Some(e.to_string());
                            st.done = true;
                        }
                    }
                    let done = st.done;
                    drop(st);
                    bg.cv.notify_all();
                    if done {
                        return;
                    }
                }
            })?;
        Ok(Self {
            shared,
            len,
            pos: 0,
        })
    }

    pub fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut st = self.shared.lock();
        // Ждём, пока байты по нашей позиции докачаются (или загрузка кончится).
        while (st.data.len() as u64) <= self.pos && !st.done {
            st = self
                .shared
                .cv
                .wait(st)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let have = st.data.len() as u64;
        if self.pos >= have {
            return match &st.error {
                Some(e) => Err(io::Error::other(format!("загрузка оборвалась: {e}"))),
                None => Ok(0),
            };
        }
        let start = self.pos as usize;
        let n = buf.len().min(st.data.len() - start);
        buf[..n].copy_from_slice(&st.data[start..start + n]);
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
}
