//! Состояние приложения и реакция на события.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc;
use iced::futures::{SinkExt as _, StreamExt as _};
use iced::widget::{image, operation};
use iced::{Size, Subscription, Task, keyboard, window};
use yminip_core::api::{Api, WaveBatch};
use yminip_core::audio::{Loaded, Player, Spectrum};
use yminip_core::auth::{self, DeviceCode, Poll};
use yminip_core::cover::Cover;
use yminip_core::model::Track;
use yminip_core::{Error, ErrorKind, Result, config};

use crate::bg::{self, Slot};
use crate::look::Look;

use crate::view::{COLLAPSED, EXPANDED};

pub const WIDTH: f32 = 440.0;
pub const BARS: usize = 56;
/// Частота кадров визуализатора.
const FPS: u32 = 60;
pub const SEARCH_ID: &str = "search";
/// Сколько ждать после последней буквы, прежде чем искать.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// «Назад» в первые секунды трека — на прошлый трек, дальше — в начало текущего.
const PREV_RESTARTS_AFTER: Duration = Duration::from_secs(3);

pub struct App {
    window: Option<window::Id>,
    events: Option<mpsc::UnboundedSender<Message>>,
    pub(crate) look: Look,
    pub(crate) api: Option<Api>,
    pub(crate) login: Login,
    pub(crate) error: Option<String>,

    player: Option<Player>,
    /// Номер открытия звукового устройства: старые сообщения о его потере отбрасываются.
    player_seq: u64,
    /// После переоткрытия устройства продолжить трек с этого места.
    resume_at: Option<Duration>,
    spectrum: Spectrum,
    pub(crate) bars: Vec<f32>,

    pub(crate) expanded: bool,
    pub(crate) query: String,
    query_seq: u64,
    pub(crate) searching: bool,
    pub(crate) results: Vec<Track>,
    pub(crate) selected: Option<usize>,

    pub(crate) queue: Vec<Track>,
    pub(crate) index: Option<usize>,
    wave: Option<Wave>,
    /// Номер запуска трека: растёт с каждым треком, ответы для прошлых отбрасываются.
    seq: u64,
    pub(crate) loading: bool,
    pub(crate) paused: bool,
    pub(crate) position: Duration,
    pub(crate) cover: Option<image::Handle>,
}

#[derive(Default)]
pub struct Login {
    pub code: Option<DeviceCode>,
    pub since: Option<Instant>,
    pub failed: Option<String>,
}

struct Wave {
    session: String,
    fetching: bool,
}

#[derive(Clone)]
pub enum Message {
    Opened(window::Id),
    Events(mpsc::UnboundedSender<Message>),
    Frame,
    Drag,
    Key(keyboard::Event),

    Code(Result<DeviceCode>),
    Polled(Poll),
    OpenLogin,
    NewCode,

    ToggleSearch,
    Query(String),
    Debounced(u64),
    Searched(u64, Result<Vec<Track>>),
    Submit,
    Pick(usize),

    StartWave,
    WaveLoaded(Result<WaveBatch>),
    WaveMore(Result<WaveBatch>),
    Loaded(u64, Slot<Result<Loaded>>),
    Cover(u64, Result<Arc<Cover>>),
    Ended(u64),
    DeviceLost(u64),
    Toggle,
    Next,
    Prev,
    Seek(f32),
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let api = config::load_token().map(|t| Api::new(t.access));
        let (_, open) = window::open(window_settings(COLLAPSED));
        let start = if api.is_none() {
            request_code()
        } else {
            Task::none()
        };
        let app = Self {
            window: None,
            events: None,
            look: Look::default(),
            api,
            login: Login::default(),
            error: None,
            player: None,
            player_seq: 0,
            resume_at: None,
            spectrum: Spectrum::new(BARS),
            bars: vec![0.0; BARS],
            expanded: false,
            query: String::new(),
            query_seq: 0,
            searching: false,
            results: Vec::new(),
            selected: None,
            queue: Vec::new(),
            index: None,
            wave: None,
            seq: 0,
            loading: false,
            paused: false,
            position: Duration::ZERO,
            cover: None,
        };
        (app, Task::batch([open.map(Message::Opened), start]))
    }

    pub fn look(&self) -> &Look {
        &self.look
    }

    pub fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.queue.get(i))
    }

    /// Играет ли что-то прямо сейчас (не пауза и не загрузка).
    fn playing(&self) -> bool {
        self.current().is_some() && !self.paused && !self.loading
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Opened(id) => {
                self.window = Some(id);
                Task::batch([crate::sys::style_window(id), window::gain_focus(id)])
            }
            // Канал событий готов: теперь звуку есть куда сообщать о конце трека.
            Message::Events(tx) => {
                self.events = Some(tx);
                self.open_player();
                Task::none()
            }
            Message::Frame => {
                if let Some(p) = &self.player {
                    self.bars
                        .copy_from_slice(self.spectrum.update(&p.samples()));
                    self.position = p.position();
                }
                Task::none()
            }
            Message::Drag => self.window.map_or_else(Task::none, window::drag),
            Message::Key(event) => self.key(event),

            Message::Code(Ok(code)) => {
                let copy = iced::clipboard::write(code.user_code.clone());
                let poll = poll(code.clone());
                self.login = Login {
                    code: Some(code),
                    since: Some(Instant::now()),
                    failed: None,
                };
                Task::batch([copy, poll])
            }
            Message::Code(Err(e)) => {
                self.login.failed = Some(e.to_string());
                Task::none()
            }
            Message::NewCode => {
                self.login = Login::default();
                request_code()
            }
            Message::OpenLogin => {
                if let Some(code) = &self.login.code {
                    let _ = open::that_detached(&code.verification_url);
                }
                Task::none()
            }
            Message::Polled(Poll::SlowDown) => match &mut self.login.code {
                Some(code) => {
                    code.interval += Duration::from_secs(5);
                    poll(code.clone())
                }
                None => Task::none(),
            },
            Message::Polled(Poll::Pending) => match (&self.login.code, self.login.since) {
                (Some(code), Some(since)) if since.elapsed() < code.expires_in => {
                    poll(code.clone())
                }
                // Код истёк: молча берём новый.
                _ => request_code(),
            },
            Message::Polled(Poll::Done(token)) => {
                if let Err(e) = config::save_token(&token) {
                    self.error = Some(e.to_string());
                }
                self.api = Some(Api::new(token.access));
                self.login = Login::default();
                Task::none()
            }
            Message::Polled(Poll::Failed(e)) => {
                self.login.failed = Some(e);
                Task::none()
            }

            Message::ToggleSearch => self.set_expanded(!self.expanded),
            Message::Query(q) => {
                self.query = q;
                self.query_seq += 1;
                let seq = self.query_seq;
                Task::perform(
                    bg::run(|| {
                        std::thread::sleep(DEBOUNCE);
                        Ok(())
                    }),
                    move |_| Message::Debounced(seq),
                )
            }
            Message::Debounced(seq) if seq == self.query_seq => self.search(),
            Message::Debounced(_) => Task::none(),
            Message::Submit => match self.selected {
                Some(i) if !self.searching => self.update(Message::Pick(i)),
                _ => {
                    self.query_seq += 1;
                    self.search()
                }
            },
            Message::Searched(seq, res) if seq == self.query_seq => {
                self.searching = false;
                match res {
                    Ok(tracks) => {
                        self.results = tracks.into_iter().filter(|t| t.available).collect();
                        self.selected = (!self.results.is_empty()).then_some(0);
                        self.error = None;
                    }
                    Err(e) => return self.fail(e),
                }
                Task::none()
            }
            Message::Searched(..) => Task::none(),
            Message::Pick(i) => {
                self.queue = self.results.clone();
                self.wave = None;
                Task::batch([self.play_at(i), self.set_expanded(false)])
            }

            Message::StartWave => {
                let Some(api) = self.api.clone() else {
                    return Task::none();
                };
                Task::perform(bg::run(move || api.wave_start()), Message::WaveLoaded)
            }
            Message::WaveLoaded(Ok(batch)) => {
                self.wave = Some(Wave {
                    session: batch.session_id,
                    fetching: false,
                });
                self.queue = batch.tracks;
                self.play_at(0)
            }
            Message::WaveMore(Ok(batch)) => {
                if let Some(w) = &mut self.wave {
                    w.fetching = false;
                    self.queue.extend(batch.tracks);
                }
                Task::none()
            }
            Message::WaveLoaded(Err(e)) | Message::WaveMore(Err(e)) => {
                if let Some(w) = &mut self.wave {
                    w.fetching = false;
                }
                self.fail(e)
            }
            Message::Loaded(seq, slot) if seq == self.seq => {
                self.loading = false;
                let (Some(res), Some(p)) = (slot.take(), &self.player) else {
                    return Task::none();
                };
                let events = self.events.clone();
                let played = res.and_then(|loaded| {
                    p.play(loaded, move || {
                        if let Some(tx) = &events {
                            let _ = tx.unbounded_send(Message::Ended(seq));
                        }
                    })
                });
                match played {
                    Ok(()) => {
                        if let Some(at) = self.resume_at.take() {
                            p.seek(at);
                            self.position = at;
                        }
                        self.paused = false;
                        self.error = None;
                        Task::none()
                    }
                    Err(e) => self.fail(e),
                }
            }
            Message::Loaded(..) => Task::none(),
            Message::Cover(seq, Ok(cover)) if seq == self.seq => {
                self.look = Look::from_palette(&cover.palette);
                self.cover = Some(image::Handle::from_rgba(
                    cover.width,
                    cover.height,
                    cover.rgba.clone(),
                ));
                Task::none()
            }
            Message::Cover(..) => Task::none(),
            Message::Ended(seq) if seq == self.seq => self.next(),
            Message::Ended(_) => Task::none(),
            // Звуковое устройство пропало или сменилось (наушники): открываем заново
            // и продолжаем трек с того же места.
            Message::DeviceLost(seq) if seq == self.player_seq => {
                let at = self.position;
                self.open_player();
                match self.index {
                    Some(i) if self.player.is_some() => {
                        self.resume_at = Some(at);
                        self.play_at(i)
                    }
                    _ => Task::none(),
                }
            }
            Message::DeviceLost(_) => Task::none(),
            Message::Toggle => {
                if let Some(p) = &self.player
                    && self.current().is_some()
                {
                    self.paused = !self.paused;
                    if self.paused { p.pause() } else { p.resume() }
                }
                Task::none()
            }
            Message::Next => self.next(),
            Message::Prev => match (self.index, &self.player) {
                (Some(i), Some(p)) if i > 0 && p.position() < PREV_RESTARTS_AFTER => {
                    self.play_at(i - 1)
                }
                (Some(_), Some(p)) => {
                    p.seek(Duration::ZERO);
                    self.position = Duration::ZERO;
                    Task::none()
                }
                _ => Task::none(),
            },
            Message::Seek(x) => {
                if let (Some(p), Some(t)) = (&self.player, self.current()) {
                    let to = Duration::from_millis((t.duration_ms as f32 * x) as u64);
                    p.seek(to);
                    self.position = to;
                }
                Task::none()
            }
        }
    }

    fn key(&mut self, event: keyboard::Event) -> Task<Message> {
        use keyboard::key::Named;
        let keyboard::Event::KeyPressed {
            key,
            text,
            modifiers,
            ..
        } = event
        else {
            return Task::none();
        };
        match key.as_ref() {
            keyboard::Key::Named(Named::Escape) if self.expanded => self.set_expanded(false),
            // Пока нет горячей клавиши и трея, Esc в свёрнутом виде закрывает приложение.
            keyboard::Key::Named(Named::Escape) => iced::exit(),
            keyboard::Key::Named(Named::Space) if !self.expanded => self.update(Message::Toggle),
            keyboard::Key::Named(Named::ArrowDown) if self.expanded => {
                self.selected = Some(
                    self.selected
                        .map_or(0, |i| (i + 1).min(self.results.len().saturating_sub(1))),
                );
                Task::none()
            }
            keyboard::Key::Named(Named::ArrowUp) if self.expanded => {
                self.selected = self.selected.map(|i| i.saturating_sub(1));
                Task::none()
            }
            // Начал печатать в свёрнутом виде — открываем поиск с этой буквой.
            _ if !self.expanded && self.api.is_some() && !modifiers.command() => {
                match text.filter(|t| t.chars().all(|c| !c.is_control())) {
                    Some(t) => {
                        self.query = t.to_string();
                        Task::batch([
                            self.set_expanded(true),
                            self.update(Message::Query(self.query.clone())),
                        ])
                    }
                    None => Task::none(),
                }
            }
            _ => Task::none(),
        }
    }

    /// Открыть звуковое устройство. Сообщение о его потере придёт с текущим номером.
    fn open_player(&mut self) {
        self.player_seq += 1;
        let seq = self.player_seq;
        let events = self.events.clone();
        let lost = move |_: String| {
            if let Some(tx) = &events {
                let _ = tx.unbounded_send(Message::DeviceLost(seq));
            }
        };
        // Старый плеер выбрасываем до открытия нового: он держит устройство.
        self.player = None;
        match Player::new(lost) {
            Ok(p) => self.player = Some(p),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Показать ошибку. Если токен больше не действует, вернуться ко входу.
    fn fail(&mut self, e: Error) -> Task<Message> {
        if e.kind == ErrorKind::Auth {
            config::clear_token();
            self.api = None;
            self.error = None;
            self.login = Login::default();
            return Task::batch([self.set_expanded(false), request_code()]);
        }
        self.error = Some(e.to_string());
        Task::none()
    }

    fn set_expanded(&mut self, expanded: bool) -> Task<Message> {
        self.expanded = expanded;
        let Some(id) = self.window else {
            return Task::none();
        };
        let resize = window::resize(
            id,
            Size::new(WIDTH, if expanded { EXPANDED } else { COLLAPSED }),
        );
        if expanded {
            Task::batch([
                resize,
                operation::focus(SEARCH_ID),
                operation::move_cursor_to_end(SEARCH_ID),
            ])
        } else {
            resize
        }
    }

    fn search(&mut self) -> Task<Message> {
        let q = self.query.trim().to_string();
        let Some(api) = self.api.clone().filter(|_| !q.is_empty()) else {
            self.results.clear();
            self.selected = None;
            return Task::none();
        };
        self.searching = true;
        let seq = self.query_seq;
        Task::perform(bg::run(move || api.search(&q)), move |r| {
            Message::Searched(seq, r)
        })
    }

    fn play_at(&mut self, i: usize) -> Task<Message> {
        let (Some(api), Some(track)) = (self.api.clone(), self.queue.get(i).cloned()) else {
            return Task::none();
        };
        self.index = Some(i);
        self.seq += 1;
        let seq = self.seq;
        self.loading = true;
        self.position = Duration::ZERO;
        let id = track.id.clone();
        let load = Task::perform(
            bg::run(move || Player::load(&api.stream(&id)?.url)),
            move |r| Message::Loaded(seq, Slot::new(r)),
        );
        let cover = match track.cover_url(200) {
            Some(url) => Task::perform(
                bg::run(move || yminip_core::cover::load(&url).map(Arc::new)),
                move |r| Message::Cover(seq, r),
            ),
            None => Task::none(),
        };
        Task::batch([load, cover, self.wave_refill()])
    }

    fn next(&mut self) -> Task<Message> {
        match self.index {
            Some(i) if i + 1 < self.queue.len() => self.play_at(i + 1),
            _ => Task::none(),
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

    pub fn subscription(&self) -> Subscription<Message> {
        let animating = self.playing() || self.bars.iter().any(|&b| b > 0.0);
        Subscription::batch([
            Subscription::run(events),
            keyboard::listen().map(Message::Key),
            if animating {
                Subscription::run_with(FPS, ticker)
            } else {
                Subscription::none()
            },
        ])
    }

    pub fn view(&self, _: window::Id) -> iced::Element<'_, Message> {
        crate::view::root(self)
    }
}

/// Кадры визуализатора по своему таймеру, а не по частоте монитора: звук обновляет
/// спектр ~100 раз в секунду, и 240 кадров на 240-герцовом мониторе тратят вчетверо
/// больше процессора, почти ничего не добавляя на экране. Сглаживание полосок
/// считается по времени, так что на любой частоте они двигаются одинаково.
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

/// Канал для событий не из интерфейса: конец трека из звукового потока,
/// дальше — горячая клавиша и трей.
fn events() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(16, async |mut out| {
        let (tx, mut rx) = mpsc::unbounded();
        let _ = out.send(Message::Events(tx)).await;
        while let Some(m) = rx.next().await {
            let _ = out.send(m).await;
        }
    })
}

fn request_code() -> Task<Message> {
    Task::perform(bg::run(auth::request_code), Message::Code)
}

fn poll(code: DeviceCode) -> Task<Message> {
    Task::perform(
        bg::run(move || {
            std::thread::sleep(code.interval);
            Ok(auth::poll(&code))
        }),
        |r| Message::Polled(r.unwrap_or_else(|e| Poll::Failed(e.to_string()))),
    )
}

fn window_settings(height: f32) -> window::Settings {
    window::Settings {
        size: Size::new(WIDTH, height),
        // Первый запуск: вверху по центру экрана.
        position: window::Position::SpecificWith(|win, screen| {
            iced::Point::new((screen.width - win.width) / 2.0, 48.0)
        }),
        resizable: false,
        decorations: false,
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
