//! Воспроизведение без ожиданий и без выделения памяти в звуковом колбэке.
//!
//! В микшере один постоянный источник [`Output`] на всё время жизни плеера: он не
//! кончается, поэтому rodio не пересоздаёт ресемплер на границе треков. Треки приходят
//! к нему через очередь без блокировок, а отыгранные уходят обратно через другую,
//! чтобы их память освобождалась не в колбэке.
//!
//! У каждого трека свой поток декодера ([`Decode`]): он читает загрузку (и может
//! ждать сеть), приводит звук к формату устройства и кладёт его в кольцо. Колбэк
//! только забирает готовые кадры, а если их нет — играет тишину. Пауза, громкость,
//! перемотка и смена трека — атомарные флаги: ни интерфейс, ни звук никого не ждут.
//!
//! Звуковое устройство живёт в своём потоке: на macOS поток звука нельзя передавать
//! между потоками.

use std::panic::AssertUnwindSafe;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use rodio::source::UniformSourceIterator;
use rodio::{ChannelCount, Decoder, SampleRate, Source};

use super::download::{Cancel, Stream};
use super::ring::SampleRing;
use crate::{Error, Result};

/// Сколько звука держит кольцо между декодером и колбэком.
const BUFFER: Duration = Duration::from_millis(500);
/// Сколько семплов декодер готовит за раз.
const CHUNK: usize = 4096;
/// Сколько спать декодеру, когда кольцо полное или трек уже декодирован: за это
/// время полное кольцо на 500 мс не успеет опустеть.
const NAP: Duration = Duration::from_millis(100);
/// Ожидание колбэка во время перемотки: он отвечает за один свой период (~10 мс).
const NAP_SEEK: Duration = Duration::from_millis(2);
/// Больше каналов колбэк не умеет: кадр лежит в массиве этой длины.
const MAX_CHANNELS: usize = 8;
/// Значение [`Control::seek`], когда перемотки нет.
const NO_SEEK: u64 = u64::MAX;
/// Столько семплов копится для спектра, прежде чем уйти в кольцо визуализатора.
const TAP_BATCH: usize = 256;
/// Если интерфейс держит кольцо визуализатора, копим, но не больше этого.
const TAP_MAX: usize = 4096;
/// Постоянная времени, с которой колбэк подтягивает громкость к новой, в секундах:
/// быстрее уха, но без щелчка.
const GAIN_RAMP: f32 = 0.005;

/// Трек, готовый к воспроизведению: поток открыт, декодер разобрал заголовок.
pub struct Loaded {
    decoder: Decoder<Stream>,
    cancel: Cancel,
}

/// С какого места и в каком состоянии начать трек.
#[derive(Debug, Clone, Copy, Default)]
pub struct Start {
    pub at: Duration,
    pub paused: bool,
}

/// Флаги трека: их пишут интерфейс и декодер, читает колбэк.
struct Control {
    /// Трек сменили или остановили: колбэк его выбрасывает, декодер выходит.
    stop: AtomicBool,
    paused: AtomicBool,
    /// Сколько кадров отдано звуковой карте: это позиция трека.
    played: AtomicU64,
    /// Куда перемотать, в кадрах; NO_SEEK — никуда.
    seek: AtomicU64,
    /// Перемотка запрошена, но ещё не сделана: позиция пока — `target`.
    seeking: AtomicBool,
    target: AtomicU64,
    /// Декодер просит колбэк выбросить всё из кольца (перед перемоткой).
    flush: AtomicBool,
    /// Декодер дошёл до конца файла.
    decoded: AtomicBool,
    /// Колбэк отыграл всё до конца.
    ended: AtomicBool,
    /// Будит декодер, если тот ждёт байтов загрузки, и останавливает её.
    cancel: Cancel,
}

impl Control {
    fn new(start: Start, rate: SampleRate, cancel: Cancel) -> Self {
        // Начать не с начала — это перемотка, которую декодер сделает первым делом.
        let at = (start.at.as_secs_f64() * f64::from(rate.get())) as u64;
        Self {
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(start.paused),
            played: AtomicU64::new(0),
            seek: AtomicU64::new(if at > 0 { at } else { NO_SEEK }),
            seeking: AtomicBool::new(at > 0),
            target: AtomicU64::new(at),
            flush: AtomicBool::new(false),
            decoded: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            cancel,
        }
    }

    fn stop(&self) {
        self.stop.store(true, Release);
        self.cancel.cancel();
    }
}

/// Трек в руках колбэка.
struct Track {
    rx: rtrb::Consumer<f32>,
    ctrl: Arc<Control>,
}

/// Общее для всех треков.
struct Shared {
    /// Считать ли спектр: когда окно скрыто, визуализатору семплы не нужны.
    analyze: AtomicBool,
    ring: SampleRing,
    /// Множитель громкости, биты f32. Колбэк подтягивается к нему плавно.
    gain: AtomicU32,
}

impl Shared {
    fn new(analyze: bool) -> Self {
        Self {
            analyze: AtomicBool::new(analyze),
            ring: SampleRing::default(),
            gain: AtomicU32::new(1.0_f32.to_bits()),
        }
    }
}

pub struct Player {
    /// Новые треки для колбэка.
    tracks: Mutex<rtrb::Producer<Track>>,
    /// Отыгранные треки от колбэка: освобождаем их здесь, а не в звуковом потоке.
    trash: Mutex<rtrb::Consumer<Track>>,
    current: Mutex<Option<Arc<Control>>>,
    shared: Arc<Shared>,
    channels: ChannelCount,
    rate: SampleRate,
    /// Пока отправитель жив, поток устройства держит звуковую карту открытой.
    _device: mpsc::Sender<()>,
}

impl Player {
    /// Открыть звуковое устройство по умолчанию. `on_device_lost` зовётся из звукового
    /// потока, если устройство пропало или его поток больше не годится (выдернули
    /// наушники, сменили устройство по умолчанию): тогда плеер надо открыть заново.
    pub fn new(on_device_lost: impl Fn() + Send + 'static) -> Result<Self> {
        let shared = Arc::new(Shared::new(true));
        let (tracks_tx, tracks_rx) = rtrb::RingBuffer::new(4);
        let (trash_tx, trash_rx) = rtrb::RingBuffer::new(8);
        let (format_tx, format_rx) = mpsc::channel();
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        let out_shared = shared.clone();
        std::thread::Builder::new()
            .name("audio-device".into())
            .spawn(move || {
                let sink = rodio::DeviceSinkBuilder::from_default_device()
                    .and_then(|b| {
                        b.with_error_callback(move |e: rodio::CpalError| {
                            // Перегрузка процессора (Xrun) или «маршрут сменился, поток жив»
                            // переоткрытия не требуют.
                            if matches!(
                                e.kind(),
                                rodio::CpalErrorKind::DeviceNotAvailable
                                    | rodio::CpalErrorKind::StreamInvalidated
                            ) {
                                on_device_lost();
                            }
                        })
                        .open_stream()
                    })
                    // Не открылось с нашими настройками: пусть rodio переберёт варианты сам
                    // (без уведомлений о потере устройства, но со звуком).
                    .or_else(|_| rodio::DeviceSinkBuilder::open_default_sink());
                match sink {
                    Ok(mut sink) => {
                        sink.log_on_drop(false);
                        let (channels, rate) =
                            (sink.config().channel_count(), sink.config().sample_rate());
                        sink.mixer()
                            .add(Output::new(tracks_rx, trash_tx, out_shared, channels, rate));
                        let _ = format_tx.send(Ok((channels, rate)));
                        // Ждём, пока Player не выбросят: recv вернёт ошибку.
                        let _ = keep_rx.recv();
                    }
                    Err(e) => {
                        let _ = format_tx.send(Err(e.to_string()));
                    }
                }
            })?;
        let (channels, rate) = format_rx
            .recv()
            .map_err(|_| Error::audio("звук: поток устройства упал"))?
            .map_err(|e| Error::audio(format!("звук: не открылось устройство: {e}")))?;
        if usize::from(channels.get()) > MAX_CHANNELS {
            return Err(Error::audio(format!(
                "звук: устройство на {channels} каналов не поддерживается"
            )));
        }
        Ok(Self {
            tracks: Mutex::new(tracks_tx),
            trash: Mutex::new(trash_rx),
            current: Mutex::default(),
            shared,
            channels,
            rate,
            _device: keep_tx,
        })
    }

    /// Открыть поток и разобрать заголовок. Ждёт первых байтов: звать в фоне.
    pub fn load(url: &str) -> Result<Loaded> {
        let stream = Stream::open(url)?;
        let cancel = stream.canceller();
        // Перемотка точная: файл качается целиком, искать кадр по нему быстро.
        let mut builder = Decoder::builder().with_seekable(true);
        if let Some(len) = stream.byte_len() {
            builder = builder.with_byte_len(len);
        }
        let decoder = builder
            .with_data(stream)
            .build()
            .map_err(|e| Error::audio(format!("декодер: {e}")))?;
        Ok(Loaded { decoder, cancel })
    }

    /// Заменить текущий трек загруженным и играть с `start`. Не ждёт ничего.
    /// `on_end` зовётся из потока декодера, когда трек доиграл до конца (или его
    /// загрузка оборвалась); при смене или остановке трека — нет.
    pub fn play(
        &self,
        track: Loaded,
        start: Start,
        on_end: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        self.empty_trash();
        let src = UniformSourceIterator::new(track.decoder, self.channels, self.rate);
        let samples = (self.rate.get() as f32 * BUFFER.as_secs_f32()) as usize
            * usize::from(self.channels.get());
        let (tx, rx) = rtrb::RingBuffer::new(samples);
        let ctrl = Arc::new(Control::new(start, self.rate, track.cancel));
        if self
            .tracks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Track {
                rx,
                ctrl: ctrl.clone(),
            })
            .is_err()
        {
            return Err(Error::audio("звук: устройство не отвечает"));
        }
        let mut decode = Decode::new(src, tx, ctrl.clone(), self.rate);
        std::thread::Builder::new()
            .name("decoder".into())
            .spawn(move || {
                // Упавший декодер — тоже конец трека: пусть играет следующий.
                if std::panic::catch_unwind(AssertUnwindSafe(|| decode.run())).unwrap_or(true) {
                    on_end();
                }
            })?;
        self.stop();
        *self.lock() = Some(ctrl);
        Ok(())
    }

    /// Остановить текущий трек (например, пока грузится следующий).
    pub fn stop(&self) {
        if let Some(c) = self.lock().take() {
            c.stop();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Arc<Control>>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Освободить отыгранные треки (кольцо и поток), которые вернул колбэк.
    fn empty_trash(&self) {
        let mut trash = self.trash.lock().unwrap_or_else(PoisonError::into_inner);
        while trash.pop().is_ok() {}
    }

    pub fn set_paused(&self, paused: bool) {
        if let Some(c) = &*self.lock() {
            c.paused.store(paused, Relaxed);
        }
    }

    pub fn position(&self) -> Duration {
        let frames = self.lock().as_ref().map_or(0, |c| {
            if c.seeking.load(Acquire) {
                c.target.load(Relaxed)
            } else {
                c.played.load(Relaxed)
            }
        });
        Duration::from_secs_f64(frames as f64 / f64::from(self.rate.get()))
    }

    /// Перемотать. Не ждёт: декодер перемотает у себя.
    pub fn seek(&self, to: Duration) {
        if let Some(c) = &*self.lock() {
            let frames = (to.as_secs_f64() * f64::from(self.rate.get())) as u64;
            c.target.store(frames, Relaxed);
            c.seeking.store(true, Release);
            c.seek.store(frames, Release);
        }
    }

    /// Считать ли спектр. Выключать, когда визуализатор не виден.
    pub fn set_analysis(&self, on: bool) {
        self.shared.analyze.store(on, Relaxed);
    }

    /// Громкость от 0 до 1.
    pub fn set_volume(&self, level: f32) {
        self.shared.gain.store(gain_for(level).to_bits(), Relaxed);
    }

    /// Семплы для визуализатора.
    pub fn samples(&self) -> &SampleRing {
        &self.shared.ring
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Множитель звука для громкости от 0 до 1. Слух чувствует громкость по логарифму,
/// поэтому множитель — куб уровня: половина — около −18 дБ, ноль — тишина. Громче
/// исходного не бывает.
fn gain_for(level: f32) -> f32 {
    let level = level.clamp(0.0, 1.0);
    level * level * level
}

/// Что делать потоку декодера после шага.
#[derive(Debug, PartialEq)]
enum Step {
    /// Есть ещё работа: сразу следующий шаг.
    Busy,
    /// Ждать: кольцо полное, трек декодирован или колбэк ещё не ответил.
    Wait(Duration),
    /// Выйти; true — трек доиграл до конца.
    Exit(bool),
}

/// Декодер трека: читает источник и наполняет кольцо. Ждать сеть здесь можно.
struct Decode<S: Source> {
    src: UniformSourceIterator<S>,
    tx: rtrb::Producer<f32>,
    ctrl: Arc<Control>,
    rate: SampleRate,
    buf: Vec<f32>,
    /// Идёт перемотка на этот кадр: ждём, пока колбэк очистит кольцо.
    seeking: Option<u64>,
}

impl<S: Source> Decode<S> {
    fn new(
        src: UniformSourceIterator<S>,
        tx: rtrb::Producer<f32>,
        ctrl: Arc<Control>,
        rate: SampleRate,
    ) -> Self {
        Self {
            src,
            tx,
            ctrl,
            rate,
            buf: Vec::with_capacity(CHUNK),
            seeking: None,
        }
    }

    /// true — трек доиграл до конца, false — его сменили или остановили.
    fn run(&mut self) -> bool {
        loop {
            match self.step() {
                Step::Busy => {}
                Step::Wait(d) => std::thread::sleep(d),
                Step::Exit(ended) => return ended,
            }
        }
    }

    fn step(&mut self) -> Step {
        let ctrl = &*self.ctrl;
        // Колбэк выбросил трек (или плеер закрыт): выходим, кольцо освободим мы.
        if ctrl.stop.load(Acquire) || self.tx.is_abandoned() {
            return Step::Exit(false);
        }
        if ctrl.ended.load(Acquire) {
            return Step::Exit(true);
        }
        if let Some(target) = self.seeking {
            if ctrl.flush.load(Acquire) {
                return Step::Wait(NAP_SEEK);
            }
            // Кольцо пустое, колбэк сейчас позицию не двигает: пишем её сами.
            // Не вышло перемотать — играем дальше с того же места.
            let to = Duration::from_secs_f64(target as f64 / f64::from(self.rate.get()));
            if self.src.try_seek(to).is_ok() {
                ctrl.played.store(target, Relaxed);
            }
            self.seeking = None;
            ctrl.seeking.store(false, Release);
            return Step::Busy;
        }
        let target = ctrl.seek.swap(NO_SEEK, AcqRel);
        if target != NO_SEEK {
            // Сначала снять «декодирован до конца», потом просить очистить кольцо:
            // иначе колбэк увидит пустое кольцо и законченный трек и решит, что всё.
            ctrl.decoded.store(false, Release);
            ctrl.flush.store(true, Release);
            self.buf.clear();
            self.seeking = Some(target);
            return Step::Wait(NAP_SEEK);
        }
        if self.buf.is_empty() {
            if ctrl.decoded.load(Relaxed) {
                // Ждём перемотки назад, конца трека или смены.
                return Step::Wait(NAP);
            }
            // Целое число кадров: после перемотки кусок выбрасывается, и кольцо
            // должно начаться с первого канала, иначе на 5.1 каналы съедут.
            let channels = usize::from(self.src.channels().get());
            self.buf
                .extend(self.src.by_ref().take(CHUNK / channels * channels));
            if self.buf.is_empty() {
                ctrl.decoded.store(true, Release);
                return Step::Busy;
            }
        }
        let pushed = self.tx.push_partial_slice(&self.buf).0.len();
        self.buf.drain(..pushed);
        if pushed == 0 {
            Step::Wait(NAP)
        } else {
            Step::Busy
        }
    }
}

/// Постоянный источник для микшера: отдаёт кадры текущего трека, в паузе, при
/// нехватке и без трека — тишину. Работает в звуковом колбэке, поэтому только атомики
/// и кольца без блокировок; память не выделяет и не освобождает.
struct Output {
    tracks: rtrb::Consumer<Track>,
    trash: rtrb::Producer<Track>,
    current: Option<Track>,
    shared: Arc<Shared>,
    channels: ChannelCount,
    rate: SampleRate,
    /// Текущий кадр; семплы отдаются по одному, кадр берётся целиком, чтобы
    /// пауза или нехватка не перепутали левый и правый каналы.
    frame: [f32; MAX_CHANNELS],
    pos: usize,
    /// Моно-семплы для визуализатора, ещё не отданные в кольцо.
    batch: Vec<f32>,
    /// Множитель громкости сейчас и доля, на которую он за кадр подходит к цели.
    gain: f32,
    gain_step: f32,
}

impl Output {
    fn new(
        tracks: rtrb::Consumer<Track>,
        trash: rtrb::Producer<Track>,
        shared: Arc<Shared>,
        channels: ChannelCount,
        rate: SampleRate,
    ) -> Self {
        let gain = f32::from_bits(shared.gain.load(Relaxed));
        Self {
            tracks,
            trash,
            current: None,
            shared,
            channels,
            rate,
            frame: [0.0; MAX_CHANNELS],
            pos: MAX_CHANNELS,
            batch: Vec::with_capacity(TAP_MAX),
            gain,
            gain_step: 1.0 - (-1.0 / (rate.get() as f32 * GAIN_RAMP)).exp(),
        }
    }

    /// Подтянуть громкость к заданной. На каждом кадре, и в тишине тоже: иначе первый
    /// звук после смены громкости прозвучал бы на старой.
    fn follow_gain(&mut self) {
        let target = f32::from_bits(self.shared.gain.load(Relaxed));
        if self.gain != target {
            self.gain += (target - self.gain) * self.gain_step;
            if (target - self.gain).abs() < 1e-4 {
                self.gain = target;
            }
        }
    }

    /// Отдать трек на освобождение потоку интерфейса.
    fn retire(&mut self) {
        if let Some(t) = self.current.take() {
            // Очередь полная, только если интерфейс давно ничего не включал: тогда
            // освободим здесь, это раз в жизни плеера.
            let _ = self.trash.push(t);
        }
    }

    fn next_frame(&mut self) {
        self.follow_gain();
        let channels = usize::from(self.channels.get());
        // Свежий трек из интерфейса заменяет текущий.
        while let Ok(t) = self.tracks.pop() {
            self.retire();
            self.current = Some(t);
        }
        let silence = |frame: &mut [f32; MAX_CHANNELS]| frame[..channels].fill(0.0);
        let Some(t) = &mut self.current else {
            return silence(&mut self.frame);
        };
        let ctrl = &*t.ctrl;
        if ctrl.stop.load(Relaxed) {
            self.retire();
            return silence(&mut self.frame);
        }
        if ctrl.flush.load(Acquire) {
            let n = t.rx.slots();
            if let Ok(chunk) = t.rx.read_chunk(n) {
                chunk.commit_all();
            }
            ctrl.flush.store(false, Release);
        }
        let paused = ctrl.paused.load(Relaxed);
        // Сначала «декодер закончил», потом «что в кольце»: в обратном порядке можно
        // принять последний кусок трека за конец.
        let decoded = ctrl.decoded.load(Acquire) || t.rx.is_abandoned();
        if paused || t.rx.slots() < channels {
            if decoded && !paused && t.rx.slots() < channels {
                ctrl.ended.store(true, Release);
                self.retire();
            }
            return silence(&mut self.frame);
        }
        let mut mono = 0.0;
        for s in &mut self.frame[..channels] {
            *s = t.rx.pop().unwrap_or(0.0);
            mono += *s;
        }
        ctrl.played.fetch_add(1, Relaxed);
        if self.shared.analyze.load(Relaxed) {
            // Пока интерфейс держит кольцо визуализатора, копим (не больше TAP_MAX) и
            // пробуем отдать на каждом кадре: спектр оживает, как только кольцо свободно.
            if self.batch.len() < TAP_MAX {
                self.batch.push(mono / channels as f32);
            }
            if self.batch.len() >= TAP_BATCH && self.shared.ring.push(&self.batch, self.rate.get())
            {
                self.batch.clear();
            }
        }
        // Громкость — после отвода визуализатору: спектр не съёживается на тихом звуке.
        if self.gain != 1.0 {
            for s in &mut self.frame[..channels] {
                *s *= self.gain;
            }
        }
    }
}

impl Iterator for Output {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= usize::from(self.channels.get()) {
            self.next_frame();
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
    fn channels(&self) -> ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    const RATE: SampleRate = NonZero::new(1000).unwrap();

    /// Плеер без устройства: декодер и выход крутятся по очереди в одном потоке,
    /// поэтому всё детерминировано.
    struct Rig {
        decode: Decode<SamplesBuffer>,
        out: Output,
        ctrl: Arc<Control>,
    }

    impl Rig {
        /// Трек из `frames` стереокадров со значениями 1, 2, 3… (ноль — это тишина).
        fn new(frames: usize) -> Self {
            Self::with(2, frames, 64, false)
        }

        /// Трек на `channels` каналов и `frames` кадров, кольцо на `ring` семплов.
        fn with(channels: u16, frames: usize, ring: usize, analyze: bool) -> Self {
            let ch = NonZero::new(channels).unwrap();
            let samples: Vec<f32> = (1..=frames * usize::from(channels))
                .map(|i| i as f32)
                .collect();
            let src = UniformSourceIterator::new(SamplesBuffer::new(ch, RATE, samples), ch, RATE);
            let (tx, rx) = rtrb::RingBuffer::new(ring);
            let ctrl = Arc::new(Control::new(Start::default(), RATE, Cancel::default()));
            let (mut tracks_tx, tracks_rx) = rtrb::RingBuffer::new(4);
            let (trash_tx, _trash_rx) = rtrb::RingBuffer::new(8);
            let shared = Arc::new(Shared::new(analyze));
            assert!(
                tracks_tx
                    .push(Track {
                        rx,
                        ctrl: ctrl.clone()
                    })
                    .is_ok()
            );
            Self {
                decode: Decode::new(src, tx, ctrl.clone(), RATE),
                out: Output::new(tracks_rx, trash_tx, shared, ch, RATE),
                ctrl,
            }
        }

        /// Шаги декодера, пока он не начнёт ждать.
        fn decode(&mut self) -> Step {
            loop {
                match self.decode.step() {
                    Step::Busy => {}
                    other => return other,
                }
            }
        }

        /// Следующие `n` семплов из выхода.
        fn play(&mut self, n: usize) -> Vec<f32> {
            self.out.by_ref().take(n).collect()
        }

        /// Задать множитель громкости, как это делает `Player::set_volume`.
        fn set_gain(&self, gain: f32) {
            self.out.shared.gain.store(gain.to_bits(), Relaxed);
        }
    }

    #[test]
    fn volume_scales_the_sound_but_not_the_spectrum() {
        let mut rig = Rig::with(2, 100, 64, true);
        rig.set_gain(0.25);
        // Колбэк уже подтянулся: проверяем сам множитель, а не плавность.
        rig.out.gain = 0.25;
        rig.decode();
        assert_eq!(rig.play(4), [0.25, 0.5, 0.75, 1.0]);
        // Визуализатору — исходный звук: среднее каналов 1 и 2, затем 3 и 4.
        assert_eq!(rig.out.batch, [1.5, 3.5]);
    }

    #[test]
    fn volume_change_glides_without_a_jump() {
        let mut rig = Rig::with(1, 200, 256, false);
        rig.decode();
        rig.set_gain(0.0);
        let heard = rig.play(60);
        // Семплы 1, 2, 3…: делим на них, чтобы увидеть сам множитель.
        let gains: Vec<f32> = heard
            .iter()
            .enumerate()
            .map(|(i, s)| s / (i + 1) as f32)
            .collect();
        assert!(gains[0] > 0.5, "первый кадр ещё почти на прежней громкости");
        assert!(gains.windows(2).all(|w| w[1] <= w[0]), "только вниз");
        assert_eq!(*gains.last().unwrap(), 0.0, "через несколько мс — тишина");
    }

    #[test]
    fn volume_level_maps_to_a_cubic_gain() {
        assert_eq!(gain_for(1.0), 1.0);
        assert_eq!(gain_for(0.5), 0.125);
        assert_eq!(gain_for(0.0), 0.0);
        assert_eq!(gain_for(2.0), 1.0, "громче исходного не бывает");
        assert_eq!(gain_for(-1.0), 0.0);
    }

    #[test]
    fn plays_everything_then_ends_once() {
        let mut rig = Rig::new(100);
        let mut heard = Vec::new();
        while !rig.ctrl.ended.load(Acquire) {
            rig.decode();
            heard.extend(rig.play(16).into_iter().filter(|&s| s != 0.0));
        }
        assert_eq!(heard, (1..=200).map(|i| i as f32).collect::<Vec<_>>());
        assert_eq!(rig.decode(), Step::Exit(true));
        assert!(
            rig.play(4).iter().all(|&s| s == 0.0),
            "после конца — тишина"
        );
    }

    #[test]
    fn seek_near_the_end_keeps_playing() {
        let mut rig = Rig::new(20);
        rig.decode();
        // Декодер дошёл до конца, в кольце последние кадры.
        assert!(rig.ctrl.decoded.load(Acquire));
        rig.play(2);
        rig.ctrl.seek.store(5, Release);
        assert_eq!(rig.decode(), Step::Wait(NAP_SEEK));
        // Колбэк очищает кольцо и пока молчит; конец трека он не объявляет.
        assert_eq!(rig.play(2), [0.0, 0.0]);
        assert!(!rig.ctrl.ended.load(Acquire));
        rig.decode();
        // Кадр 5 — это семплы 11 и 12.
        assert_eq!(rig.play(2), [11.0, 12.0]);
        assert_eq!(rig.ctrl.played.load(Relaxed), 6);
    }

    #[test]
    fn pause_is_silence_that_keeps_the_place() {
        let mut rig = Rig::new(20);
        rig.decode();
        rig.play(4);
        rig.ctrl.paused.store(true, Relaxed);
        assert_eq!(rig.play(6), [0.0; 6]);
        assert_eq!(rig.ctrl.played.load(Relaxed), 2);
        rig.ctrl.paused.store(false, Relaxed);
        assert_eq!(rig.play(2), [5.0, 6.0]);
    }

    #[test]
    fn stopped_track_goes_silent_without_ending() {
        let mut rig = Rig::new(20);
        rig.decode();
        rig.ctrl.stop.store(true, Release);
        assert_eq!(rig.play(4), [0.0; 4]);
        assert_eq!(rig.decode(), Step::Exit(false));
        assert!(!rig.ctrl.ended.load(Acquire));
    }

    #[test]
    fn seek_keeps_channels_in_place_on_6_channels() {
        // Больше CHUNK семплов: перемотка выбрасывает недоигранный кусок.
        let mut rig = Rig::with(6, 2000, 64, false);
        rig.decode();
        rig.play(12);
        rig.ctrl.seek.store(100, Release);
        rig.decode();
        rig.play(6);
        rig.decode();
        // Кадр 100 — семплы 601…606, начиная с первого канала.
        assert_eq!(
            rig.play(6),
            (601..=606).map(|i| i as f32).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_audio_callback_never_touches_the_heap() {
        use crate::testing::heap_calls;
        // Весь путь колбэка: игра с разбором звука, пауза, перемотка, конец трека
        // и тишина после него. Декодер выделяет память, поэтому считаем только выход.
        let mut rig = Rig::with(2, 6000, 4096, true);
        let mut calls = 0;
        let mut pull = |rig: &mut Rig, n: usize| {
            let before = heap_calls();
            for _ in 0..n {
                rig.out.next();
            }
            calls += heap_calls() - before;
        };
        rig.decode();
        pull(&mut rig, 1024);
        // Смена громкости посреди трека: колбэк подтягивается к ней сам.
        rig.set_gain(0.3);
        pull(&mut rig, 256);
        rig.ctrl.paused.store(true, Relaxed);
        pull(&mut rig, 64);
        rig.ctrl.paused.store(false, Relaxed);
        rig.ctrl.seek.store(100, Release);
        rig.decode();
        pull(&mut rig, 64);
        while !rig.ctrl.ended.load(Acquire) {
            rig.decode();
            pull(&mut rig, 512);
        }
        pull(&mut rig, 64);
        assert_eq!(calls, 0);
    }

    #[test]
    fn spectrum_comes_back_after_the_ring_was_busy() {
        let mut rig = Rig::with(2, 40_000, 4096, true);
        let shared = rig.out.shared.clone();
        {
            // Интерфейс долго держит кольцо визуализатора.
            let _busy = shared.ring.hold();
            for _ in 0..10 {
                rig.decode();
                rig.play(4096);
            }
        }
        assert_eq!(shared.ring.written(), 0);
        rig.decode();
        rig.play(2);
        assert!(
            shared.ring.written() > 0,
            "спектр должен ожить, как только кольцо свободно"
        );
    }
}
