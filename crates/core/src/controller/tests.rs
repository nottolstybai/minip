//! Сценарии контроллера: без сети, звука и ожиданий. Работы не выполняются —
//! тест сам подаёт их результаты; таймеры срабатывают, когда тест скажет.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::api::WaveBatch;
use crate::auth::Poll;
use crate::media::MediaEvent;
use crate::model::WaveEvent;

// ——— Подставки ———

/// Что контроллер делал со звуком.
#[derive(Debug, Clone, PartialEq)]
enum Call {
    /// Трек, с какого места, на паузе ли.
    Play(String, Duration, bool),
    Stop,
    Paused(bool),
    Seek(Duration),
    Analysis(bool),
    Volume(f32),
}

/// Общее для всех поддельных устройств одного теста.
#[derive(Default)]
struct Deck {
    calls: RefCell<Vec<Call>>,
    position: Cell<Duration>,
    /// Как пройдут следующие открытия устройства: false — не откроется.
    opens: RefCell<VecDeque<bool>>,
    opened: Cell<u32>,
}

struct Fake {
    deck: Rc<Deck>,
    ring: SampleRing,
}

impl Fake {
    fn call(&self, c: Call) {
        self.deck.calls.borrow_mut().push(c);
    }
}

impl Audio for Fake {
    /// Загруженный трек — просто его id.
    type Track = String;

    fn play(
        &self,
        track: String,
        start: Start,
        _on_end: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        self.deck.position.set(start.at);
        self.call(Call::Play(track, start.at, start.paused));
        Ok(())
    }
    fn stop(&self) {
        self.call(Call::Stop);
    }
    fn set_paused(&self, paused: bool) {
        self.call(Call::Paused(paused));
    }
    fn position(&self) -> Duration {
        self.deck.position.get()
    }
    fn seek(&self, to: Duration) {
        self.deck.position.set(to);
        self.call(Call::Seek(to));
    }
    fn set_analysis(&self, on: bool) {
        self.call(Call::Analysis(on));
    }
    fn set_volume(&self, level: f32) {
        self.call(Call::Volume(level));
    }
    fn samples(&self) -> &SampleRing {
        &self.ring
    }
}

#[derive(Default)]
struct Saved {
    token: Option<String>,
    cleared: u32,
    playback: Option<(f32, bool)>,
}

struct MemStore(Rc<RefCell<Saved>>);

impl Store for MemStore {
    fn save_token(&mut self, token: &SavedToken) -> Result<()> {
        self.0.borrow_mut().token = Some(token.access.clone());
        Ok(())
    }
    fn clear_token(&mut self) {
        let mut s = self.0.borrow_mut();
        s.token = None;
        s.cleared += 1;
    }
    fn save_playback(&mut self, volume: f32, shuffle: bool) -> Result<()> {
        self.0.borrow_mut().playback = Some((volume, shuffle));
        Ok(())
    }
}

/// «Сейчас» для тестов, секунды Unix.
const NOW: u64 = 1_800_000_000;
const DAY: u64 = 24 * 60 * 60;

fn token() -> SavedToken {
    SavedToken {
        access: "токен".into(),
        refresh: None,
        expires_at: None,
    }
}

/// Вход, который можно продлить; `expires_at` — когда кончится.
fn renewable(expires_at: Option<u64>) -> SavedToken {
    SavedToken {
        access: "старый".into(),
        refresh: Some("продлить".into()),
        expires_at,
    }
}

fn track(id: &str) -> Track {
    Track {
        id: id.into(),
        album_id: Some(format!("a{id}")),
        title: format!("Трек {id}"),
        version: None,
        artists: vec!["Исполнитель".into()],
        cover_uri: Some(format!("avatars.example/{id}/%%")),
        duration_ms: 200_000,
        available: true,
    }
}

fn tracks(ids: &[&str]) -> Vec<Track> {
    ids.iter().map(|id| track(id)).collect()
}

fn batch(session: &str, ids: &[&str]) -> WaveBatch {
    WaveBatch {
        session_id: session.into(),
        batch_id: "b".into(),
        tracks: tracks(ids),
    }
}

fn code() -> DeviceCode {
    DeviceCode {
        device_code: "внутренний".into(),
        user_code: "K7Q-4ZP".into(),
        verification_url: "https://ya.ru/device".into(),
        interval: Duration::from_secs(5),
        expires_in: Duration::from_secs(300),
    }
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// Контроллер с подставками и последней выдачей.
struct Rig {
    c: Controller<Fake>,
    fx: Effects,
    deck: Rc<Deck>,
    saved: Rc<RefCell<Saved>>,
    signals: Arc<Mutex<Vec<Signal>>>,
}

impl Rig {
    /// Вошли, окно видно, устройство открывается.
    fn new() -> Self {
        Self::with(Some(token()), true, [])
    }

    fn with(
        token: Option<SavedToken>,
        visible: bool,
        opens: impl IntoIterator<Item = bool>,
    ) -> Self {
        let deck = Rc::new(Deck::default());
        deck.opens.borrow_mut().extend(opens);
        let d = deck.clone();
        let open = move |_lost: Lost| {
            d.opened.set(d.opened.get() + 1);
            if d.opens.borrow_mut().pop_front().unwrap_or(true) {
                Ok(Fake {
                    deck: d.clone(),
                    ring: SampleRing::default(),
                })
            } else {
                Err(Error::audio("нет устройства"))
            }
        };
        let signals = Arc::new(Mutex::new(Vec::new()));
        let s = signals.clone();
        let saved = Rc::new(RefCell::new(Saved::default()));
        let c = Controller::new(
            Boot {
                token,
                volume: 0.8,
                shuffle: false,
                visible,
                seed: 7,
                now: NOW,
            },
            Box::new(MemStore(saved.clone())),
            open,
            Arc::new(move |sig| s.lock().unwrap().push(sig)),
        );
        let mut rig = Self {
            c,
            fx: Effects::default(),
            deck,
            saved,
            signals,
        };
        rig.flush();
        rig
    }

    fn flush(&mut self) {
        self.c.flush(&mut self.fx);
    }

    fn cmd(&mut self, c: Command) {
        self.c.apply(Input::Cmd(c));
        self.flush();
    }

    fn done(&mut self, d: Done<String>) {
        self.c.apply(Input::Done(d));
        self.flush();
    }

    fn fire(&mut self, t: Timer) {
        self.c.apply(Input::Timer(t));
        self.flush();
    }

    fn signal(&mut self, s: Signal) {
        self.c.apply(Input::Signal(s));
        self.flush();
    }

    /// Работа из последней выдачи, на которую указывает `f`.
    fn job<R>(&self, f: impl Fn(&Job) -> Option<R>) -> R {
        self.fx
            .jobs
            .iter()
            .find_map(f)
            .unwrap_or_else(|| panic!("нужной работы нет: {:?}", self.fx.jobs))
    }

    fn has_job(&self, f: impl Fn(&Job) -> bool) -> bool {
        self.fx.jobs.iter().any(f)
    }

    fn has_timer(&self, t: Timer) -> Option<Duration> {
        self.fx
            .timers
            .iter()
            .find(|(_, x)| *x == t)
            .map(|(d, _)| *d)
    }

    fn changed(&self, c: Changes) -> bool {
        self.fx.changed.contains(c)
    }

    /// Звуковые вызовы с прошлого раза.
    fn calls(&self) -> Vec<Call> {
        self.deck.calls.take()
    }

    /// Загрузку трека из последней выдачи довести до игры.
    fn load(&mut self) -> String {
        let (ticket, id) = self.job(|j| match j {
            Job::Load {
                ticket, track_id, ..
            } => Some((*ticket, track_id.clone())),
            _ => None,
        });
        self.done(Done::Loaded(ticket, Ok(id.clone())));
        id
    }

    fn ticket(&self) -> Ticket {
        self.c.ticket
    }

    /// Запустить волну с этими треками и сыграть первый.
    fn wave(&mut self, ids: &[&str]) {
        self.cmd(Command::StartWave);
        let seq = self.job(|j| match j {
            Job::WaveStart { seq, .. } => Some(*seq),
            _ => None,
        });
        self.done(Done::WaveStarted(seq, Ok(batch("s1", ids))));
        self.load();
    }

    /// Найти треки и получить ответ.
    fn find(&mut self, query: &str, ids: &[&str]) {
        self.cmd(Command::SetQuery(query.into()));
        self.cmd(Command::SearchNow);
        let seq = self.job(|j| match j {
            Job::Search { seq, .. } => Some(*seq),
            _ => None,
        });
        self.done(Done::Searched(seq, Ok(tracks(ids))));
    }

    fn playing(&self) -> Option<String> {
        self.c.current().map(|t| t.id.clone())
    }

    /// Ответить на запрос аккаунта: теперь известен uid.
    fn account(&mut self) {
        let seq = self.job(|j| match j {
            Job::Account { seq, .. } => Some(*seq),
            _ => None,
        });
        self.done(Done::Account(seq, Ok(me())));
    }

    /// Вошли, аккаунт пришёл, лайки и дизлайки — эти.
    fn signed(liked: &[&str], disliked: &[&str]) -> Self {
        let mut rig = Self::new();
        rig.account();
        let seq = rig.job(|j| match j {
            Job::Ratings { seq, .. } => Some(*seq),
            _ => None,
        });
        let full = |ids: &[&str]| ids.iter().map(|id| format!("{id}:a{id}")).collect();
        rig.done(Done::Ratings(seq, Ok((full(liked), full(disliked)))));
        rig
    }

    /// Отзывы волне из последней выдачи: (пакет, событие).
    fn feedback(&self) -> Vec<(String, WaveEvent)> {
        self.fx
            .jobs
            .iter()
            .filter_map(|j| match j {
                Job::WaveFeedback { batch, event, .. } => Some((batch.clone(), event.clone())),
                _ => None,
            })
            .collect()
    }

    fn rate_job(&self) -> (u64, u64, Rating, Rating) {
        self.job(|j| match j {
            Job::Rate {
                seq,
                rate,
                from,
                to,
                ..
            } => Some((*seq, *rate, *from, *to)),
            _ => None,
        })
    }

    fn order(&self) -> Vec<String> {
        self.c.queue().in_order().map(|t| t.id.clone()).collect()
    }

    fn collection_seq(&self) -> u64 {
        self.job(|j| match j {
            Job::Liked { seq, .. } | Job::Playlist { seq, .. } => Some(*seq),
            _ => None,
        })
    }
}

fn me() -> Account {
    Account {
        uid: "u1".into(),
        login: "me".into(),
        name: "Я".into(),
        has_plus: true,
    }
}

fn playlist(kind: u64, title: &str) -> Playlist {
    Playlist {
        kind,
        title: title.into(),
        track_count: 3,
        cover_uri: None,
    }
}

// ——— Вход ———

#[test]
fn boot_with_a_token_fetches_the_account_and_opens_the_device() {
    let rig = Rig::new();
    assert!(rig.c.signed_in());
    assert!(rig.has_job(|j| matches!(j, Job::Account { .. })));
    assert_eq!(rig.deck.opened.get(), 1);
    assert_eq!(rig.calls(), [Call::Volume(0.8), Call::Analysis(true)]);
    assert!(rig.changed(Changes::ALL), "первый раз рисуется всё");
}

#[test]
fn boot_without_a_token_requests_a_code() {
    let rig = Rig::with(None, true, []);
    assert!(!rig.c.signed_in());
    assert!(rig.has_job(|j| matches!(j, Job::RequestCode { .. })));
}

#[test]
fn a_code_schedules_polling_and_expiry() {
    let mut rig = Rig::with(None, true, []);
    rig.done(Done::Code(1, Ok(code())));
    assert_eq!(rig.has_timer(Timer::Poll(1)), Some(secs(5)));
    assert_eq!(rig.has_timer(Timer::CodeExpired(1)), Some(secs(300)));
    assert!(
        rig.changed(Changes::CODE_ISSUED),
        "видно — можно в буфер обмена"
    );
    rig.fire(Timer::Poll(1));
    assert!(rig.has_job(|j| matches!(j, Job::Poll { seq: 1, .. })));
    rig.done(Done::Polled(1, Poll::Pending));
    assert_eq!(rig.has_timer(Timer::Poll(1)), Some(secs(5)));
    rig.done(Done::Polled(1, Poll::SlowDown));
    assert_eq!(
        rig.has_timer(Timer::Poll(1)),
        Some(secs(10)),
        "сервер просит реже"
    );
}

#[test]
fn an_expired_code_is_replaced_and_old_answers_are_dropped() {
    let mut rig = Rig::with(None, true, []);
    rig.done(Done::Code(1, Ok(code())));
    rig.fire(Timer::CodeExpired(1));
    assert!(rig.has_job(|j| matches!(j, Job::RequestCode { seq: 2 })));
    rig.done(Done::Code(1, Ok(code())));
    assert!(rig.fx.timers.is_empty(), "ответ на старый запрос не нужен");
    rig.done(Done::Polled(1, Poll::Done(token())));
    assert!(!rig.c.signed_in());
}

#[test]
fn a_hidden_window_stops_polling_and_asks_for_a_code_when_shown() {
    let mut rig = Rig::with(None, true, []);
    rig.done(Done::Code(1, Ok(code())));
    rig.cmd(Command::SetVisible(false));
    rig.fire(Timer::Poll(1));
    assert!(rig.fx.jobs.is_empty(), "скрытое окно сервер не спрашивает");
    assert!(rig.c.login().code.is_none());
    rig.cmd(Command::SetVisible(true));
    assert!(rig.has_job(|j| matches!(j, Job::RequestCode { seq: 2 })));
    rig.done(Done::Code(2, Ok(code())));
    rig.cmd(Command::SetVisible(false));
    rig.done(Done::Code(2, Ok(code())));
    assert!(
        !rig.changed(Changes::CODE_ISSUED),
        "скрытое окно не трогает буфер обмена"
    );
}

#[test]
fn entering_the_code_saves_the_token_and_fetches_the_account() {
    let mut rig = Rig::with(None, true, []);
    rig.done(Done::Code(1, Ok(code())));
    rig.done(Done::Polled(1, Poll::Done(token())));
    assert!(rig.c.signed_in());
    assert_eq!(rig.saved.borrow().token.as_deref(), Some("токен"));
    let seq = rig.job(|j| match j {
        Job::Account { seq, .. } => Some(*seq),
        _ => None,
    });
    rig.done(Done::Account(
        seq,
        Ok(Account {
            uid: "1".into(),
            login: "me".into(),
            name: "Я".into(),
            has_plus: true,
        }),
    ));
    assert_eq!(rig.c.account().unwrap().name, "Я");
}

#[test]
fn an_expired_login_logs_out_and_asks_for_a_new_code() {
    let mut rig = Rig::new();
    let seq = rig.job(|j| match j {
        Job::Account { seq, .. } => Some(*seq),
        _ => None,
    });
    rig.wave(&["1", "2"]);
    rig.done(Done::Account(seq, Err(Error::auth("401"))));
    assert!(!rig.c.signed_in());
    assert!(rig.c.login().expired);
    assert_eq!(rig.saved.borrow().cleared, 1);
    assert_eq!(rig.c.playback(), Playback::Idle);
    assert!(rig.c.current().is_none());
    assert!(rig.c.media().is_none(), "медиапанель очищается");
    assert!(rig.changed(Changes::MEDIA_TRACK));
    assert!(rig.has_job(|j| matches!(j, Job::RequestCode { .. })));
}

fn account_seq(rig: &Rig) -> u64 {
    rig.job(|j| match j {
        Job::Account { seq, .. } => Some(*seq),
        _ => None,
    })
}

fn renew_job(rig: &Rig) -> (u64, String) {
    rig.job(|j| match j {
        Job::Renew { seq, refresh } => Some((*seq, refresh.0.clone())),
        _ => None,
    })
}

fn has_renew(rig: &Rig) -> bool {
    rig.has_job(|j| matches!(j, Job::Renew { .. }))
}

#[test]
fn a_rejected_token_is_renewed_instead_of_logging_out() {
    let mut rig = Rig::with(Some(renewable(None)), true, []);
    assert!(
        !has_renew(&rig),
        "срок неизвестен — при запуске не продлеваем"
    );
    let seq = account_seq(&rig);
    rig.wave(&["1", "2"]);
    rig.done(Done::Account(seq, Err(Error::auth("401"))));
    assert!(rig.c.signed_in());
    assert_eq!(rig.saved.borrow().cleared, 0);
    assert!(rig.c.current().is_some(), "музыка играет дальше");
    let (renew, refresh) = renew_job(&rig);
    assert_eq!(refresh, "продлить");

    // Ещё отказ, пока продлеваем: второй запрос не нужен.
    rig.done(Done::Account(seq, Err(Error::auth("401"))));
    assert!(!has_renew(&rig));

    // Сервер не прислал новый refresh-токен: остаётся старый.
    rig.done(Done::Renewed(
        renew,
        Ok(SavedToken {
            access: "новый".into(),
            refresh: None,
            expires_at: Some(NOW + 365 * DAY),
        }),
    ));
    assert!(rig.c.signed_in());
    assert_eq!(rig.saved.borrow().token.as_deref(), Some("новый"));
    assert_eq!(
        account_seq(&rig),
        seq,
        "аккаунт не дошёл — спрашиваем снова"
    );

    rig.done(Done::Account(seq, Err(Error::auth("401"))));
    assert_eq!(renew_job(&rig).1, "продлить");
}

#[test]
fn a_refused_renewal_logs_out() {
    let mut rig = Rig::with(Some(renewable(None)), true, []);
    rig.done(Done::Account(account_seq(&rig), Err(Error::auth("401"))));
    let (renew, _) = renew_job(&rig);
    rig.done(Done::Renewed(renew, Err(Error::auth("invalid_grant"))));
    assert!(!rig.c.signed_in());
    assert!(rig.c.login().expired);
    assert_eq!(rig.saved.borrow().cleared, 1);
    assert!(rig.has_job(|j| matches!(j, Job::RequestCode { .. })));
}

#[test]
fn a_renewal_without_network_keeps_the_login_and_tries_again_later() {
    let mut rig = Rig::with(Some(renewable(None)), true, []);
    let seq = account_seq(&rig);
    rig.done(Done::Account(seq, Err(Error::auth("401"))));
    let (renew, _) = renew_job(&rig);
    rig.done(Done::Renewed(renew, Err(Error::server("503"))));
    assert!(rig.c.signed_in());
    assert_eq!(rig.c.notice(), Some(Notice::Failed(ErrorKind::Server)));
    rig.done(Done::Account(seq, Err(Error::auth("401"))));
    assert!(has_renew(&rig));
}

#[test]
fn a_login_near_its_end_is_renewed_at_start() {
    let rig = Rig::with(Some(renewable(Some(NOW + DAY))), true, []);
    assert!(has_renew(&rig));
    assert!(rig.c.signed_in(), "старый токен пока работает");
    let rig = Rig::with(Some(renewable(Some(NOW - DAY))), true, []);
    assert!(has_renew(&rig), "кончился — тоже продлеваем");
    let rig = Rig::with(Some(renewable(Some(NOW + 300 * DAY))), true, []);
    assert!(!has_renew(&rig), "до конца далеко");
}

#[test]
fn a_renewal_after_logout_is_dropped() {
    let mut rig = Rig::with(Some(renewable(Some(NOW))), true, []);
    let (renew, _) = renew_job(&rig);
    rig.cmd(Command::Logout);
    rig.done(Done::Renewed(renew, Ok(renewable(Some(NOW + 365 * DAY)))));
    assert!(!rig.c.signed_in());
    assert_eq!(rig.saved.borrow().token, None);
}

#[test]
fn logout_keeps_volume_and_shuffle_and_a_hidden_window_asks_for_nothing() {
    let mut rig = Rig::new();
    rig.cmd(Command::SetVolume(0.3));
    rig.cmd(Command::ToggleShuffle);
    rig.cmd(Command::SetVisible(false));
    rig.cmd(Command::Logout);
    assert!(!rig.c.login().expired, "вышел сам");
    assert!(rig.fx.jobs.is_empty(), "скрытое окно код не просит");
    assert_eq!(rig.c.volume(), 0.3);
    assert!(rig.c.shuffle());
}

// ——— Воспроизведение ———

#[test]
fn the_wave_starts_and_plays_its_first_track() {
    let mut rig = Rig::new();
    rig.calls();
    rig.cmd(Command::StartWave);
    assert!(rig.c.wave_starting());
    let seq = rig.job(|j| match j {
        Job::WaveStart { seq, .. } => Some(*seq),
        _ => None,
    });
    rig.done(Done::WaveStarted(seq, Ok(batch("s1", &["1", "2", "3"]))));
    assert_eq!(rig.c.playback(), Playback::Loading);
    assert!(
        rig.changed(Changes::MEDIA_TRACK),
        "медиапанель видит трек сразу"
    );
    assert!(rig.has_job(|j| matches!(j, Job::Cover { .. })));
    rig.load();
    assert_eq!(rig.c.playback(), Playback::Playing);
    assert!(rig.changed(Changes::MEDIA_PLAYBACK));
    assert_eq!(
        rig.calls(),
        [Call::Stop, Call::Play("1".into(), secs(0), false)]
    );
    let media = rig.c.media().unwrap();
    assert_eq!(media.track.id, "1");
    assert!(media.playing);
}

#[test]
fn a_load_that_was_overtaken_never_plays() {
    // В app.rs «вперёд» во время загрузки последнего трека уходил в тишину,
    // а пришедшая загрузка всё равно запускала трек.
    let mut rig = Rig::new();
    rig.find("x", &["1", "2"]);
    rig.cmd(Command::PlayResult(1));
    let ticket = rig.ticket();
    rig.cmd(Command::Next);
    assert_eq!(rig.c.playback(), Playback::Idle);
    rig.calls();
    rig.done(Done::Loaded(ticket, Ok("2".into())));
    assert_eq!(rig.c.playback(), Playback::Idle);
    assert!(rig.calls().is_empty(), "ничего не заиграло");
}

#[test]
fn toggle_pauses_and_resumes() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2"]);
    rig.calls();
    rig.cmd(Command::Toggle);
    assert_eq!(rig.c.playback(), Playback::Paused);
    rig.cmd(Command::Toggle);
    assert_eq!(rig.c.playback(), Playback::Playing);
    assert_eq!(rig.calls(), [Call::Paused(true), Call::Paused(false)]);
    assert!(rig.changed(Changes::MEDIA_PLAYBACK));
}

#[test]
fn toggle_from_silence_replays_the_track_or_starts_the_wave_once() {
    let mut rig = Rig::new();
    rig.cmd(Command::Toggle);
    assert!(rig.has_job(|j| matches!(j, Job::WaveStart { .. })));
    rig.cmd(Command::Toggle);
    assert!(
        rig.fx.jobs.is_empty(),
        "волна уже запускается: второй запрос не нужен"
    );

    let mut rig = Rig::new();
    rig.find("x", &["1"]);
    rig.cmd(Command::PlayResult(0));
    rig.load();
    rig.signal(Signal::Ended(rig.ticket()));
    assert_eq!(rig.c.playback(), Playback::Idle);
    rig.cmd(Command::Toggle);
    assert_eq!(rig.c.playback(), Playback::Loading);
    assert_eq!(rig.load(), "1", "кончилась очередь — тот же трек снова");
}

#[test]
fn media_play_and_pause_follow_the_state() {
    let mut rig = Rig::new();
    rig.wave(&["1"]);
    rig.cmd(Command::Play);
    assert_eq!(rig.c.playback(), Playback::Playing, "уже играет");
    rig.cmd(MediaEvent::Pause.into());
    assert_eq!(rig.c.playback(), Playback::Paused);
    rig.cmd(Command::Pause);
    assert_eq!(rig.c.playback(), Playback::Paused);
    rig.cmd(MediaEvent::Play.into());
    assert_eq!(rig.c.playback(), Playback::Playing);
}

#[test]
fn the_end_of_a_track_plays_the_next_and_old_ends_change_nothing() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2", "3", "4"]);
    let old = rig.ticket();
    rig.signal(Signal::Ended(old));
    assert_eq!(rig.load(), "2");
    rig.signal(Signal::Ended(old));
    assert_eq!(rig.playing().as_deref(), Some("2"));
    assert_eq!(rig.c.playback(), Playback::Playing);
}

#[test]
fn the_end_of_the_queue_keeps_the_track_in_the_media_panel_on_pause() {
    let mut rig = Rig::new();
    rig.find("x", &["1"]);
    rig.cmd(Command::PlayResult(0));
    rig.load();
    rig.deck.position.set(secs(200));
    rig.signal(Signal::Ended(rig.ticket()));
    assert_eq!(rig.c.playback(), Playback::Idle);
    let media = rig.c.media().unwrap();
    assert_eq!(media.track.id, "1");
    assert!(!media.playing);
    assert_eq!(
        rig.c.position(),
        secs(200),
        "место остаётся, хотя плеер остановлен"
    );
}

#[test]
fn a_track_that_failed_to_load_says_so_and_the_next_plays() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2", "3", "4"]);
    rig.signal(Signal::Ended(rig.ticket()));
    let ticket = rig.ticket();
    rig.done(Done::Loaded(ticket, Err(Error::server("нет файла"))));
    assert_eq!(rig.c.notice(), Some(Notice::TrackFailed));
    assert_eq!(rig.fx.log.len(), 1);
    assert_eq!(rig.playing().as_deref(), Some("3"));
    rig.load();
    assert_eq!(rig.c.notice(), None, "заиграл — сообщение снято");
}

#[test]
fn prev_restarts_after_three_seconds_and_reads_the_live_position() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2", "3", "4"]);
    rig.signal(Signal::Ended(rig.ticket()));
    rig.load();
    // Окно скрыто: свою позицию интерфейс не обновляет, решает живая у плеера.
    rig.cmd(Command::SetVisible(false));
    rig.deck.position.set(secs(120));
    rig.calls();
    rig.cmd(Command::Prev);
    assert_eq!(
        rig.calls(),
        [Call::Seek(secs(0))],
        "дальше 3 с — в начало трека"
    );
    rig.deck.position.set(secs(1));
    rig.cmd(Command::Prev);
    assert_eq!(
        rig.playing().as_deref(),
        Some("1"),
        "в первые секунды — прошлый трек"
    );
    rig.load();
    rig.calls();
    rig.cmd(Command::Prev);
    assert_eq!(
        rig.calls(),
        [Call::Seek(secs(0))],
        "у первого трека — он же сначала"
    );
    assert_eq!(rig.playing().as_deref(), Some("1"));
}

#[test]
fn seeking_works_only_with_sound_and_is_reported() {
    let mut rig = Rig::new();
    rig.cmd(Command::SeekTo(secs(10)));
    assert!(rig.calls().iter().all(|c| !matches!(c, Call::Seek(_))));
    rig.wave(&["1"]);
    rig.cmd(Command::Toggle);
    rig.calls();
    rig.cmd(Command::SeekBy(30));
    assert_eq!(rig.calls(), [Call::Seek(secs(30))]);
    assert!(
        rig.changed(Changes::PLAYBACK),
        "на паузе часы не тикают — им надо сказать"
    );
    rig.cmd(Command::SeekBy(-60));
    assert_eq!(rig.calls(), [Call::Seek(secs(0))]);
    rig.cmd(Command::SeekTo(secs(999)));
    assert_eq!(
        rig.calls(),
        [Call::Seek(secs(200))],
        "не дальше конца трека"
    );
}

#[test]
fn only_the_current_track_gets_its_cover() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2", "3", "4"]);
    let old = rig.ticket();
    rig.signal(Signal::Ended(old));
    let cover = Arc::new(Cover {
        width: 1,
        height: 1,
        rgba: vec![0; 4],
        palette: crate::cover::Palette {
            accents: vec![[1, 2, 3]],
            background: [0, 0, 0],
        },
    });
    rig.done(Done::Cover(old, Ok(cover.clone())));
    assert!(rig.c.cover().is_none());
    rig.done(Done::Cover(rig.ticket(), Ok(cover)));
    assert!(rig.c.cover().is_some());
    assert!(rig.changed(Changes::COVER));
}

// ——— Волна и поиск ———

#[test]
fn the_wave_asks_for_more_two_tracks_before_the_end_once() {
    let mut rig = Rig::new();
    rig.cmd(Command::StartWave);
    let seq = rig.c.wave_seq;
    rig.done(Done::WaveStarted(
        seq,
        Ok(batch("s1", &["1", "2", "3", "4", "5", "6"])),
    ));
    assert!(!rig.has_job(|j| matches!(j, Job::WaveMore { .. })));
    rig.load();
    for _ in 0..3 {
        rig.signal(Signal::Ended(rig.ticket()));
        assert!(
            !rig.has_job(|j| matches!(j, Job::WaveMore { .. })),
            "ещё рано"
        );
        rig.load();
    }
    // Заиграл пятый из шести: пора.
    rig.signal(Signal::Ended(rig.ticket()));
    let recent = rig.job(|j| match j {
        Job::WaveMore {
            session, recent, ..
        } if session == "s1" => Some(recent.clone()),
        _ => None,
    });
    assert_eq!(recent, ["2:a2", "3:a3", "4:a4", "5:a5", "6:a6"]);
    rig.load();
    rig.signal(Signal::Ended(rig.ticket()));
    assert!(
        !rig.has_job(|j| matches!(j, Job::WaveMore { .. })),
        "пакет уже запрошен"
    );
    assert!(rig.c.has_next());
}

#[test]
fn a_waiting_wave_continues_when_the_next_batch_arrives() {
    let mut rig = Rig::new();
    rig.wave(&["1"]);
    let seq = rig.c.wave_seq;
    rig.signal(Signal::Ended(rig.ticket()));
    assert_eq!(rig.c.playback(), Playback::Idle);
    rig.done(Done::WaveMore(seq, Ok(batch("s1", &["2", "3"]))));
    assert_eq!(rig.playing().as_deref(), Some("2"));
    assert_eq!(rig.load(), "2");
}

#[test]
fn an_answer_for_an_old_wave_does_not_touch_the_new_one() {
    let mut rig = Rig::new();
    rig.wave(&["1"]);
    let old = rig.c.wave_seq;
    rig.wave(&["7", "8"]);
    rig.done(Done::WaveMore(old, Err(Error::server("старая"))));
    assert!(rig.fx.log.is_empty(), "ответ старой волны отброшен целиком");
    rig.done(Done::WaveMore(old, Ok(batch("s1", &["2"]))));
    assert_eq!(rig.c.queue().len(), 2);
}

#[test]
fn search_waits_for_a_pause_in_typing() {
    let mut rig = Rig::new();
    rig.cmd(Command::SetQuery("ки".into()));
    let first = rig.c.search_seq;
    assert_eq!(
        rig.has_timer(Timer::Debounce(first)),
        Some(Duration::from_millis(300))
    );
    rig.cmd(Command::SetQuery("кино".into()));
    rig.fire(Timer::Debounce(first));
    assert!(rig.fx.jobs.is_empty(), "печатают дальше — не ищем");
    rig.fire(Timer::Debounce(rig.c.search_seq));
    let query = rig.job(|j| match j {
        Job::Search { query, .. } => Some(query.clone()),
        _ => None,
    });
    assert_eq!(query, "кино");
    assert!(rig.c.search().searching);
}

#[test]
fn search_results_drop_unavailable_tracks_and_stale_answers() {
    let mut rig = Rig::new();
    rig.cmd(Command::SetQuery("x".into()));
    rig.cmd(Command::SearchNow);
    let old = rig.c.search_seq;
    rig.cmd(Command::SearchNow);
    rig.done(Done::Searched(old, Ok(tracks(&["9"]))));
    assert!(rig.c.search().results.is_empty(), "ответ на прошлый поиск");
    let mut found = tracks(&["1", "2", "3"]);
    found[1].available = false;
    rig.done(Done::Searched(rig.c.search_seq, Ok(found)));
    let ids: Vec<_> = rig
        .c
        .search()
        .results
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ids, ["1", "3"]);
    rig.cmd(Command::SetQuery("  ".into()));
    rig.fire(Timer::Debounce(rig.c.search_seq));
    assert!(rig.c.search().results.is_empty(), "пустой запрос очищает");
    assert!(rig.fx.jobs.is_empty());
}

#[test]
fn playing_a_result_replaces_the_queue_and_cancels_a_starting_wave() {
    let mut rig = Rig::new();
    rig.find("x", &["1", "2", "3"]);
    rig.cmd(Command::StartWave);
    let wave = rig.c.wave_seq;
    rig.cmd(Command::PlayResult(1));
    assert!(!rig.c.wave_starting());
    assert_eq!(rig.load(), "2");
    rig.done(Done::WaveStarted(wave, Ok(batch("s1", &["7"]))));
    assert_eq!(
        rig.playing().as_deref(),
        Some("2"),
        "волна опоздала и не нужна"
    );
    assert_eq!(rig.c.playback(), Playback::Playing);
    assert_eq!(
        rig.c.queue().source(),
        Some(&Source::Search { query: "x".into() })
    );
}

// ——— Устройство, громкость, перемешивание ———

#[test]
fn a_lost_device_resumes_the_track_at_the_same_place_and_state() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2"]);
    rig.cmd(Command::Toggle);
    rig.deck.position.set(secs(42));
    let device = rig.c.device_seq;
    rig.calls();
    rig.signal(Signal::DeviceLost(device));
    assert_eq!(rig.deck.opened.get(), 2);
    assert!(
        rig.changed(Changes::DEVICE),
        "визуализатору — новое кольцо семплов"
    );
    assert_eq!(rig.c.playback(), Playback::Loading);
    assert_eq!(rig.c.position(), secs(42));
    rig.load();
    assert_eq!(rig.c.playback(), Playback::Paused);
    assert!(
        rig.calls()
            .contains(&Call::Play("1".into(), secs(42), true))
    );
}

#[test]
fn a_reopened_device_gets_the_volume_and_the_analysis_back() {
    let mut rig = Rig::new();
    rig.cmd(Command::SetVolume(0.4));
    rig.cmd(Command::SetVisible(false));
    rig.calls();
    rig.signal(Signal::DeviceLost(rig.c.device_seq));
    assert_eq!(rig.calls(), [Call::Volume(0.4), Call::Analysis(false)]);
}

#[test]
fn a_device_that_will_not_open_is_retried_five_times_then_silence() {
    // Попытки есть и до первого трека: в app.rs их счётчик начинался с нуля.
    let mut rig = Rig::with(
        Some(token()),
        true,
        [true, false, false, false, false, false, false],
    );
    rig.wave(&["1"]);
    rig.deck.position.set(secs(10));
    rig.signal(Signal::DeviceLost(rig.c.device_seq));
    for _ in 0..5 {
        let seq = rig.c.device_seq;
        assert_eq!(rig.has_timer(Timer::DeviceRetry(seq)), Some(secs(2)));
        assert_eq!(rig.c.position(), secs(10), "место помним все попытки");
        rig.fire(Timer::DeviceRetry(seq));
    }
    assert!(rig.fx.timers.is_empty(), "попытки кончились");
    assert_eq!(rig.c.playback(), Playback::Idle);
    assert_eq!(rig.c.notice(), Some(Notice::Failed(ErrorKind::Audio)));
}

#[test]
fn an_old_device_loss_changes_nothing() {
    let mut rig = Rig::new();
    let old = rig.c.device_seq;
    rig.signal(Signal::DeviceLost(old));
    rig.signal(Signal::DeviceLost(old));
    assert_eq!(rig.deck.opened.get(), 2);
}

#[test]
fn volume_is_clamped_applied_and_saved_after_a_pause() {
    let mut rig = Rig::new();
    rig.calls();
    rig.cmd(Command::VolumeBy(0.5));
    assert_eq!(rig.c.volume(), 1.0);
    assert_eq!(rig.calls(), [Call::Volume(1.0)]);
    let first = rig.c.settings_seq;
    rig.cmd(Command::SetVolume(0.25));
    rig.fire(Timer::SaveSettings(first));
    assert!(
        rig.saved.borrow().playback.is_none(),
        "крутят дальше — не пишем"
    );
    rig.fire(Timer::SaveSettings(rig.c.settings_seq));
    assert_eq!(rig.saved.borrow().playback, Some((0.25, false)));
    rig.cmd(Command::SetVolume(f32::NAN));
    assert_eq!(rig.c.volume(), 0.25);
}

#[test]
fn shuffle_keeps_the_track_playing_and_off_restores_the_order() {
    let mut rig = Rig::new();
    rig.find("x", &["1", "2", "3", "4", "5", "6", "7", "8"]);
    rig.cmd(Command::PlayResult(2));
    rig.load();
    rig.calls();
    rig.cmd(Command::ToggleShuffle);
    assert!(rig.c.shuffle());
    assert_eq!(rig.playing().as_deref(), Some("3"));
    assert!(rig.calls().is_empty(), "трек не прерывается");
    let order: Vec<_> = rig.c.queue().in_order().map(|t| t.id.clone()).collect();
    assert_ne!(order, ["3", "1", "2", "4", "5", "6", "7", "8"]);
    rig.cmd(Command::ToggleShuffle);
    let order: Vec<_> = rig.c.queue().in_order().map(|t| t.id.clone()).collect();
    assert_eq!(order, ["1", "2", "3", "4", "5", "6", "7", "8"]);
    assert_eq!(rig.c.queue().pos(), Some(2));
}

#[test]
fn the_wave_is_not_shuffled() {
    let mut rig = Rig::new();
    assert!(
        rig.c.can_shuffle(),
        "пока ничего не играет, флаг можно поставить заранее"
    );
    rig.wave(&["1", "2", "3"]);
    assert!(
        !rig.c.can_shuffle(),
        "интерфейс должен знать заранее, чтобы объяснить"
    );
    rig.cmd(Command::ToggleShuffle);
    assert!(!rig.c.shuffle(), "волна подбирается сама");
    assert!(!rig.changed(Changes::SHUFFLE));
    rig.find("x", &["4", "5"]);
    rig.cmd(Command::PlayResult(0));
    assert!(rig.c.can_shuffle(), "после поиска — снова можно");
}

#[test]
fn a_hidden_window_turns_the_spectrum_off() {
    let mut rig = Rig::new();
    rig.calls();
    rig.cmd(Command::SetVisible(false));
    rig.cmd(Command::SetVisible(true));
    assert_eq!(rig.calls(), [Call::Analysis(false), Call::Analysis(true)]);
}

// ——— Коллекция ———

#[test]
fn the_account_brings_likes_and_an_old_login_does_not() {
    let rig = Rig::signed(&["1", "2"], &["3"]);
    assert!(rig.changed(Changes::LIKES));
    assert_eq!(rig.c.liked_count(), 2);
    assert!(rig.c.is_liked(&track("1")));
    assert!(!rig.c.is_liked(&track("3")));
    assert!(rig.c.is_disliked(&track("3")));

    // Ответ на запрос прошлого входа не трогает новый.
    let mut rig = Rig::new();
    rig.account();
    let old = rig.job(|j| match j {
        Job::Ratings { seq, uid, .. } if uid == "u1" => Some(*seq),
        _ => None,
    });
    rig.cmd(Command::Logout);
    rig.done(Done::Code(1, Ok(code())));
    rig.done(Done::Polled(1, Poll::Done(token())));
    assert!(rig.c.signed_in());
    rig.done(Done::Ratings(old, Ok((vec!["1:a1".into()], vec![]))));
    assert_eq!(rig.c.liked_count(), 0);
    assert!(!rig.changed(Changes::LIKES));
}

#[test]
fn a_like_shows_at_once_and_a_failure_rolls_it_back() {
    let mut rig = Rig::signed(&[], &[]);
    rig.find("x", &["1", "2"]);
    rig.cmd(Command::PlayResult(0));
    rig.load();
    rig.cmd(Command::ToggleLike);
    assert!(
        rig.c.is_liked(&track("1")),
        "сердце — сразу, не дожидаясь сервера"
    );
    assert!(rig.changed(Changes::LIKES));
    assert_eq!(rig.c.liked_count(), 1);
    assert!(rig.feedback().is_empty(), "не волна — отзывов нет");
    let (seq, rate, from, to) = rig.rate_job();
    assert_eq!((from, to), (Rating::None, Rating::Liked));
    rig.done(Done::Rated {
        seq,
        rate,
        track_id: "1".into(),
        from,
        result: Err(Error::server("нет")),
    });
    assert!(!rig.c.is_liked(&track("1")), "не вышло — как было");
    assert!(rig.changed(Changes::LIKES));
    assert_eq!(rig.c.notice(), Some(Notice::Failed(ErrorKind::Server)));

    rig.cmd(Command::ToggleLike);
    let (seq, rate, from, _) = rig.rate_job();
    rig.done(Done::Rated {
        seq,
        rate,
        track_id: "1".into(),
        from,
        result: Ok(()),
    });
    assert!(rig.c.is_liked(&track("1")));
    rig.cmd(Command::ToggleLike);
    assert_eq!(rig.rate_job().2, Rating::Liked, "повторно — снять лайк");
    assert!(!rig.c.is_liked(&track("1")));
}

#[test]
fn a_failed_old_like_does_not_undo_a_newer_one() {
    let mut rig = Rig::signed(&[], &[]);
    rig.find("x", &["1"]);
    rig.cmd(Command::PlayResult(0));
    rig.cmd(Command::ToggleLike);
    let (seq, first, from, _) = rig.rate_job();
    rig.cmd(Command::ToggleLike);
    rig.cmd(Command::ToggleLike);
    rig.done(Done::Rated {
        seq,
        rate: first,
        track_id: "1".into(),
        from,
        result: Err(Error::server("нет")),
    });
    assert!(rig.c.is_liked(&track("1")), "последнее желание — лайк");

    // После выхода ответы прежнего входа ничего не меняют.
    rig.cmd(Command::Logout);
    rig.done(Done::Rated {
        seq,
        rate: first,
        track_id: "1".into(),
        from,
        result: Err(Error::server("нет")),
    });
    assert_eq!(rig.c.notice(), None);
}

#[test]
fn a_like_in_the_wave_tells_the_wave() {
    let mut rig = Rig::signed(&[], &[]);
    rig.wave(&["1", "2"]);
    rig.cmd(Command::ToggleLike);
    assert_eq!(
        rig.feedback(),
        [(
            "b".to_string(),
            WaveEvent::Liked {
                track_id: "1:a1".into()
            }
        )]
    );
    rig.cmd(Command::ToggleLike);
    assert_eq!(
        rig.feedback(),
        [(
            "b".to_string(),
            WaveEvent::Unliked {
                track_id: "1:a1".into()
            }
        )]
    );
}

#[test]
fn a_dislike_in_the_wave_drops_the_like_tells_the_wave_and_plays_the_next() {
    let mut rig = Rig::signed(&["1"], &[]);
    rig.wave(&["1", "2", "3"]);
    rig.deck.position.set(secs(30));
    rig.cmd(Command::Dislike);
    let (_, _, from, to) = rig.rate_job();
    assert_eq!((from, to), (Rating::Liked, Rating::Disliked));
    assert!(!rig.c.is_liked(&track("1")));
    assert!(rig.c.is_disliked(&track("1")));
    assert!(rig.changed(Changes::LIKES));
    assert_eq!(
        rig.feedback(),
        [(
            "b".to_string(),
            WaveEvent::Disliked {
                track_id: "1:a1".into(),
                played: 30.0
            }
        )],
        "только дизлайк, без «пропущен»"
    );
    assert_eq!(rig.playing().as_deref(), Some("2"));
    assert_eq!(rig.c.playback(), Playback::Loading);
}

#[test]
fn the_wave_hears_started_finished_and_skipped_with_their_batch() {
    let mut rig = Rig::signed(&[], &[]);
    rig.wave(&["1", "2", "3"]);
    assert_eq!(
        rig.feedback(),
        [(
            "b".to_string(),
            WaveEvent::Started {
                track_id: "1:a1".into()
            }
        )]
    );
    rig.signal(Signal::Ended(rig.ticket()));
    assert_eq!(
        rig.feedback(),
        [(
            "b".to_string(),
            WaveEvent::Finished {
                track_id: "1:a1".into(),
                played: 200.0
            }
        )]
    );
    rig.load();
    rig.deck.position.set(Duration::from_millis(42_340));
    rig.cmd(Command::Next);
    assert_eq!(
        rig.feedback(),
        [(
            "b".to_string(),
            WaveEvent::Skipped {
                track_id: "2:a2".into(),
                played: 42.3
            }
        )]
    );
    // Третий ещё грузится: он не звучал, пропускать нечего.
    let more = rig.c.wave_seq;
    rig.cmd(Command::Next);
    assert!(rig.feedback().is_empty());
    rig.done(Done::WaveMore(
        more,
        Ok(WaveBatch {
            session_id: "s1".into(),
            batch_id: "b2".into(),
            tracks: tracks(&["4"]),
        }),
    ));
    assert_eq!(rig.load(), "4");
    assert_eq!(rig.feedback()[0].0, "b2", "трек второго пакета — с его id");

    // Переоткрытое устройство продолжает тот же трек — это не новый старт.
    rig.signal(Signal::DeviceLost(rig.c.device_seq));
    rig.load();
    assert!(rig.feedback().is_empty());
}

#[test]
fn a_failed_wave_feedback_is_only_logged() {
    let mut rig = Rig::signed(&[], &[]);
    rig.wave(&["1"]);
    rig.done(Done::WaveFeedback(Err(Error::server("нет"))));
    assert_eq!(rig.fx.log.len(), 1);
    assert_eq!(rig.c.notice(), None);
}

#[test]
fn own_playlists_load_once_and_wait_for_the_account() {
    let mut rig = Rig::new();
    let account = rig.job(|j| match j {
        Job::Account { seq, .. } => Some(*seq),
        _ => None,
    });
    rig.cmd(Command::LoadOwn);
    assert!(rig.c.own().loading);
    assert!(rig.changed(Changes::OWN));
    assert!(
        !rig.has_job(|j| matches!(j, Job::Playlists { .. })),
        "uid ещё не знаем"
    );
    rig.cmd(Command::LoadOwn);
    assert!(rig.fx.jobs.is_empty(), "уже грузится");
    // Пришёл аккаунт — запрос уходит.
    rig.done(Done::Account(account, Ok(me())));
    let seq = rig.job(|j| match j {
        Job::Playlists { seq, uid, .. } if uid == "u1" => Some(*seq),
        _ => None,
    });
    rig.cmd(Command::LoadOwn);
    assert!(rig.fx.jobs.is_empty(), "повторный вызов во время загрузки");
    rig.done(Done::Playlists(
        seq,
        Ok(vec![playlist(1001, "Вечер"), playlist(1002, "Утро")]),
    ));
    assert!(rig.changed(Changes::OWN));
    assert!(!rig.c.own().loading);
    assert_eq!(rig.c.own().playlists.len(), 2);

    rig.cmd(Command::LoadOwn);
    let seq = rig.job(|j| match j {
        Job::Playlists { seq, .. } => Some(*seq),
        _ => None,
    });
    rig.done(Done::Playlists(seq, Err(Error::server("нет"))));
    assert!(rig.c.own().failed);
    assert_eq!(rig.c.notice(), None, "неудачу показывает сам список");
}

#[test]
fn liked_tracks_replace_the_queue_without_unavailable_ones() {
    let mut rig = Rig::signed(&[], &[]);
    rig.wave(&["7", "8"]);
    rig.cmd(Command::PlayLiked);
    let seq = rig.collection_seq();
    let mut liked = tracks(&["1", "2", "3"]);
    liked[1].available = false;
    rig.done(Done::Collection(seq, Source::Liked, Ok(liked)));
    assert_eq!(rig.order(), ["1", "3"]);
    assert_eq!(rig.c.queue().source(), Some(&Source::Liked));
    assert!(!rig.c.in_wave(), "волна отменяется");
    assert!(rig.changed(Changes::QUEUE | Changes::WAVE));
    assert_eq!(rig.load(), "1");
    assert!(rig.feedback().is_empty(), "не волна — отзывов нет");
}

#[test]
fn liked_with_shuffle_plays_shuffled_and_toggle_restores_the_order() {
    let mut rig = Rig::signed(&[], &[]);
    rig.cmd(Command::ToggleShuffle);
    rig.cmd(Command::PlayLiked);
    let seq = rig.collection_seq();
    let ids = ["1", "2", "3", "4", "5", "6", "7", "8"];
    rig.done(Done::Collection(seq, Source::Liked, Ok(tracks(&ids))));
    let shuffled = rig.order();
    assert_ne!(shuffled, ids);
    let mut sorted = shuffled.clone();
    sorted.sort();
    assert_eq!(sorted, ids);
    let playing = rig.load();
    rig.cmd(Command::ToggleShuffle);
    assert_eq!(rig.order(), ids);
    assert_eq!(rig.playing(), Some(playing), "трек не прерывается");
}

#[test]
fn an_empty_collection_says_so_and_keeps_the_queue() {
    let mut rig = Rig::signed(&[], &[]);
    rig.find("x", &["1"]);
    rig.cmd(Command::PlayResult(0));
    rig.load();
    rig.cmd(Command::PlayLiked);
    let seq = rig.collection_seq();
    let mut gone = tracks(&["5"]);
    gone[0].available = false;
    rig.done(Done::Collection(seq, Source::Liked, Ok(gone)));
    assert_eq!(rig.c.notice(), Some(Notice::Empty));
    assert_eq!(
        rig.c.queue().source(),
        Some(&Source::Search { query: "x".into() })
    );
    assert_eq!(rig.playing().as_deref(), Some("1"));
    assert_eq!(rig.c.playback(), Playback::Playing);
}

#[test]
fn a_late_collection_does_not_override_what_was_started_after() {
    let mut rig = Rig::signed(&[], &[]);
    rig.cmd(Command::PlayLiked);
    let old = rig.collection_seq();
    rig.cmd(Command::StartWave);
    rig.done(Done::Collection(old, Source::Liked, Ok(tracks(&["1"]))));
    assert!(rig.c.queue().is_empty(), "волну запустили позже");
    assert!(rig.c.wave_starting());

    rig.find("x", &["5"]);
    rig.cmd(Command::PlayLiked);
    let old = rig.collection_seq();
    rig.cmd(Command::PlayResult(0));
    rig.done(Done::Collection(old, Source::Liked, Ok(tracks(&["1"]))));
    assert_eq!(rig.playing().as_deref(), Some("5"));

    // Сменили вход — ответ прежнего не играет.
    rig.cmd(Command::PlayLiked);
    let old = rig.collection_seq();
    rig.cmd(Command::Logout);
    rig.done(Done::Code(1, Ok(code())));
    rig.done(Done::Polled(1, Poll::Done(token())));
    rig.done(Done::Collection(old, Source::Liked, Ok(tracks(&["1"]))));
    assert!(rig.c.queue().is_empty());
}

#[test]
fn a_playlist_plays_and_cancels_a_starting_wave() {
    let mut rig = Rig::signed(&[], &[]);
    rig.cmd(Command::LoadOwn);
    let seq = rig.job(|j| match j {
        Job::Playlists { seq, .. } => Some(*seq),
        _ => None,
    });
    rig.done(Done::Playlists(
        seq,
        Ok(vec![playlist(1001, "Вечер"), playlist(1002, "Утро")]),
    ));
    rig.cmd(Command::PlayPlaylist(5));
    assert!(rig.fx.jobs.is_empty(), "такого плейлиста нет");
    rig.cmd(Command::StartWave);
    let wave = rig.c.wave_seq;
    rig.cmd(Command::PlayPlaylist(1));
    assert!(!rig.c.wave_starting());
    assert!(rig.changed(Changes::WAVE));
    let (seq, kind) = rig.job(|j| match j {
        Job::Playlist {
            seq, kind, title, ..
        } if title == "Утро" => Some((*seq, *kind)),
        _ => None,
    });
    assert_eq!(kind, 1002);
    rig.done(Done::WaveStarted(wave, Ok(batch("s1", &["9"]))));
    assert!(rig.c.queue().is_empty(), "волна опоздала");
    let source = Source::Playlist {
        kind: 1002,
        title: "Утро".into(),
    };
    rig.done(Done::Collection(
        seq,
        source.clone(),
        Ok(tracks(&["1", "2"])),
    ));
    assert_eq!(rig.c.queue().source(), Some(&source));
    assert_eq!(rig.load(), "1");
}

#[test]
fn logout_forgets_the_collection() {
    let mut rig = Rig::signed(&["1", "2"], &["3"]);
    rig.cmd(Command::LoadOwn);
    let seq = rig.job(|j| match j {
        Job::Playlists { seq, .. } => Some(*seq),
        _ => None,
    });
    rig.done(Done::Playlists(seq, Ok(vec![playlist(1001, "Вечер")])));
    rig.cmd(Command::Logout);
    assert!(rig.changed(Changes::LIKES | Changes::OWN));
    assert_eq!(rig.c.liked_count(), 0);
    assert!(!rig.c.is_disliked(&track("3")));
    assert!(rig.c.own().playlists.is_empty());
    rig.done(Done::Playlists(seq, Ok(vec![playlist(1001, "Вечер")])));
    assert!(rig.c.own().playlists.is_empty(), "ответ прежнего входа");
}

#[test]
fn the_end_signal_reaches_the_sink() {
    // Настоящий плеер зовёт on_end из потока звука: контроллер отдаёт его приёмнику.
    let rig = Rig::new();
    (rig.c.sink)(Signal::Ended(Ticket(9)));
    assert_eq!(*rig.signals.lock().unwrap(), [Signal::Ended(Ticket(9))]);
}

/// Запрос текста в последней выдаче: номер и трек.
fn lyrics_job(rig: &Rig) -> Option<(u64, String)> {
    rig.fx.jobs.iter().find_map(|j| match j {
        Job::Lyrics { seq, track_id, .. } => Some((*seq, track_id.clone())),
        _ => None,
    })
}

fn words(text: &str) -> Lyrics {
    Lyrics::from_text(text).unwrap()
}

#[test]
fn lyrics_load_only_while_shown_and_follow_the_track() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2", "3"]);
    assert!(
        lyrics_job(&rig).is_none(),
        "текст не показывают — не грузим"
    );
    assert!(rig.c.lyrics().is_none());

    rig.cmd(Command::ShowLyrics(true));
    let (seq, id) = lyrics_job(&rig).unwrap();
    assert_eq!(id, "1");
    assert!(matches!(rig.c.lyrics(), Some(LyricsState::Loading)));
    assert!(rig.changed(Changes::LYRICS));
    rig.done(Done::Lyrics(seq, Ok(Some(words("раз\nдва")))));
    assert!(matches!(rig.c.lyrics(), Some(LyricsState::Ready(l)) if l.lines.len() == 2));

    // Следующий трек — его текст сразу.
    rig.cmd(Command::Next);
    assert_eq!(lyrics_job(&rig).unwrap().1, "2");

    // Спрятали текст: следующему треку он не нужен.
    rig.cmd(Command::ShowLyrics(false));
    rig.cmd(Command::Next);
    assert!(lyrics_job(&rig).is_none());
    assert!(rig.c.lyrics().is_none(), "это текст прошлого трека");
}

#[test]
fn lyrics_are_not_asked_twice_but_a_failure_is_retried() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2"]);
    rig.cmd(Command::ShowLyrics(true));
    let (seq, _) = lyrics_job(&rig).unwrap();
    rig.done(Done::Lyrics(seq, Ok(None)));
    assert!(matches!(rig.c.lyrics(), Some(LyricsState::Missing)));
    rig.cmd(Command::ShowLyrics(false));
    rig.cmd(Command::ShowLyrics(true));
    assert!(lyrics_job(&rig).is_none(), "что текста нет, уже знаем");

    rig.cmd(Command::Next);
    let (seq, _) = lyrics_job(&rig).unwrap();
    rig.done(Done::Lyrics(seq, Err(Error::server("503"))));
    assert!(matches!(rig.c.lyrics(), Some(LyricsState::Failed)));
    assert_eq!(rig.c.notice(), None, "текст не главное: без сообщения");
    rig.cmd(Command::ShowLyrics(true));
    assert_eq!(
        lyrics_job(&rig).unwrap().1,
        "2",
        "не загрузился — просим снова"
    );
}

#[test]
fn lyrics_of_a_track_already_gone_are_dropped() {
    let mut rig = Rig::new();
    rig.wave(&["1", "2"]);
    rig.cmd(Command::ShowLyrics(true));
    let (old, _) = lyrics_job(&rig).unwrap();
    rig.cmd(Command::Next);
    rig.done(Done::Lyrics(old, Ok(Some(words("чужой")))));
    assert!(matches!(rig.c.lyrics(), Some(LyricsState::Loading)));
}

#[test]
fn the_first_playlists_get_their_covers() {
    let mut rig = Rig::new();
    let account = account_seq(&rig);
    rig.done(Done::Account(account, Ok(me())));
    rig.cmd(Command::LoadOwn);
    let seq = rig.job(|j| match j {
        Job::Playlists { seq, .. } => Some(*seq),
        _ => None,
    });
    // Десять плейлистов, у второго обложки нет.
    let lists = (0..10)
        .map(|k| Playlist {
            cover_uri: (k != 1).then(|| format!("avatars.yandex.net/{k}/%%")),
            ..playlist(k, "Плейлист")
        })
        .collect();
    rig.done(Done::Playlists(seq, Ok(lists)));
    let mut covers: Vec<_> = rig
        .fx
        .jobs
        .iter()
        .filter_map(|j| match j {
            Job::PlaylistCover { kind, url, .. } => Some((*kind, url.clone())),
            _ => None,
        })
        .collect();
    covers.sort();
    assert_eq!(
        covers.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
        [0, 2, 3, 4, 5, 6, 7],
        "первые восемь, у кого обложка есть"
    );
    assert_eq!(covers[0].1, "https://avatars.yandex.net/0/100x100");

    let cover = |r: u8| {
        Arc::new(Cover {
            rgba: vec![r, 0, 0, 255],
            width: 1,
            height: 1,
            palette: crate::cover::Palette {
                accents: vec![[r, 0, 0]],
                background: [0, 0, 0],
            },
        })
    };
    rig.done(Done::PlaylistCover(seq, 2, Ok(cover(1))));
    assert!(rig.changed(Changes::OWN));
    assert!(rig.c.own().covers.contains_key(&2));
    // Ответ на прошлую загрузку списка не нужен.
    rig.done(Done::PlaylistCover(seq - 1, 3, Ok(cover(2))));
    assert!(!rig.c.own().covers.contains_key(&3));
}
