//! Состояние приложения и реакция на события.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc;
use iced::futures::{SinkExt as _, StreamExt as _};
use iced::widget::{image, operation, scrollable};
use iced::{Size, Subscription, Task, event, keyboard, window};
use minip_core::api::{Api, WaveBatch};
use minip_core::audio::{Loaded, Player, Start};
use minip_core::auth::{self, DeviceCode, Poll};
use minip_core::config::Settings;
use minip_core::cover::Cover;
use minip_core::hotkey::{self, Action, Hotkeys};
use minip_core::media::{MediaControls, MediaEvent};
use minip_core::model::{Account, Track};
use minip_core::tray::{Tray, TrayAction};
use minip_core::visual::EffectKind;
use minip_core::{Error, ErrorKind, Result, config};

use crate::bg::{self, Slot};
use crate::look::Look;
use crate::view::{self, COLLAPSED, EXPANDED, LOGIN};

pub const WIDTH: f32 = 440.0;
/// 52 полоски по 4 пикселя с зазором 4 ровно заполняют 412 пикселей ширины.
pub const BARS: usize = 52;
/// Частота смены цветов между треками и обновления подписи со временем.
const FADE_FPS: u32 = 60;
const CLOCK_FPS: u32 = 4;
pub const SEARCH_ID: &str = "search";
pub const LIST_ID: &str = "results";
/// Сколько ждать после последней буквы, прежде чем искать.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// «Назад» в первые секунды трека — на прошлый трек, дальше — в начало текущего.
const PREV_RESTARTS_AFTER: Duration = Duration::from_secs(3);
/// Сколько длится смена цветов между треками.
const FADE: Duration = Duration::from_millis(300);

/// Что раскрыто под мини-баром.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    None,
    Search,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    /// Ничего не играет: трек не выбран или очередь кончилась.
    Idle,
    /// Трек выбран, звук ещё грузится.
    Loading,
    Playing,
    Paused,
}

/// Строка результата поиска, готовая к показу: строки считаются один раз на поиск,
/// а не на каждом кадре.
pub struct Row {
    pub title: String,
    pub artists: String,
    pub length: String,
}

pub struct App {
    window: Option<window::Id>,
    /// Окно на экране. Пока оно скрыто, кадров нет и спектр не считается.
    pub(crate) visible: bool,
    /// Эффект визуализатора.
    pub(crate) effect: EffectKind,
    settings: Settings,
    /// Глобальные сочетания. Без «показать / скрыть» и без трея окно не прячется:
    /// иначе его потом не вернуть (кнопки в панели задач нет).
    hotkeys: Option<Hotkeys>,
    /// Почему «показать / скрыть» не работает: показывается, пока нет других ошибок.
    hotkey_problem: Option<String>,
    /// Ошибки сочетаний по действиям (в порядке `Action::ALL`), для настроек.
    pub(crate) hotkey_errors: [Option<String>; Action::COUNT],
    /// Какое сочетание сейчас записывается в настройках.
    pub(crate) recording: Option<Action>,
    /// Ошибка последней записи сочетания («Уже назначено…»): живёт до отмены или
    /// закрытия настроек, в отличие от ошибок регистрации при запуске.
    pub(crate) record_error: Option<(Action, String)>,
    /// Когда окно спряталось от потери фокуса: клик по иконке трея сначала забирает
    /// фокус (окно прячется), а потом приходит сам клик — его нельзя считать «показать».
    blur_hidden_at: Option<Instant>,
    /// Номер входа: ответ про аккаунт от прошлого входа отбрасывается.
    api_gen: u64,
    tray: Option<Tray>,
    /// Системные медиакнопки и «Сейчас играет». Создаются, когда есть и окно
    /// (на Windows они к нему привязаны), и канал событий.
    media: Option<MediaControls>,
    /// Дескриптор окна, когда он известен: внешний None — ещё не спрашивали.
    window_handle: Option<Option<usize>>,
    pub(crate) account: Option<Account>,
    events: Option<mpsc::UnboundedSender<Message>>,
    pub(crate) look: Look,
    fade: Option<Fade>,
    pub(crate) api: Option<Api>,
    pub(crate) login: Login,
    pub(crate) error: Option<&'static str>,

    player: Option<Player>,
    /// Номер открытия звукового устройства: старые сообщения о его потере отбрасываются.
    player_seq: u64,
    /// Сколько ещё раз пробовать открыть пропавшее устройство (раз в 2 секунды).
    device_retries: u8,
    resume: Option<Resume>,

    pub(crate) panel: Panel,
    pub(crate) query: String,
    query_seq: u64,
    pub(crate) searching: bool,
    pub(crate) results: Vec<Track>,
    pub(crate) rows: Vec<Row>,
    pub(crate) selected: Option<usize>,
    list_offset: f32,

    pub(crate) queue: Vec<Track>,
    pub(crate) index: Option<usize>,
    pub(crate) wave: Option<Wave>,
    pub(crate) wave_starting: bool,
    /// Номер запроса волны: ответ на старый запрос не заменит очередь.
    wave_seq: u64,
    /// Номер запуска трека: растёт с каждым треком, ответы для прошлых отбрасываются.
    seq: u64,
    pub(crate) state: Playback,
    pub(crate) position: Duration,
    pub(crate) cover: Option<image::Handle>,
}

#[derive(Default)]
pub struct Login {
    pub code: Option<DeviceCode>,
    since: Option<Instant>,
    /// Код получить не вышло.
    pub failed: bool,
    /// Сюда попали, потому что прошлый вход перестал действовать.
    pub expired: bool,
    /// Номер запроса кода: ответы на прошлые запросы отбрасываются.
    seq: u64,
}

pub struct Wave {
    session: String,
    fetching: bool,
}

struct Fade {
    from: Look,
    to: Look,
    start: Instant,
}

/// Продолжить трек с места после переоткрытия звукового устройства.
struct Resume {
    seq: u64,
    at: Duration,
    paused: bool,
}

#[derive(Clone)]
pub enum Message {
    Opened(window::Id),
    CloseRequested,
    Events(mpsc::UnboundedSender<Message>),
    Frame,
    Drag,
    Key(keyboard::Event),
    Escape,
    /// Нажата глобальная горячая клавиша.
    Hotkey(Action),
    Tray(TrayAction),
    /// Плеер запустили ещё раз (ярлыком): показать окно этой копии.
    AnotherLaunch,
    Media(MediaEvent),
    WindowHandle(Option<usize>),
    ToggleSettings,
    /// Записать сочетание для действия: следующее нажатие.
    Record(Action),
    Account(u64, Result<Account>),
    Logout,
    Unfocused,
    /// Где окно было, когда его скрыли.
    Moved(Option<[i32; 2]>),
    /// Окно закрывают (Alt+F4): запомнить, где оно было, и выйти.
    Quit(Option<[i32; 2]>),

    Code(u64, Result<DeviceCode>),
    Polled(u64, Poll),
    OpenLogin,
    NewCode,

    ToggleSearch,
    Query(String),
    Debounced(u64),
    Searched(u64, Result<Vec<Track>>),
    Submit,
    Pick(usize),
    Hover(usize),
    ListScrolled(f32),

    StartWave,
    WaveLoaded(u64, Result<WaveBatch>),
    WaveMore(Result<WaveBatch>),
    Loaded(u64, Slot<Result<Loaded>>),
    Cover(u64, Result<Arc<Cover>>),
    Ended(u64),
    DeviceLost(u64),
    Toggle,
    Next,
    Prev,
    Seek(f32),
    /// Следующий эффект визуализатора: клик по нему или Tab.
    NextEffect,
    SetEffect(EffectKind),
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let api = config::load_token().map(|t| Api::new(t.access));
        let settings = config::load_settings();
        let height = if api.is_some() { COLLAPSED } else { LOGIN };
        let (_, open) = window::open(window_settings(height));
        // boot идёт в главном потоке, там же цикл событий: туда система шлёт нажатия.
        let (hotkeys, hotkey_errors) = register_hotkeys(&settings);
        let hotkey_problem = hotkey_errors[Action::ToggleWindow.index()].clone();
        let mut app = Self {
            window: None,
            visible: true,
            effect: settings.effect(),
            settings,
            hotkeys,
            hotkey_problem,
            hotkey_errors,
            recording: None,
            record_error: None,
            blur_hidden_at: None,
            api_gen: 0,
            tray: None,
            media: None,
            window_handle: None,
            account: None,
            events: None,
            look: Look::default(),
            fade: None,
            api,
            login: Login::default(),
            error: None,
            player: None,
            player_seq: 0,
            device_retries: 0,
            resume: None,
            panel: Panel::None,
            query: String::new(),
            query_seq: 0,
            searching: false,
            results: Vec::new(),
            rows: Vec::new(),
            selected: None,
            list_offset: 0.0,
            queue: Vec::new(),
            index: None,
            wave: None,
            wave_starting: false,
            wave_seq: 0,
            seq: 0,
            state: Playback::Idle,
            position: Duration::ZERO,
            cover: None,
        };
        let start = if app.api.is_none() {
            app.request_code()
        } else {
            app.fetch_account()
        };
        (app, Task::batch([open.map(Message::Opened), start]))
    }

    pub fn look(&self) -> &Look {
        &self.look
    }

    pub fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.queue.get(i))
    }

    /// Есть ли куда идти «вперёд»: в очереди или в волне, которая догрузит.
    pub fn has_next(&self) -> bool {
        self.index.is_some_and(|i| i + 1 < self.queue.len()) || self.wave.is_some()
    }

    pub fn player(&self) -> Option<&Player> {
        self.player.as_ref()
    }

    /// Что показать в строке состояния: ошибку, а если её нет — проблему с горячей клавишей.
    pub fn notice(&self) -> Option<&str> {
        let no_plus = self.account.as_ref().is_some_and(|a| !a.has_plus);
        self.error
            .or(self.hotkey_problem.as_deref())
            .or(no_plus.then_some("Без Плюса — только отрывки"))
    }

    /// Сочетание действия из настроек.
    pub fn hotkey(&self, a: Action) -> Option<&str> {
        self.settings.hotkey(a)
    }

    /// Окно можно прятать, только если его есть чем вернуть: треем или сочетанием.
    fn can_hide(&self) -> bool {
        self.tray.is_some()
            || self
                .hotkeys
                .as_ref()
                .is_some_and(|h| h.is_set(Action::ToggleWindow))
    }

    /// Сколько раз в секунду нужны сообщения `Frame`: смена цветов идёт плавно,
    /// подпись со временем достаточно обновлять несколько раз в секунду. Сам
    /// визуализатор анимирует себя без сообщений (см. `widgets::Timeline`).
    fn ticks(&self) -> Option<u32> {
        if !self.visible {
            None
        } else if self.fade.is_some() {
            Some(FADE_FPS)
        } else if self.state == Playback::Playing {
            Some(CLOCK_FPS)
        } else {
            None
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // Окно открывается скрытым: сначала ставим его на запомненное место (если оно
            // ещё на экране), потом показываем — без прыжка из угла в угол.
            Message::Opened(id) => {
                self.window = Some(id);
                let place = match self.settings.window {
                    Some(at) => crate::sys::place(id, at),
                    None => Task::none(),
                };
                crate::sys::style_window(id)
                    .chain(place)
                    .chain(window::set_mode(id, window::Mode::Windowed))
                    .chain(window::gain_focus(id))
                    .chain(crate::sys::handle(id).map(Message::WindowHandle))
            }
            Message::WindowHandle(h) => {
                self.window_handle = Some(h);
                self.open_media();
                Task::none()
            }
            // Медиаклавиши, кнопки наушников, панель системы. Windows шлёт «играть» или
            // «пауза» по тому, что мы показали в панели, macOS — «переключить».
            Message::Media(e) => match e {
                MediaEvent::Toggle => self.update(Message::Toggle),
                MediaEvent::Play if matches!(self.state, Playback::Paused | Playback::Idle) => {
                    self.update(Message::Toggle)
                }
                MediaEvent::Pause if self.state == Playback::Playing => {
                    self.update(Message::Toggle)
                }
                MediaEvent::Play | MediaEvent::Pause => Task::none(),
                MediaEvent::Next => self.update(Message::Next),
                MediaEvent::Previous => self.update(Message::Prev),
                MediaEvent::SeekTo(d) => {
                    self.seek(d);
                    Task::none()
                }
            },
            // Закрыть окно (Alt+F4) — спрятать его в трей. Без трея — выйти: иначе
            // музыку не остановить ничем, кроме диспетчера задач.
            Message::CloseRequested if self.tray.is_some() && self.api.is_some() => self.hide(),
            Message::CloseRequested => self.quit(),
            Message::Quit(at) => {
                self.remember(at);
                iced::exit()
            }
            // Канал событий готов: теперь звуку есть куда сообщать о конце трека.
            Message::Events(tx) => {
                if let Some(h) = &self.hotkeys {
                    let tx = tx.clone();
                    h.on_press(move |a| {
                        let _ = tx.unbounded_send(Message::Hotkey(a));
                    });
                }
                // Трей создаём здесь, а не в boot: на macOS иконка появляется, только если
                // цикл событий уже запущен.
                match (self.tray.is_none()).then(Tray::new).transpose() {
                    Ok(None) => {}
                    Ok(Some(t)) => {
                        let tx = tx.clone();
                        t.on_action(move |a| {
                            let _ = tx.unbounded_send(Message::Tray(a));
                        });
                        self.tray = Some(t);
                    }
                    Err(e) => log(&e),
                }
                let again = tx.clone();
                minip_core::single::on_show(move || {
                    let _ = again.unbounded_send(Message::AnotherLaunch);
                });
                self.events = Some(tx);
                self.open_player();
                self.open_media();
                Task::none()
            }
            Message::Frame => {
                self.frame();
                Task::none()
            }
            Message::Drag => self.window.map_or_else(Task::none, window::drag),
            Message::Key(event) => self.key(event),
            Message::Escape => self.escape(),
            // Во время записи сочетания нажали уже назначенное: система отдала его нам.
            Message::Hotkey(pressed) if self.recording.is_some() => {
                if let Some(a) = self.recording.take()
                    && a != pressed
                {
                    self.record_error = Some((a, format!("Уже назначено: {}", pressed.label())));
                }
                Task::none()
            }
            Message::Hotkey(Action::ToggleWindow) => self.toggle_window(),
            // Окно только что спряталось оттого, что клик по иконке забрал фокус:
            // этот клик и был «спрятать».
            Message::Tray(TrayAction::Toggle)
                if !self.visible
                    && self
                        .blur_hidden_at
                        .is_some_and(|t| t.elapsed() < BLUR_CLICK) =>
            {
                Task::none()
            }
            Message::Tray(TrayAction::Toggle) => self.toggle_window(),
            Message::Tray(TrayAction::Show) | Message::AnotherLaunch => self.show(),
            Message::Hotkey(Action::PlayPause) => self.update(Message::Toggle),
            Message::Hotkey(Action::Next) => self.update(Message::Next),
            Message::Hotkey(Action::Previous) => self.update(Message::Prev),
            // Лайков и громкости в этом плеере нет; в настройках он их и не показывает.
            Message::Hotkey(_) => Task::none(),
            Message::Tray(TrayAction::Settings) if self.api.is_some() => {
                let show = self.show();
                Task::batch([show, self.set_panel(Panel::Settings)])
            }
            Message::Tray(TrayAction::Settings) => self.show(),
            Message::Tray(TrayAction::Quit) => self.quit(),
            Message::ToggleSettings if self.api.is_some() => {
                self.set_panel(if self.panel == Panel::Settings {
                    Panel::None
                } else {
                    Panel::Settings
                })
            }
            Message::ToggleSettings => Task::none(),
            Message::Record(a) => {
                self.recording = Some(a);
                self.record_error = None;
                Task::none()
            }
            Message::Account(generation, _) if generation != self.api_gen || self.api.is_none() => {
                Task::none()
            }
            Message::Account(_, Ok(account)) => {
                self.account = Some(account);
                Task::none()
            }
            Message::Account(_, Err(e)) if e.kind == ErrorKind::Auth => self.fail(e),
            Message::Account(_, Err(e)) => {
                log(&e);
                Task::none()
            }
            Message::Logout => self.logout(false),
            // Как Spotlight: кликнул в другое окно — плеер прячется. Кроме входа:
            // там пользователь уходит в браузер вводить код и смотрит на него.
            Message::Unfocused if self.visible && self.api.is_some() => {
                self.blur_hidden_at = Some(Instant::now());
                self.hide()
            }
            Message::Unfocused => Task::none(),
            Message::Moved(at) => {
                self.remember(at);
                Task::none()
            }

            Message::Code(seq, res) if seq == self.login.seq && self.api.is_none() => match res {
                Ok(code) => {
                    // В буфер обмена — только если окно видно: скрытое окно не должно
                    // подменять то, что человек скопировал в другой программе.
                    let copy = if self.visible {
                        iced::clipboard::write(code.user_code.clone())
                    } else {
                        Task::none()
                    };
                    let poll = poll(code.clone(), seq);
                    self.login.code = Some(code);
                    self.login.since = Some(Instant::now());
                    Task::batch([copy, poll])
                }
                Err(e) => {
                    log(&e);
                    self.login.failed = true;
                    Task::none()
                }
            },
            Message::Code(..) => Task::none(),
            Message::NewCode => self.request_code(),
            Message::OpenLogin => {
                if let Some(code) = &self.login.code {
                    let _ = open::that_detached(&code.verification_url);
                }
                Task::none()
            }
            Message::Polled(seq, p) if seq == self.login.seq && self.api.is_none() => {
                self.polled(p)
            }
            Message::Polled(..) => Task::none(),

            Message::ToggleSearch => self.set_panel(if self.panel == Panel::Search {
                Panel::None
            } else {
                Panel::Search
            }),
            Message::Query(q) => {
                self.query = q;
                self.query_seq += 1;
                let seq = self.query_seq;
                let wait = bg::run(|| {
                    std::thread::sleep(DEBOUNCE);
                    Ok(())
                });
                Task::perform(wait, move |_| Message::Debounced(seq))
            }
            Message::Debounced(seq) if seq == self.query_seq => self.search(),
            Message::Debounced(_) => Task::none(),
            Message::Submit => match self.selected {
                Some(i) if !self.searching && i < self.results.len() => {
                    self.update(Message::Pick(i))
                }
                _ => {
                    self.query_seq += 1;
                    self.search()
                }
            },
            Message::Searched(seq, res) if seq == self.query_seq => {
                self.searching = false;
                match res {
                    Ok(tracks) => self.set_results(tracks),
                    Err(e) => self.fail(e),
                }
            }
            Message::Searched(..) => Task::none(),
            Message::Pick(i) if i < self.results.len() => {
                self.queue = self.results.clone();
                self.wave = None;
                // Волну, которая ещё грузится, отменяем: выбран конкретный трек.
                self.wave_starting = false;
                self.wave_seq += 1;
                Task::batch([self.play_at(i), self.set_panel(Panel::None)])
            }
            Message::Pick(_) => Task::none(),
            Message::Hover(i) => {
                self.selected = Some(i);
                Task::none()
            }
            Message::ListScrolled(y) => {
                self.list_offset = y;
                Task::none()
            }

            Message::StartWave => {
                let Some(api) = self.api.clone() else {
                    return Task::none();
                };
                self.wave_starting = true;
                self.wave_seq += 1;
                let seq = self.wave_seq;
                self.error = None;
                Task::perform(bg::run(move || api.wave_start()), move |r| {
                    Message::WaveLoaded(seq, r)
                })
            }
            Message::WaveLoaded(seq, _) if seq != self.wave_seq => Task::none(),
            Message::WaveLoaded(_, res) => {
                self.wave_starting = false;
                match res {
                    Ok(batch) => {
                        self.wave = Some(Wave {
                            session: batch.session_id,
                            fetching: false,
                        });
                        self.queue = batch.tracks;
                        self.play_at(0)
                    }
                    Err(e) => self.fail(e),
                }
            }
            Message::WaveMore(res) => {
                let Some(w) = &mut self.wave else {
                    return Task::none();
                };
                match res {
                    Ok(batch) if batch.session_id == w.session => {
                        w.fetching = false;
                        // Очередь уже кончилась и ждала пакет: продолжаем.
                        let waiting = self.state == Playback::Idle
                            && self.index == Some(self.queue.len() - 1);
                        self.queue.extend(batch.tracks);
                        if waiting {
                            self.advance()
                        } else {
                            Task::none()
                        }
                    }
                    Ok(_) => Task::none(),
                    // Не страшно: попробуем снова на следующем треке.
                    Err(e) => {
                        log(&e);
                        w.fetching = false;
                        Task::none()
                    }
                }
            }
            Message::Loaded(seq, slot) if seq == self.seq => self.loaded(seq, slot),
            Message::Loaded(..) => Task::none(),
            Message::Cover(seq, res) if seq == self.seq => {
                match res {
                    Ok(cover) => {
                        // Сообщение пришло в одном экземпляре: забираем RGBA без копии.
                        let cover = Arc::try_unwrap(cover).unwrap_or_else(|c| (*c).clone());
                        self.set_look(Look::from_palette(&cover.palette));
                        self.cover = Some(image::Handle::from_rgba(
                            cover.width,
                            cover.height,
                            cover.rgba,
                        ));
                    }
                    Err(e) => {
                        log(&e);
                        self.reset_cover();
                    }
                }
                Task::none()
            }
            Message::Cover(..) => Task::none(),
            Message::Ended(seq) if seq == self.seq => self.advance(),
            Message::Ended(_) => Task::none(),
            // Звуковое устройство пропало или сменилось (наушники): открываем заново
            // и продолжаем трек с того же места и в том же состоянии.
            Message::DeviceLost(seq) if seq == self.player_seq => {
                // Позицию берём у старого плеера: пока окно скрыто, своя не обновляется,
                // а старый колбэк перестал считать, когда устройство пропало.
                let at = self.player.as_ref().map_or(self.position, Player::position);
                let paused = self.state == Playback::Paused;
                self.open_player();
                if self.player.is_none() {
                    // Устройства пока нет (наушники ещё подключаются): попробуем позже.
                    if self.device_retries == 0 {
                        return Task::none();
                    }
                    self.device_retries -= 1;
                    let seq = self.player_seq;
                    return Task::perform(
                        bg::run(|| {
                            std::thread::sleep(Duration::from_secs(2));
                            Ok(())
                        }),
                        move |_| Message::DeviceLost(seq),
                    );
                }
                match self.index {
                    Some(i) if self.state != Playback::Idle => {
                        let task = self.play_at(i);
                        self.resume = Some(Resume {
                            seq: self.seq,
                            at,
                            paused,
                        });
                        task
                    }
                    _ => Task::none(),
                }
            }
            Message::DeviceLost(_) => Task::none(),
            Message::Toggle => match self.state {
                Playback::Playing | Playback::Paused => {
                    let paused = self.state == Playback::Playing;
                    if let Some(p) = &self.player {
                        p.set_paused(paused);
                        self.position = p.position();
                    }
                    self.state = if paused {
                        Playback::Paused
                    } else {
                        Playback::Playing
                    };
                    self.tell_media();
                    Task::none()
                }
                // Очередь кончилась — сыграть последний трек снова; ничего нет — волна.
                Playback::Idle => match self.index {
                    Some(i) => self.play_at(i),
                    None => self.update(Message::StartWave),
                },
                Playback::Loading => Task::none(),
            },
            // В конце очереди волны «вперёд» просит следующий пакет.
            Message::Next if self.index.is_some() => self.advance(),
            Message::Next => Task::none(),
            Message::Prev => {
                let Some(i) = self.index else {
                    return Task::none();
                };
                let audible = matches!(self.state, Playback::Playing | Playback::Paused);
                if i > 0 && !(audible && self.position >= PREV_RESTARTS_AFTER) {
                    self.play_at(i - 1)
                } else if audible {
                    self.seek(Duration::ZERO);
                    Task::none()
                } else {
                    self.play_at(i)
                }
            }
            Message::Seek(x) => {
                if let Some(t) = self.current() {
                    let to = Duration::from_millis((t.duration_ms as f32 * x) as u64);
                    self.seek(to);
                }
                Task::none()
            }
            Message::SetEffect(effect) => {
                self.set_effect(effect);
                Task::none()
            }
            Message::NextEffect => {
                self.set_effect(self.effect.next());
                Task::none()
            }
        }
    }

    fn frame(&mut self) {
        if let Some(f) = &self.fade {
            let t = (f.start.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.0);
            // Плавный старт и финиш.
            self.look = f.from.mix(&f.to, t * t * (3.0 - 2.0 * t));
            if t >= 1.0 {
                self.fade = None;
            }
        }
        if let Some(p) = &self.player
            && self.state == Playback::Playing
        {
            self.position = p.position();
        }
    }

    fn polled(&mut self, p: Poll) -> Task<Message> {
        // Окно со входом спрятали: не спрашиваем сервер каждые 5 секунд и не берём новые
        // коды. Новый код возьмём, когда окно покажут.
        if !self.visible && !matches!(p, Poll::Done(_)) {
            self.login.code = None;
            return Task::none();
        }
        match p {
            Poll::SlowDown => match &mut self.login.code {
                Some(code) => {
                    code.interval += Duration::from_secs(5);
                    poll(code.clone(), self.login.seq)
                }
                None => Task::none(),
            },
            Poll::Pending => match (&self.login.code, self.login.since) {
                (Some(code), Some(since)) if since.elapsed() < code.expires_in => {
                    poll(code.clone(), self.login.seq)
                }
                // Код истёк: молча берём новый.
                _ => self.request_code(),
            },
            Poll::Done(token) => {
                if let Err(e) = config::save_token(&token) {
                    log(&e);
                }
                self.api = Some(Api::new(token.access));
                self.api_gen += 1;
                self.login = Login {
                    seq: self.login.seq,
                    ..Login::default()
                };
                Task::batch([self.resize(), self.fetch_account()])
            }
            Poll::Failed(e) => {
                eprintln!("minip: вход: {e}");
                self.login.failed = true;
                Task::none()
            }
        }
    }

    fn loaded(&mut self, seq: u64, slot: Slot<Result<Loaded>>) -> Task<Message> {
        let Some(res) = slot.take() else {
            return Task::none();
        };
        let Some(p) = &self.player else {
            // Звукового устройства нет: не висеть в «загрузке».
            self.state = Playback::Idle;
            self.error = Some(human(&Error::audio("")));
            return Task::none();
        };
        // После переоткрытия устройства — с того же места и в том же состоянии.
        let start = self
            .resume
            .take_if(|r| r.seq == seq)
            .map_or_else(Start::default, |r| Start {
                at: r.at,
                paused: r.paused,
            });
        let events = self.events.clone();
        let played = res.and_then(|loaded| {
            p.play(loaded, start, move || {
                if let Some(tx) = &events {
                    let _ = tx.unbounded_send(Message::Ended(seq));
                }
            })
        });
        match played {
            Ok(()) => {
                self.state = if start.paused {
                    Playback::Paused
                } else {
                    Playback::Playing
                };
                self.position = start.at;
                self.error = None;
                self.tell_media();
                self.device_retries = DEVICE_RETRIES;
                Task::none()
            }
            Err(e) if e.kind == ErrorKind::Auth => self.fail(e),
            Err(e) => {
                log(&e);
                self.error = Some("Трек не загрузился");
                self.advance()
            }
        }
    }

    /// Клавиши, которые не забрал виджет (поле поиска).
    fn key(&mut self, event: keyboard::Event) -> Task<Message> {
        use keyboard::key::Named;
        if let Some(a) = self.recording {
            return self.record(a, event);
        }
        let keyboard::Event::KeyPressed {
            key,
            physical_key,
            text,
            modifiers,
            ..
        } = event
        else {
            return Task::none();
        };
        // Ctrl+, (⌘, на Mac) — настройки, как принято в программах. Клавишу сверяем
        // физическую: в русской раскладке на ней «б», а не запятая.
        if modifiers.command()
            && physical_key == keyboard::key::Physical::Code(keyboard::key::Code::Comma)
        {
            return self.update(Message::ToggleSettings);
        }
        let expanded = self.panel == Panel::Search;
        match key.as_ref() {
            keyboard::Key::Named(Named::Space)
                if self.panel != Panel::Search && self.api.is_some() =>
            {
                self.update(Message::Toggle)
            }
            keyboard::Key::Named(Named::ArrowDown) if expanded && !self.results.is_empty() => self
                .select(
                    self.selected
                        .map_or(0, |i| (i + 1).min(self.results.len() - 1)),
                ),
            keyboard::Key::Named(Named::ArrowUp) if expanded && !self.results.is_empty() => {
                self.select(self.selected.map_or(0, |i| i.saturating_sub(1)))
            }
            // Tab — следующий эффект визуализатора, Shift+Tab — предыдущий. Не буква: в
            // любой раскладке одна и та же клавиша и не отнимает у поиска первую букву.
            keyboard::Key::Named(Named::Tab) if self.panel == Panel::None && self.api.is_some() => {
                if modifiers.shift() {
                    self.update(Message::SetEffect(self.effect.previous()))
                } else {
                    self.update(Message::NextEffect)
                }
            }
            // Начал печатать в свёрнутом виде — открываем поиск с этой буквой.
            _ if self.panel == Panel::None && self.api.is_some() && !modifiers.command() => {
                match text.filter(|t| t.chars().all(|c| !c.is_control())) {
                    Some(t) => {
                        self.query = t.to_string();
                        Task::batch([
                            self.set_panel(Panel::Search),
                            self.update(Message::Query(self.query.clone())),
                        ])
                    }
                    None => Task::none(),
                }
            }
            _ => Task::none(),
        }
    }

    fn escape(&mut self) -> Task<Message> {
        if self.recording.take().is_some() {
            self.record_error = None;
            Task::none()
        } else if self.panel != Panel::None {
            self.set_panel(Panel::None)
        } else {
            self.hide()
        }
    }

    /// Нажатие во время записи сочетания для `a`.
    fn record(&mut self, a: Action, event: keyboard::Event) -> Task<Message> {
        use keyboard::key::Named;
        let keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            ..
        } = event
        else {
            return Task::none();
        };
        match key.as_ref() {
            // Сам по себе модификатор — ждём основную клавишу.
            keyboard::Key::Named(
                Named::Shift
                | Named::Control
                | Named::Alt
                | Named::AltGraph
                | Named::Super
                | Named::Meta
                | Named::CapsLock,
            ) => {
                return Task::none();
            }
            keyboard::Key::Named(Named::Backspace | Named::Delete) if a == Action::ToggleWindow => {
                self.record_error = Some((a, "Это сочетание нельзя убрать".into()));
                return Task::none();
            }
            keyboard::Key::Named(Named::Backspace | Named::Delete) => {
                self.recording = None;
                self.apply_hotkey(a, None);
                return Task::none();
            }
            _ => {}
        }
        let keyboard::key::Physical::Code(code) = physical_key else {
            return Task::none();
        };
        let mods = hotkey::Mods {
            ctrl: modifiers.control(),
            alt: modifiers.alt(),
            shift: modifiers.shift(),
            logo: modifiers.logo(),
        };
        match hotkey::from_press(mods, &format!("{code:?}")) {
            Some(spec) => {
                self.recording = None;
                self.apply_hotkey(a, Some(spec));
            }
            None => self.record_error = Some((a, NEEDS_MODIFIER.into())),
        }
        Task::none()
    }

    /// Назначить сочетание действию: проверить, что оно не занято другим действием,
    /// зарегистрировать в системе и сохранить.
    fn apply_hotkey(&mut self, a: Action, spec: Option<String>) {
        if let Some(other) = spec.as_deref().and_then(|s| self.settings.conflict(a, s)) {
            self.record_error = Some((a, format!("Уже назначено: {}", other.label())));
            return;
        }
        let Some(h) = &mut self.hotkeys else { return };
        if let Err(e) = h.set(a, spec.as_deref()) {
            self.record_error = Some((a, e.to_string()));
            return;
        }
        self.record_error = None;
        self.hotkey_errors[a.index()] = None;
        if a == Action::ToggleWindow {
            self.hotkey_problem = None;
        }
        // В памяти — то, что зарегистрировано; в файле меняем только это поле.
        self.settings.set_hotkey(a, spec.clone());
        if let Err(e) = config::update_settings(&self.settings, |s| s.set_hotkey(a, spec.clone())) {
            log(&e);
            self.record_error = Some((
                a,
                "Не получилось сохранить: после перезапуска сочетание пропадёт".into(),
            ));
        }
    }

    /// Можно ли менять сочетания: без системных горячих клавиш поля неактивны.
    pub fn hotkeys_available(&self) -> bool {
        self.hotkeys.is_some()
    }

    fn toggle_window(&mut self) -> Task<Message> {
        if self.visible {
            self.hide()
        } else {
            self.show()
        }
    }

    /// Выйти, запомнив, где было окно.
    fn quit(&mut self) -> Task<Message> {
        match self.window {
            Some(id) if self.visible => crate::sys::position(id).map(Message::Quit),
            _ => iced::exit(),
        }
    }

    fn fetch_account(&self) -> Task<Message> {
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        let generation = self.api_gen;
        Task::perform(bg::run(move || api.account()), move |r| {
            Message::Account(generation, r)
        })
    }

    /// Сменить эффект визуализатора и запомнить его. В файле меняем только это поле.
    fn set_effect(&mut self, effect: EffectKind) {
        if effect == self.effect {
            return;
        }
        self.effect = effect;
        self.settings.effect = Some(effect.id().to_string());
        if let Err(e) =
            config::update_settings(&self.settings, |s| s.effect = Some(effect.id().to_string()))
        {
            log(&e);
        }
    }

    /// Запомнить, где окно (если оно не свёрнуто и место изменилось). В файле меняем
    /// только это поле: его могли поправить руками, пока плеер работал.
    fn remember(&mut self, at: Option<[i32; 2]>) {
        let Some(at) = at.filter(|&at| self.settings.window != Some(at)) else {
            return;
        };
        self.settings.window = Some(at);
        if let Err(e) = config::update_settings(&self.settings, |s| s.window = Some(at)) {
            log(&e);
        }
    }

    /// Спрятать окно. Пока оно скрыто, ничего не рисуется: подписка на кадры снята,
    /// визуализатор не заказывает перерисовок, а звук перестаёт копить семплы для спектра.
    fn hide(&mut self) -> Task<Message> {
        // Без трея и горячей клавиши спрятанное окно не вернуть: не прячем.
        let Some(id) = self.window.filter(|_| self.visible && self.can_hide()) else {
            return Task::none();
        };
        self.visible = false;
        if let Some(f) = self.fade.take() {
            self.look = f.to;
        }
        if let Some(p) = &self.player {
            p.set_analysis(false);
        }
        self.recording = None;
        self.record_error = None;
        let collapse = if self.panel != Panel::None {
            self.set_panel(Panel::None)
        } else {
            Task::none()
        };
        Task::batch([
            // Запомнить, куда окно перетащили: в следующий раз оно появится там же.
            crate::sys::position(id).map(Message::Moved),
            collapse,
            window::set_mode(id, window::Mode::Hidden).chain(crate::sys::release_focus(id)),
        ])
    }

    fn show(&mut self) -> Task<Message> {
        let Some(id) = self.window.filter(|_| !self.visible) else {
            return Task::none();
        };
        self.visible = true;
        if let Some(p) = &self.player {
            p.set_analysis(true);
            if self.state == Playback::Playing {
                self.position = p.position();
            }
        }
        // Вход прятали (или он кончился, пока окно было скрыто): код берём сейчас.
        let code = if self.api.is_none() && self.login.code.is_none() && !self.login.failed {
            self.request_code()
        } else {
            Task::none()
        };
        Task::batch([
            crate::sys::take_focus(id)
                .chain(window::set_mode(id, window::Mode::Windowed))
                .chain(window::gain_focus(id)),
            code,
        ])
    }

    /// Выбрать строку результатов и прокрутить список так, чтобы она была видна.
    fn select(&mut self, i: usize) -> Task<Message> {
        self.selected = Some(i);
        let top = i as f32 * view::ROW_PITCH;
        let bottom = top + view::ROW_H;
        let offset = if top < self.list_offset {
            top
        } else if bottom > self.list_offset + view::LIST_H {
            bottom - view::LIST_H
        } else {
            return Task::none();
        };
        self.list_offset = offset;
        operation::scroll_to(
            LIST_ID,
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(offset),
            },
        )
    }

    fn set_results(&mut self, tracks: Vec<Track>) -> Task<Message> {
        self.results = tracks.into_iter().filter(|t| t.available).collect();
        self.rows = self
            .results
            .iter()
            .map(|t| Row {
                title: t.title.clone(),
                artists: t.artists_line(),
                length: view::clock(Duration::from_millis(t.duration_ms)),
            })
            .collect();
        self.selected = (!self.results.is_empty()).then_some(0);
        self.list_offset = 0.0;
        self.error = None;
        operation::scroll_to(
            LIST_ID,
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(0.0),
            },
        )
    }

    /// Создать системные медиакнопки, когда есть и окно, и канал событий. Один раз.
    fn open_media(&mut self) {
        let (None, Some(handle), Some(tx)) = (&self.media, self.window_handle, &self.events) else {
            return;
        };
        let tx = tx.clone();
        let on_event = move |e| {
            let _ = tx.unbounded_send(Message::Media(e));
        };
        match MediaControls::new(handle.map(|h| h as *mut std::ffi::c_void), on_event) {
            Ok(m) => self.media = Some(m),
            Err(e) => log(&e),
        }
    }

    /// Сказать системе, играет ли трек и с какого места: она сама двигает шкалу
    /// в своей панели, поэтому звать только когда что-то меняется.
    fn tell_media(&mut self) {
        let playing = self.state == Playback::Playing;
        if let Some(m) = &mut self.media
            && let Err(e) = m.set_playback(playing, Some(self.position))
        {
            log(&e);
        }
    }

    /// Открыть звуковое устройство. Сообщение о его потере придёт с текущим номером.
    fn open_player(&mut self) {
        self.player_seq += 1;
        let seq = self.player_seq;
        let events = self.events.clone();
        let lost = move || {
            if let Some(tx) = &events {
                let _ = tx.unbounded_send(Message::DeviceLost(seq));
            }
        };
        // Старый плеер выбрасываем до открытия нового: он держит устройство.
        self.player = None;
        match Player::new(lost) {
            Ok(p) => {
                p.set_analysis(self.visible);
                self.player = Some(p);
            }
            Err(e) => self.error = Some(human(&e)),
        }
    }

    /// Показать ошибку. Если вход больше не действует, вернуться к нему.
    fn fail(&mut self, e: Error) -> Task<Message> {
        log(&e);
        if e.kind != ErrorKind::Auth {
            self.error = Some(human(&e));
            return Task::none();
        }
        self.logout(true)
    }

    /// Выйти из аккаунта: забыть токен, остановить музыку, показать вход.
    /// `expired` — вход кончился сам, а не пользователь вышел.
    fn logout(&mut self, expired: bool) -> Task<Message> {
        config::clear_token();
        self.api = None;
        self.api_gen += 1;
        self.account = None;
        self.error = None;
        self.recording = None;
        self.record_error = None;
        self.panel = Panel::None;
        // Всё, что ещё в пути от прошлого входа (трек, поиск, волна), отбросится.
        self.seq += 1;
        self.wave_seq += 1;
        self.query_seq += 1;
        self.query.clear();
        self.results.clear();
        self.rows.clear();
        self.selected = None;
        self.searching = false;
        self.wave_starting = false;
        self.resume = None;
        if let Some(m) = &mut self.media
            && let Err(e) = m.clear()
        {
            log(&e);
        }
        if let Some(p) = &self.player {
            p.stop();
        }
        self.state = Playback::Idle;
        self.queue.clear();
        self.index = None;
        self.wave = None;
        self.cover = None;
        self.look = Look::default();
        self.fade = None;
        self.login.expired = expired;
        // Скрытое окно не просит код: попросит, когда его покажут.
        if !self.visible {
            self.login.code = None;
            return self.resize();
        }
        let code = self.request_code();
        Task::batch([self.resize(), code])
    }

    fn request_code(&mut self) -> Task<Message> {
        self.login = Login {
            seq: self.login.seq + 1,
            expired: self.login.expired,
            ..Login::default()
        };
        let seq = self.login.seq;
        Task::perform(bg::run(auth::request_code), move |r| Message::Code(seq, r))
    }

    fn set_panel(&mut self, panel: Panel) -> Task<Message> {
        self.panel = panel;
        if panel != Panel::Settings {
            self.recording = None;
            self.record_error = None;
        }
        let resize = self.resize();
        if panel == Panel::Search {
            Task::batch([
                resize,
                operation::focus(SEARCH_ID),
                operation::move_cursor_to_end(SEARCH_ID),
            ])
        } else {
            resize
        }
    }

    /// Подогнать высоту окна под то, что в нём показано.
    fn resize(&self) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        let height = match (self.api.is_some(), self.panel) {
            (false, _) => LOGIN,
            (true, Panel::None) => COLLAPSED,
            (true, _) => EXPANDED,
        };
        window::resize(id, Size::new(WIDTH, height))
    }

    fn search(&mut self) -> Task<Message> {
        let q = self.query.trim().to_string();
        let Some(api) = self.api.clone().filter(|_| !q.is_empty()) else {
            self.searching = false;
            self.results.clear();
            self.rows.clear();
            self.selected = None;
            return Task::none();
        };
        self.searching = true;
        let seq = self.query_seq;
        Task::perform(bg::run(move || api.search(&q)), move |r| {
            Message::Searched(seq, r)
        })
    }

    fn seek(&mut self, to: Duration) {
        if let Some(p) = &self.player
            && matches!(self.state, Playback::Playing | Playback::Paused)
        {
            p.seek(to);
            self.position = to;
            self.tell_media();
        }
    }

    fn play_at(&mut self, i: usize) -> Task<Message> {
        let (Some(api), Some(track)) = (self.api.clone(), self.queue.get(i).cloned()) else {
            return Task::none();
        };
        // Устройство не открылось раньше (или пропало) — пробуем снова.
        if self.player.is_none() {
            self.open_player();
        }
        // Старый трек замолкает сразу, а не доигрывает, пока грузится новый.
        if let Some(p) = &self.player {
            p.stop();
        }
        self.index = Some(i);
        self.seq += 1;
        let seq = self.seq;
        self.state = Playback::Loading;
        self.position = Duration::ZERO;
        self.resume = None;
        if let Some(m) = &mut self.media {
            let duration = Duration::from_millis(track.duration_ms);
            let cover = track.cover_url(200);
            if let Err(e) = m.set_track(
                &track.title,
                &track.artists_line(),
                cover.as_deref(),
                duration,
            ) {
                log(&e);
            }
        }
        let id = track.id.clone();
        let load = Task::perform(
            bg::run(move || Player::load(&api.stream(&id)?.url)),
            move |r| Message::Loaded(seq, Slot::new(r)),
        );
        let cover = match track.cover_url(200) {
            Some(url) => Task::perform(
                bg::run(move || minip_core::cover::load(&url).map(Arc::new)),
                move |r| Message::Cover(seq, r),
            ),
            None => {
                self.reset_cover();
                Task::none()
            }
        };
        Task::batch([load, cover, self.wave_refill()])
    }

    /// Следующий трек, а если очередь кончилась — тишина (волна догрузит и продолжит).
    fn advance(&mut self) -> Task<Message> {
        match self.index {
            Some(i) if i + 1 < self.queue.len() => self.play_at(i + 1),
            _ => {
                if let Some(p) = &self.player {
                    p.stop();
                }
                self.state = Playback::Idle;
                // Последний трек остаётся в панели системы, на паузе: между пакетами
                // волны панель не мигает.
                self.tell_media();
                self.wave_refill()
            }
        }
    }

    /// Волна: за два трека до конца очереди просим у сервера следующий пакет.
    fn wave_refill(&mut self) -> Task<Message> {
        let (Some(w), Some(api), Some(i)) = (&mut self.wave, self.api.clone(), self.index) else {
            return Task::none();
        };
        if w.fetching || i + 2 < self.queue.len() {
            return Task::none();
        }
        w.fetching = true;
        let session = w.session.clone();
        // Сервер подбирает следующие треки с учётом последних прозвучавших.
        let recent: Vec<String> = self.queue[self.queue.len().saturating_sub(5)..]
            .iter()
            .map(Track::full_id)
            .collect();
        Task::perform(
            bg::run(move || api.wave_more(&session, &recent)),
            Message::WaveMore,
        )
    }

    fn reset_cover(&mut self) {
        self.cover = None;
        self.set_look(Look::default());
    }

    /// Сменить цвета: плавно, если окно видно, иначе сразу.
    fn set_look(&mut self, to: Look) {
        if to == self.look {
            return;
        }
        if self.visible {
            self.fade = Some(Fade {
                from: self.look.clone(),
                to,
                start: Instant::now(),
            });
        } else {
            self.look = to;
            self.fade = None;
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run(events),
            event::listen_with(on_event),
            match self.ticks() {
                Some(fps) => Subscription::run_with(fps, ticker),
                None => Subscription::none(),
            },
        ])
    }

    pub fn view(&self, _: window::Id) -> iced::Element<'_, Message> {
        view::root(self)
    }
}

/// Esc и стрелки нужны всегда, даже когда фокус в поле поиска (оно забирает их себе);
/// остальные клавиши — только те, что не забрал виджет.
fn on_event(event: iced::Event, status: event::Status, _: window::Id) -> Option<Message> {
    use keyboard::key::Named;
    let e = match event {
        iced::Event::Keyboard(e) => e,
        iced::Event::Window(window::Event::Unfocused) => return Some(Message::Unfocused),
        iced::Event::Window(window::Event::CloseRequested) => return Some(Message::CloseRequested),
        _ => return None,
    };
    match &e {
        keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(Named::Escape),
            ..
        } => Some(Message::Escape),
        keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(Named::ArrowUp | Named::ArrowDown),
            ..
        } => Some(Message::Key(e)),
        _ if status == event::Status::Ignored => Some(Message::Key(e)),
        _ => None,
    }
}

/// Зарегистрировать сочетания из настроек. Ошибки — по действиям, в порядке `Action::ALL`.
fn register_hotkeys(settings: &Settings) -> (Option<Hotkeys>, [Option<String>; Action::COUNT]) {
    let mut errors: [Option<String>; Action::COUNT] = Default::default();
    let mut hotkeys = match Hotkeys::new() {
        Ok(h) => h,
        Err(e) => {
            log(&e);
            errors[Action::ToggleWindow.index()] = Some(e.to_string());
            return (None, errors);
        }
    };
    for a in Action::ALL {
        if let Err(e) = hotkeys.set(a, settings.hotkey(a)) {
            log(&e);
            errors[a.index()] = Some(e.to_string());
        }
    }
    (Some(hotkeys), errors)
}

/// Клик по иконке трея сначала забирает фокус у окна, а потом приходит сам клик.
const BLUR_CLICK: Duration = Duration::from_millis(400);

const NEEDS_MODIFIER: &str = if cfg!(target_os = "macos") {
    "Нужна клавиша вместе с ⌃, ⌥, ⇧ или ⌘"
} else {
    "Нужна клавиша вместе с Ctrl, Alt, Shift или Win"
};

/// Сколько раз пробовать открыть пропавшее звуковое устройство.
const DEVICE_RETRIES: u8 = 5;

/// Ошибка для человека. Подробности — в лог.
fn human(e: &Error) -> &'static str {
    match e.kind {
        ErrorKind::Network => "Нет связи с Яндекс Музыкой",
        ErrorKind::Server => "Яндекс Музыка не ответила",
        ErrorKind::Audio => "Нет звука: проверь устройство вывода",
        ErrorKind::Auth => "Вход истёк, войди заново",
        ErrorKind::Other => "Что-то пошло не так",
    }
}

fn log(e: &Error) {
    eprintln!("minip: {e}");
}

/// Сообщения `Frame` с частотой `fps`, пока подписка жива.
fn ticker(fps: &u32) -> impl iced::futures::Stream<Item = Message> + use<> {
    let period = Duration::from_secs_f64(1.0 / f64::from(*fps));
    iced::stream::channel(1, async move |mut out| {
        let (mut tx, mut rx) = mpsc::channel::<()>(1);
        // Поток живёт, пока жива подписка: когда кадры не нужны, приёмник выбрасывается,
        // отправка падает с ошибкой «закрыто», и поток выходит.
        let spawned = std::thread::Builder::new()
            .name("frames".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(period);
                    if let Err(e) = tx.try_send(())
                        && e.is_disconnected()
                    {
                        return;
                    }
                }
            });
        if spawned.is_err() {
            return;
        }
        while rx.next().await.is_some() {
            if out.send(Message::Frame).await.is_err() {
                return;
            }
        }
    })
}

/// Канал для событий не из интерфейса: конец трека и потеря устройства из звукового
/// потока, дальше — горячая клавиша и трей.
fn events() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(16, async |mut out| {
        let (tx, mut rx) = mpsc::unbounded();
        let _ = out.send(Message::Events(tx)).await;
        while let Some(m) = rx.next().await {
            let _ = out.send(m).await;
        }
    })
}

fn poll(code: DeviceCode, seq: u64) -> Task<Message> {
    let wait = bg::run(move || {
        std::thread::sleep(code.interval);
        Ok(auth::poll(&code))
    });
    Task::perform(wait, move |r| {
        Message::Polled(seq, r.unwrap_or_else(|e| Poll::Failed(e.to_string())))
    })
}

fn window_settings(height: f32) -> window::Settings {
    window::Settings {
        size: Size::new(WIDTH, height),
        // Вверху по центру экрана; запомненное место ставится после открытия (sys::place).
        position: window::Position::SpecificWith(|win, screen| {
            iced::Point::new((screen.width - win.width) / 2.0, 48.0)
        }),
        // Открываем скрытым: показываем, когда окно уже на своём месте.
        visible: false,
        // Свёрнутое окно без кнопки в панели задач не вернуть: сворачивать нельзя.
        minimizable: false,
        // Закрытие обрабатываем сами: сначала запоминаем, где было окно.
        exit_on_close_request: false,
        resizable: false,
        decorations: false,
        // Видна в Alt+Tab. Та же, что в трее и у .exe.
        icon: window::icon::from_rgba(minip_core::brand::icon(64), 64, 64).ok(),
        // Windows 11 сам скругляет углы и рисует тень, прозрачность не нужна.
        // Прозрачное окно там даёт светлую кайму по краю: полупрозрачные пиксели
        // смешиваются с рабочим столом не так, как ждёт система.
        transparent: !cfg!(windows),
        level: window::Level::AlwaysOnTop,
        #[cfg(target_os = "windows")]
        platform_specific: window::settings::PlatformSpecific {
            skip_taskbar: true,
            undecorated_shadow: true,
            corner_preference: window::settings::platform::CornerPreference::Round,
            ..Default::default()
        },
        ..Default::default()
    }
}
