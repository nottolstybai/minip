//! Системные медиакнопки и «Сейчас играет».
//!
//! Клавиши ⏯ ⏭ ⏮, кнопки Bluetooth-наушников и панель системы управляют плеером,
//! а система показывает трек с обложкой: на Windows — в панели громкости (System
//! Media Transport Controls), на macOS — в Пункте управления (Now Playing).
//!
//! GUI здесь не нужен: окно приходит сырым HWND, команды уходят в колбэк. Своих потоков
//! и опроса нет: команды система присылает сама, обложку по адресу тоже качает она
//! (на macOS — её сессия загрузки). Состояние обновляется только при смене (пуск,
//! пауза, перемотка, новый трек): пока трек играет, позицию система двигает сама.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::Duration;

use crate::Result;

/// Команда от системы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaEvent {
    /// Пауза или продолжить. Так приходит ⏯ на macOS; Windows вместо этого шлёт
    /// `Play` или `Pause` — смотря что сейчас показано в панели.
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    /// Перемотать сюда: ползунок в панели системы.
    SeekTo(Duration),
}

type Handler = Arc<dyn Fn(MediaEvent) + Send + Sync>;

/// Связь плеера с системными медиакнопками.
pub struct MediaControls {
    inner: platform::Controls,
    // Объекты системы живут в главном потоке. На macOS их и так не унести в другой,
    // а на Windows компилятор бы разрешил: запрещаем везде одинаково.
    _main_thread: PhantomData<*const ()>,
}

impl MediaControls {
    /// Подключиться к системе. Звать из главного потока, когда окно уже открыто:
    /// на Windows кнопки принадлежат окну (`window` — его HWND), macOS окно не нужно.
    /// `on_event` зовётся из потока системы: только отправить сообщение, не ждать.
    pub fn new(
        window: Option<*mut c_void>,
        on_event: impl Fn(MediaEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        Ok(Self {
            inner: platform::Controls::new(window, Arc::new(on_event))?,
            _main_thread: PhantomData,
        })
    }

    /// Новый трек. Позиция — с начала, а играет он или стоит, скажет `set_playback`.
    /// Обложку система скачает сама; не вышло — трек покажется без неё.
    pub fn set_track(
        &mut self,
        title: &str,
        artists: &str,
        cover_url: Option<&str>,
        duration: Duration,
    ) -> Result<()> {
        self.inner.set_track(title, artists, cover_url, duration)
    }

    /// Играет трек или на паузе и где он сейчас. `None` — позиция прежняя; но при
    /// паузе и пуске лучше передавать её: от неё система дальше отсчитывает время.
    pub fn set_playback(&mut self, playing: bool, position: Option<Duration>) -> Result<()> {
        self.inner.set_playback(playing, position)
    }

    /// Ничего не играет: убрать плеер из панели системы, до следующего `set_track`.
    pub fn clear(&mut self) -> Result<()> {
        self.inner.clear()
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::time::Duration;

    use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsDisplayUpdater, SystemMediaTransportControlsTimelineProperties,
    };
    use windows::Storage::Streams::RandomAccessStreamReference;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
    use windows::core::{HSTRING, Ref};

    use super::{Handler, MediaEvent};
    use crate::{Error, Result};

    pub struct Controls {
        smtc: SystemMediaTransportControls,
        display: SystemMediaTransportControlsDisplayUpdater,
        /// Длина и позиция трека. Объект держим свой: на паузе меняется только позиция.
        timeline: SystemMediaTransportControlsTimelineProperties,
        /// Подписки на кнопки и перемотку: при закрытии их надо снять.
        buttons: Option<i64>,
        seek: Option<i64>,
        /// Плеер виден в панели системы.
        shown: bool,
    }

    fn fail(what: &str) -> impl FnOnce(windows::core::Error) -> Error + '_ {
        move |e| Error::other(format!("Системные медиакнопки: {what}: {e}"))
    }

    impl Controls {
        pub fn new(window: Option<*mut c_void>, on_event: Handler) -> Result<Self> {
            // Без окна Windows кнопок не даст: они привязаны к окну приложения.
            let hwnd = window
                .filter(|w| !w.is_null())
                .ok_or_else(|| Error::other("Системные медиакнопки: нет окна"))?;
            let mut controls = Self::open(HWND(hwnd)).map_err(fail("не подключились"))?;
            // Если подписка не удалась, Drop снимет то, что успели повесить.
            controls
                .subscribe(on_event)
                .map_err(fail("не подключились"))?;
            Ok(controls)
        }

        fn open(hwnd: HWND) -> windows::core::Result<Self> {
            let interop = windows::core::factory::<
                SystemMediaTransportControls,
                ISystemMediaTransportControlsInterop,
            >()?;
            // SAFETY: обычный вызов COM; чужой или мёртвый дескриптор система отвергнет сама.
            let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd) }?;
            Ok(Self {
                display: smtc.DisplayUpdater()?,
                timeline: SystemMediaTransportControlsTimelineProperties::new()?,
                smtc,
                buttons: None,
                seek: None,
                shown: false,
            })
        }

        fn subscribe(&mut self, on_event: Handler) -> windows::core::Result<()> {
            let smtc = &self.smtc;
            // Пока трека нет, показывать в панели нечего.
            smtc.SetIsEnabled(false)?;
            smtc.SetIsPlayEnabled(true)?;
            smtc.SetIsPauseEnabled(true)?;
            smtc.SetIsNextEnabled(true)?;
            smtc.SetIsPreviousEnabled(true)?;
            // По скорости система сама двигает позицию, пока трек играет.
            smtc.SetPlaybackRate(1.0)?;
            let forward = on_event.clone();
            self.buttons = Some(smtc.ButtonPressed(&TypedEventHandler::new(
                move |_, args: Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
                    let event = match args.ok()?.Button()? {
                        Button::Play => MediaEvent::Play,
                        Button::Pause => MediaEvent::Pause,
                        Button::Next => MediaEvent::Next,
                        Button::Previous => MediaEvent::Previous,
                        _ => return Ok(()),
                    };
                    forward(event);
                    Ok(())
                },
            ))?);
            self.seek = Some(
                smtc.PlaybackPositionChangeRequested(&TypedEventHandler::new(
                    move |_, args: Ref<'_, PlaybackPositionChangeRequestedEventArgs>| {
                        if let Some(at) = from_ticks(args.ok()?.RequestedPlaybackPosition()?) {
                            on_event(MediaEvent::SeekTo(at));
                        }
                        Ok(())
                    },
                ))?,
            );
            Ok(())
        }

        pub fn set_track(
            &mut self,
            title: &str,
            artists: &str,
            cover_url: Option<&str>,
            duration: Duration,
        ) -> Result<()> {
            self.try_set_track(title, artists, cover_url, duration)
                .map_err(fail("не обновился трек"))
        }

        fn try_set_track(
            &mut self,
            title: &str,
            artists: &str,
            cover_url: Option<&str>,
            duration: Duration,
        ) -> windows::core::Result<()> {
            let d = &self.display;
            // Сначала стираем прошлый трек, иначе у трека без обложки осталась бы
            // чужая. Наружу всё уходит разом, по Update.
            d.ClearAll()?;
            d.SetType(MediaPlaybackType::Music)?;
            let music = d.MusicProperties()?;
            music.SetTitle(&HSTRING::from(title))?;
            music.SetArtist(&HSTRING::from(artists))?;
            // Обложку Windows скачает сама, когда панель её покажет. Кривой адрес —
            // не повод не показать трек: будет без картинки.
            if let Some(cover) = cover_url.and_then(|url| thumbnail(url).ok()) {
                d.SetThumbnail(&cover)?;
            }
            d.Update()?;
            let end = TimeSpan::from(duration);
            self.timeline.SetEndTime(end)?;
            self.timeline.SetMaxSeekTime(end)?;
            self.timeline.SetPosition(TimeSpan::default())?;
            self.smtc.UpdateTimelineProperties(&self.timeline)?;
            if !self.shown {
                self.smtc.SetIsEnabled(true)?;
                self.shown = true;
            }
            Ok(())
        }

        pub fn set_playback(&mut self, playing: bool, position: Option<Duration>) -> Result<()> {
            self.try_set_playback(playing, position)
                .map_err(fail("не обновилось состояние"))
        }

        fn try_set_playback(
            &mut self,
            playing: bool,
            position: Option<Duration>,
        ) -> windows::core::Result<()> {
            // Сначала позиция: от неё система начнёт отсчёт, когда увидит «играет».
            if let Some(at) = position {
                self.timeline.SetPosition(TimeSpan::from(at))?;
                self.smtc.UpdateTimelineProperties(&self.timeline)?;
            }
            self.smtc.SetPlaybackStatus(if playing {
                MediaPlaybackStatus::Playing
            } else {
                MediaPlaybackStatus::Paused
            })
        }

        pub fn clear(&mut self) -> Result<()> {
            self.try_clear().map_err(fail("плеер не убрался из панели"))
        }

        fn try_clear(&mut self) -> windows::core::Result<()> {
            self.smtc.SetPlaybackStatus(MediaPlaybackStatus::Stopped)?;
            // Выключенный плеер пропадает из панели, а медиаклавиши достаются другим
            // программам. Прошлый трек не мелькнёт: set_track сначала всё стирает.
            if self.shown {
                self.smtc.SetIsEnabled(false)?;
                self.shown = false;
            }
            Ok(())
        }
    }

    impl Drop for Controls {
        fn drop(&mut self) {
            // Объект кнопок у окна один на всю его жизнь: без отписки наши обработчики
            // остались бы в нём и после нас. Ошибки здесь показать уже некому.
            if let Some(token) = self.buttons.take() {
                let _ = self.smtc.RemoveButtonPressed(token);
            }
            if let Some(token) = self.seek.take() {
                let _ = self.smtc.RemovePlaybackPositionChangeRequested(token);
            }
            let _ = self.smtc.SetIsEnabled(false);
        }
    }

    fn thumbnail(url: &str) -> windows::core::Result<RandomAccessStreamReference> {
        RandomAccessStreamReference::CreateFromUri(&Uri::CreateUri(&HSTRING::from(url))?)
    }

    /// Время WinRT (тики по 100 нс) в `Duration`. Отрицательное — не позиция.
    fn from_ticks(t: TimeSpan) -> Option<Duration> {
        let ticks = u64::try_from(t.Duration).ok()?;
        Some(Duration::from_nanos(ticks.saturating_mul(100)))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::NSImage;
    use objc2_core_foundation::CGSize;
    use objc2_foundation::{
        NSData, NSError, NSMutableCopying, NSMutableDictionary, NSNumber, NSOperationQueue,
        NSString, NSURL, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
        NSURLSessionDataTask,
    };
    use objc2_media_player::{
        MPChangePlaybackPositionCommandEvent, MPMediaItemArtwork, MPMediaItemPropertyArtist,
        MPMediaItemPropertyArtwork, MPMediaItemPropertyPlaybackDuration, MPMediaItemPropertyTitle,
        MPNowPlayingInfoCenter, MPNowPlayingInfoMediaType,
        MPNowPlayingInfoPropertyElapsedPlaybackTime, MPNowPlayingInfoPropertyMediaType,
        MPNowPlayingInfoPropertyPlaybackRate, MPNowPlayingPlaybackState, MPRemoteCommand,
        MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
    };

    use super::{Handler, MediaEvent};
    use crate::{Error, Result};

    pub struct Controls {
        center: Retained<MPNowPlayingInfoCenter>,
        /// Команды и наши обработчики в них: при закрытии их надо снять.
        targets: Vec<(Retained<MPRemoteCommand>, Retained<AnyObject>)>,
        /// Своя сессия загрузки: её ответы приходят в главную очередь.
        session: Retained<NSURLSession>,
        /// Загрузка обложки текущего трека.
        cover: Option<Retained<NSURLSessionDataTask>>,
        /// Номер трека: обложка, опоздавшая к своему треку, выбрасывается.
        track: Arc<AtomicU64>,
        playing: bool,
    }

    impl Controls {
        pub fn new(_window: Option<*mut c_void>, on_event: Handler) -> Result<Self> {
            // Сведения о треке меняем только из главного потока, и ответы загрузки обложек
            // приходят туда же: так им не нужна синхронизация.
            if MainThreadMarker::new().is_none() {
                return Err(Error::other(
                    "Системные медиакнопки: подключаться надо из главного потока",
                ));
            }
            // SAFETY: обычные вызовы MediaPlayer из главного потока. Команда копирует блок
            // и держит его, пока мы не снимем обработчик.
            let (center, targets) = unsafe {
                let commands = MPRemoteCommandCenter::sharedCommandCenter();
                let simple = [
                    (commands.togglePlayPauseCommand(), MediaEvent::Toggle),
                    (commands.playCommand(), MediaEvent::Play),
                    (commands.pauseCommand(), MediaEvent::Pause),
                    (commands.nextTrackCommand(), MediaEvent::Next),
                    (commands.previousTrackCommand(), MediaEvent::Previous),
                ];
                let mut targets = Vec::with_capacity(simple.len() + 1);
                for (command, event) in simple {
                    let forward = on_event.clone();
                    let handler = RcBlock::new(move |_: NonNull<MPRemoteCommandEvent>| {
                        forward(event);
                        MPRemoteCommandHandlerStatus::Success
                    });
                    command.setEnabled(true);
                    let target = command.addTargetWithHandler(&handler);
                    targets.push((command, target));
                }
                let seek = RcBlock::new(move |e: NonNull<MPRemoteCommandEvent>| {
                    // SAFETY: событие живо всё время вызова.
                    let e = e.as_ref();
                    let at = e
                        .downcast_ref::<MPChangePlaybackPositionCommandEvent>()
                        .and_then(|e| Duration::try_from_secs_f64(e.positionTime()).ok());
                    match at {
                        Some(at) => {
                            on_event(MediaEvent::SeekTo(at));
                            MPRemoteCommandHandlerStatus::Success
                        }
                        None => MPRemoteCommandHandlerStatus::CommandFailed,
                    }
                });
                let command = commands.changePlaybackPositionCommand();
                command.setEnabled(true);
                let target = command.addTargetWithHandler(&seek);
                targets.push((Retained::into_super(command), target));
                (MPNowPlayingInfoCenter::defaultCenter(), targets)
            };
            // Без кэша на диске: обложка нужна один раз, её покажет система.
            let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
            let queue = NSOperationQueue::mainQueue();
            // SAFETY: делегата нет, очередь — главная.
            let session = unsafe {
                NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
                    &config,
                    None,
                    Some(&queue),
                )
            };
            Ok(Self {
                center,
                targets,
                session,
                cover: None,
                track: Arc::default(),
                playing: false,
            })
        }

        pub fn set_track(
            &mut self,
            title: &str,
            artists: &str,
            cover_url: Option<&str>,
            duration: Duration,
        ) -> Result<()> {
            let track = self.next_track();
            let info = NSMutableDictionary::<NSString, AnyObject>::new();
            // SAFETY: ключи — константы MediaPlayer, значения нужных им типов.
            unsafe {
                info.insert(MPMediaItemPropertyTitle, &*NSString::from_str(title));
                info.insert(MPMediaItemPropertyArtist, &*NSString::from_str(artists));
                info.insert(
                    MPMediaItemPropertyPlaybackDuration,
                    &*NSNumber::numberWithDouble(duration.as_secs_f64()),
                );
                info.insert(
                    MPNowPlayingInfoPropertyElapsedPlaybackTime,
                    &*NSNumber::numberWithDouble(0.0),
                );
                info.insert(
                    MPNowPlayingInfoPropertyPlaybackRate,
                    &*NSNumber::numberWithDouble(rate(self.playing)),
                );
                info.insert(
                    MPNowPlayingInfoPropertyMediaType,
                    &*NSNumber::numberWithUnsignedInteger(MPNowPlayingInfoMediaType::Audio.0),
                );
                self.center.setNowPlayingInfo(Some(&info));
            }
            let Some(url) =
                cover_url.and_then(|url| NSURL::URLWithString(&NSString::from_str(url)))
            else {
                return Ok(());
            };
            let current = self.track.clone();
            let done = RcBlock::new(
                move |data: *mut NSData, _: *mut NSURLResponse, _: *mut NSError| {
                    // Пока качали, трек могли сменить или убрать.
                    if current.load(Relaxed) != track {
                        return;
                    }
                    // SAFETY: данные живы всё время вызова; нет данных — не скачалось.
                    if let Some(data) = unsafe { data.as_ref() } {
                        set_artwork(data);
                    }
                },
            );
            // SAFETY: сессия копирует блок и зовёт его один раз, в главной очереди.
            let task = unsafe { self.session.dataTaskWithURL_completionHandler(&url, &done) };
            task.resume();
            self.cover = Some(task);
            Ok(())
        }

        pub fn set_playback(&mut self, playing: bool, position: Option<Duration>) -> Result<()> {
            self.playing = playing;
            // SAFETY: ключи — константы MediaPlayer, значения нужных им типов.
            unsafe {
                // Позицию система двигает сама, по скорости: на паузе скорость 0.
                if let Some(info) = self.center.nowPlayingInfo() {
                    let info = info.mutableCopy();
                    info.insert(
                        MPNowPlayingInfoPropertyPlaybackRate,
                        &*NSNumber::numberWithDouble(rate(playing)),
                    );
                    if let Some(at) = position {
                        info.insert(
                            MPNowPlayingInfoPropertyElapsedPlaybackTime,
                            &*NSNumber::numberWithDouble(at.as_secs_f64()),
                        );
                    }
                    self.center.setNowPlayingInfo(Some(&info));
                }
                // На macOS без этого система не поймёт, что играет: аудиосессии, как
                // на iOS, тут нет. Тогда и медиаклавиши уйдут другой программе.
                self.center.setPlaybackState(if playing {
                    MPNowPlayingPlaybackState::Playing
                } else {
                    MPNowPlayingPlaybackState::Paused
                });
            }
            Ok(())
        }

        pub fn clear(&mut self) -> Result<()> {
            self.next_track();
            self.forget();
            Ok(())
        }

        /// Начать новый трек: обложка прошлого больше не нужна.
        fn next_track(&mut self) -> u64 {
            if let Some(task) = self.cover.take() {
                task.cancel();
            }
            self.track.fetch_add(1, Relaxed) + 1
        }

        fn forget(&self) {
            // SAFETY: обычные вызовы MediaPlayer из главного потока.
            unsafe {
                self.center.setNowPlayingInfo(None);
                self.center
                    .setPlaybackState(MPNowPlayingPlaybackState::Stopped);
            }
        }
    }

    impl Drop for Controls {
        fn drop(&mut self) {
            self.next_track();
            // SAFETY: снимаем ровно те обработчики, что повесили сами.
            unsafe {
                for (command, target) in &self.targets {
                    command.removeTarget(Some(target));
                    command.setEnabled(false);
                }
            }
            self.forget();
            self.session.invalidateAndCancel();
        }
    }

    /// Скорость для системы: по ней она двигает позицию между нашими обновлениями.
    fn rate(playing: bool) -> f64 {
        if playing { 1.0 } else { 0.0 }
    }

    /// Поставить скачанную обложку текущему треку. Зовётся в главной очереди.
    fn set_artwork(data: &NSData) {
        let Some(image) = NSImage::initWithData(NSImage::alloc(), data) else {
            return;
        };
        let size = image.size();
        // Картинку система просит, когда показывает, и не обязательно из главного
        // потока: отдаём готовую, блок держит её живой.
        let handler = RcBlock::new(move |_: CGSize| NonNull::from(&*image));
        // SAFETY: блок возвращает живую картинку; ключ — константа MediaPlayer.
        unsafe {
            let artwork = MPMediaItemArtwork::initWithBoundsSize_requestHandler(
                MPMediaItemArtwork::alloc(),
                size,
                &handler,
            );
            let center = MPNowPlayingInfoCenter::defaultCenter();
            // Сведения о треке уже убрали (clear): обложка не нужна.
            let Some(info) = center.nowPlayingInfo() else {
                return;
            };
            let info = info.mutableCopy();
            info.insert(MPMediaItemPropertyArtwork, &*artwork);
            center.setNowPlayingInfo(Some(&info));
        }
    }
}

/// Linux не цель: заглушка, чтобы ядро собиралось и там.
#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use std::ffi::c_void;
    use std::time::Duration;

    use super::Handler;
    use crate::Result;

    pub struct Controls;

    impl Controls {
        pub fn new(_: Option<*mut c_void>, _: Handler) -> Result<Self> {
            Ok(Self)
        }

        pub fn set_track(&mut self, _: &str, _: &str, _: Option<&str>, _: Duration) -> Result<()> {
            Ok(())
        }

        pub fn set_playback(&mut self, _: bool, _: Option<Duration>) -> Result<()> {
            Ok(())
        }

        pub fn clear(&mut self) -> Result<()> {
            Ok(())
        }
    }
}
