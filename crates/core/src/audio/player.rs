//! Воспроизведение без ожиданий в звуковом колбэке.
//!
//! У каждого трека свой поток декодера: он читает загрузку (и может ждать сеть)
//! и кладёт готовые семплы в кольцо без блокировок. Звуковой колбэк только забирает
//! их оттуда, а если там пусто, играет тишину. Пауза, громкость, перемотка и смена
//! трека — атомарные флаги: ни интерфейс, ни звук никого не ждут.
//!
//! Звуковое устройство живёт в своём потоке: на macOS поток звука нельзя передавать
//! между потоками.

use std::num::NonZero;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use rodio::mixer::Mixer;
use rodio::{Decoder, Source};

use super::download::Stream;
use super::spectrum::SampleRing;
use crate::{Error, Result};

/// Сколько звука держит кольцо между декодером и колбэком.
const BUFFER: Duration = Duration::from_millis(500);
/// mp3 бывает только моно и стерео; запас на всякий случай.
const MAX_CHANNELS: usize = 8;
const NO_SEEK: u64 = u64::MAX;
/// Сколько семплов декодер готовит за раз.
const CHUNK: usize = 2048;

/// Трек, готовый к воспроизведению: поток открыт, декодер разобрал заголовок.
pub struct Loaded {
    decoder: Decoder<Stream>,
}

/// Общие флаги трека: их пишут интерфейс и декодер, читает колбэк.
struct Control {
    stop: AtomicBool,
    paused: AtomicBool,
    /// Сколько кадров отдано звуковой карте: это позиция трека.
    played: AtomicU64,
    /// Куда перемотать, в кадрах; NO_SEEK — никуда.
    seek: AtomicU64,
    /// Декодер просит колбэк выбросить всё из кольца (перед перемоткой).
    flush: AtomicBool,
    /// Декодер дошёл до конца файла.
    decoded: AtomicBool,
}

struct Current {
    ctrl: Arc<Control>,
    rate: u32,
}

pub struct Player {
    mixer: Mixer,
    current: Mutex<Option<Current>>,
    /// Громкость 0..1 как биты f32: общая для всех треков.
    volume: Arc<AtomicU32>,
    ring: Arc<SampleRing>,
    /// Пока отправитель жив, поток устройства держит звуковую карту открытой.
    _device: mpsc::Sender<()>,
}

impl Player {
    /// Открыть звуковое устройство по умолчанию. `on_device_error` зовётся из потока
    /// звука, если устройство пропало или сменилось: тогда плеер надо открыть заново.
    pub fn new(on_device_error: impl Fn(String) + Send + 'static) -> Result<Self> {
        let (mixer_tx, mixer_rx) = mpsc::channel();
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("audio-device".into())
            .spawn(move || {
                let sink = rodio::DeviceSinkBuilder::from_default_device()
                    .and_then(|b| {
                        b.with_error_callback(move |e| on_device_error(e.to_string()))
                            .open_stream()
                    })
                    // Устройство по умолчанию не открылось с нашими настройками: пусть rodio
                    // переберёт варианты сам (без уведомлений об ошибках, но со звуком).
                    .or_else(|_| rodio::DeviceSinkBuilder::open_default_sink());
                match sink {
                    Ok(mut sink) => {
                        sink.log_on_drop(false);
                        let _ = mixer_tx.send(Ok(sink.mixer().clone()));
                        // Ждём, пока Player не выбросят: recv вернёт ошибку.
                        let _ = keep_rx.recv();
                    }
                    Err(e) => {
                        let _ = mixer_tx.send(Err(e.to_string()));
                    }
                }
            })?;
        let mixer = mixer_rx
            .recv()
            .map_err(|_| Error::audio("звук: поток устройства упал"))?
            .map_err(|e| Error::audio(format!("звук: не открылось устройство: {e}")))?;
        Ok(Self {
            mixer,
            current: Mutex::default(),
            volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            ring: Arc::default(),
            _device: keep_tx,
        })
    }

    /// Открыть поток и разобрать заголовок. Ждёт первых байтов: звать в фоне.
    pub fn load(url: &str) -> Result<Loaded> {
        let stream = Stream::open(url)?;
        let mut builder = Decoder::builder()
            .with_seekable(true)
            .with_coarse_seek(true);
        if let Some(len) = stream.byte_len() {
            builder = builder.with_byte_len(len);
        }
        let decoder = builder
            .with_data(stream)
            .build()
            .map_err(|e| Error::audio(format!("декодер: {e}")))?;
        Ok(Loaded { decoder })
    }

    /// Заменить текущий трек загруженным и играть. Не ждёт ничего.
    /// `on_end` зовётся из звукового потока, когда трек доиграл (или его загрузка
    /// оборвалась); при смене трека — нет. В нём можно только отправить сообщение.
    pub fn play(&self, track: Loaded, on_end: impl FnOnce() + Send + 'static) -> Result<()> {
        let decoder = track.decoder;
        let channels = decoder.channels();
        let rate = decoder.sample_rate();
        if usize::from(channels.get()) > MAX_CHANNELS {
            return Err(Error::audio(format!(
                "звук: {channels} каналов не поддерживается"
            )));
        }
        let capacity =
            (rate.get() as f32 * BUFFER.as_secs_f32()) as usize * usize::from(channels.get());
        let (tx, rx) = rtrb::RingBuffer::new(capacity);
        let ctrl = Arc::new(Control {
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            played: AtomicU64::new(0),
            seek: AtomicU64::new(NO_SEEK),
            flush: AtomicBool::new(false),
            decoded: AtomicBool::new(false),
        });

        let dc = ctrl.clone();
        std::thread::Builder::new()
            .name("decoder".into())
            .spawn(move || decode(decoder, tx, &dc, rate.get()))?;
        self.mixer.add(Output {
            rx,
            ctrl: ctrl.clone(),
            channels,
            rate,
            frame: [0.0; MAX_CHANNELS],
            pos: usize::from(channels.get()),
            volume: self.volume.clone(),
            ring: self.ring.clone(),
            batch: Vec::with_capacity(512),
            on_end: Some(Box::new(on_end)),
        });
        let old = self.lock().replace(Current {
            ctrl,
            rate: rate.get(),
        });
        if let Some(old) = old {
            // Старый трек сам уйдёт из микшера на следующем семпле, его декодер — следом.
            old.ctrl.stop.store(true, Release);
        }
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Current>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, f: impl FnOnce(&Current) -> T) -> Option<T> {
        self.lock().as_ref().map(f)
    }

    pub fn pause(&self) {
        self.with(|c| c.ctrl.paused.store(true, Relaxed));
    }

    pub fn resume(&self) {
        self.with(|c| c.ctrl.paused.store(false, Relaxed));
    }

    pub fn position(&self) -> Duration {
        self.with(|c| {
            Duration::from_secs_f64(c.ctrl.played.load(Relaxed) as f64 / f64::from(c.rate))
        })
        .unwrap_or_default()
    }

    /// Перемотать. Не ждёт: декодер перемотает у себя, позиция обновится, когда звук
    /// с нового места пойдёт в колбэк.
    pub fn seek(&self, to: Duration) {
        self.with(|c| {
            c.ctrl
                .seek
                .store((to.as_secs_f64() * f64::from(c.rate)) as u64, Release)
        });
    }

    /// Громкость 0..1.
    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
    }

    /// Семплы для визуализатора.
    pub fn samples(&self) -> Arc<SampleRing> {
        self.ring.clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(c) = self.lock().take() {
            c.ctrl.stop.store(true, Release);
        }
    }
}

/// Поток декодера: читает трек и наполняет кольцо. Ждать сеть здесь можно.
fn decode(mut dec: Decoder<Stream>, mut tx: rtrb::Producer<f32>, ctrl: &Control, rate: u32) {
    let mut buf: Vec<f32> = Vec::with_capacity(CHUNK);
    let nap = || std::thread::sleep(Duration::from_millis(5));
    while !ctrl.stop.load(Acquire) {
        let seek = ctrl.seek.swap(NO_SEEK, AcqRel);
        if seek != NO_SEEK {
            // Колбэк выбрасывает из кольца звук со старого места; пока он этого не
            // сделал, новое класть нельзя.
            ctrl.flush.store(true, Release);
            while ctrl.flush.load(Acquire) && !ctrl.stop.load(Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            buf.clear();
            // Ошибку перемотки (например, за конец) не считаем бедой: играем дальше.
            let _ = dec.try_seek(Duration::from_secs_f64(seek as f64 / f64::from(rate)));
            // Кольцо пустое, колбэк сейчас позицию не двигает: пишем её сами.
            ctrl.played.store(seek, Release);
            ctrl.decoded.store(false, Release);
            continue;
        }
        if buf.is_empty() {
            if ctrl.decoded.load(Relaxed) {
                // Трек декодирован целиком; ждём перемотки назад или конца.
                nap();
                continue;
            }
            buf.extend(dec.by_ref().take(CHUNK));
            if buf.is_empty() {
                ctrl.decoded.store(true, Release);
                continue;
            }
        }
        let pushed = tx.push_partial_slice(&buf).0.len();
        buf.drain(..pushed);
        if pushed == 0 {
            // Кольцо полное: звук играет медленнее, чем мы декодируем.
            nap();
        }
    }
}

/// Источник для микшера: отдаёт кадры из кольца, в паузе и при нехватке — тишину.
/// Работает в звуковом колбэке, поэтому только атомики и кольцо без блокировок.
struct Output {
    rx: rtrb::Consumer<f32>,
    ctrl: Arc<Control>,
    channels: NonZero<u16>,
    rate: NonZero<u32>,
    /// Текущий кадр; семплы отдаются по одному, кадр берётся целиком, чтобы
    /// пауза или нехватка не перепутали левый и правый каналы.
    frame: [f32; MAX_CHANNELS],
    pos: usize,
    volume: Arc<AtomicU32>,
    ring: Arc<SampleRing>,
    batch: Vec<f32>,
    on_end: Option<Box<dyn FnOnce() + Send>>,
}

impl Output {
    /// Взять следующий кадр. false — трек кончился или его сменили.
    fn next_frame(&mut self) -> bool {
        let ctrl = &*self.ctrl;
        if ctrl.stop.load(Relaxed) {
            return false;
        }
        if ctrl.flush.load(Acquire) {
            let n = self.rx.slots();
            if let Ok(chunk) = self.rx.read_chunk(n) {
                chunk.commit_all();
            }
            ctrl.flush.store(false, Release);
        }
        let channels = usize::from(self.channels.get());
        let frame = &mut self.frame[..channels];
        // Сначала «декодер закончил», потом «что в кольце»: в обратном порядке можно
        // принять последний кусок трека за конец.
        let decoded = ctrl.decoded.load(Acquire);
        if ctrl.paused.load(Relaxed) || self.rx.slots() < channels {
            if decoded && !ctrl.paused.load(Relaxed) {
                if let Some(on_end) = self.on_end.take() {
                    on_end();
                }
                return false;
            }
            frame.fill(0.0);
            return true;
        }
        let volume = f32::from_bits(self.volume.load(Relaxed));
        let mut mono = 0.0;
        for s in frame.iter_mut() {
            let v = self.rx.pop().unwrap_or(0.0);
            mono += v;
            *s = v * volume;
        }
        ctrl.played.fetch_add(1, Relaxed);
        self.batch.push(mono / channels as f32);
        // Спектр берёт звук до громкости: полоски не зависят от ползунка.
        if self.batch.len() >= 256
            && (self.ring.push(&self.batch, self.rate.get()) || self.batch.len() >= 4096)
        {
            self.batch.clear();
        }
        true
    }
}

impl Iterator for Output {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= usize::from(self.channels.get()) {
            if !self.next_frame() {
                return None;
            }
            self.pos = 0;
        }
        let s = self.frame[self.pos];
        self.pos += 1;
        Some(s)
    }
}

impl Source for Output {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
