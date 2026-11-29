//! Контроллер плеера: всё, что плеер знает и умеет, без окна. Вход, очередь,
//! «Моя волна», поиск, коллекция, текст песни, громкость, перемешивание.
//!
//! Машина состояний без ввода-вывода. Интерфейс (хост) передаёт входы
//! ([`Controller::apply`]) и забирает последствия ([`Controller::flush`]): фоновые
//! работы ([`Job`]) выполняет в своих потоках и возвращает результатом, таймеры
//! ставит и возвращает, когда сработают. Своих потоков и часов у контроллера нет,
//! поэтому тесты идут без сети, звука и ожиданий.
//!
//! [`Changes`] говорит, что изменилось: интерфейс перерисовывает только это.
//! Позиция трека в изменения не входит — интерфейс читает её сам с нужной частотой.

mod collection;
mod device;
mod input;
mod login;
mod lyrics;
mod playback;
mod queue;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use crate::api::Api;
use crate::audio::{Player, SampleRing, Start};
use crate::auth::DeviceCode;
use crate::config::SavedToken;
use crate::cover::Cover;
use crate::lyrics::Lyrics;
use crate::model::{Account, Playlist, Track};
use crate::{Error, ErrorKind, Result};

pub use device::{Audio, ConfigStore, Store};
pub use input::{
    Changes, Command, Done, Effects, Input, Job, Rating, RefreshToken, Signal, Ticket, Timer,
};
pub use queue::{Queue, Rng, Source, seed};

/// «Назад» в первые секунды трека — на прошлый трек, дальше — в начало текущего.
const PREV_RESTARTS_AFTER: Duration = Duration::from_secs(3);
/// Сколько ждать после последней буквы, прежде чем искать.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// Сервер просит спрашивать про код реже: на столько (RFC 8628).
const SLOW_DOWN: Duration = Duration::from_secs(5);
/// Сколько раз пробовать открыть пропавшее звуковое устройство.
const DEVICE_RETRIES: u8 = 5;
/// Через сколько пробовать снова.
const DEVICE_RETRY: Duration = Duration::from_secs(2);
/// Волна просит следующий пакет, когда после текущего трека осталось меньше стольких.
const WAVE_REFILL: usize = 2;
/// Сколько последних треков отдать серверу с просьбой о пакете: он подбирает с их учётом.
const WAVE_RECENT: usize = 5;
/// Сторона обложки трека, пикселей.
const COVER_SIZE: u32 = 200;
/// Громкость и перемешивание сохраняются после паузы в изменениях, а не на каждый шаг.
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// Вход продлевается при запуске, если до конца срока меньше этого (секунды).
const RENEW_BEFORE: u64 = 7 * 24 * 60 * 60;

/// Приёмник сообщений из потоков звука: хост возвращает их контроллеру.
pub type Sink = Arc<dyn Fn(Signal) + Send + Sync>;
/// Что звать, если звуковое устройство пропало. Отдаётся фабрике плеера.
pub type Lost = Box<dyn Fn() + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    /// Ничего не играет: трек не выбран, очередь кончилась или звука нет.
    Idle,
    /// Трек выбран, звук ещё грузится (или устройство открывается заново).
    Loading,
    Playing,
    Paused,
}

/// Вход по коду, пока не вошли.
#[derive(Debug, Default)]
pub struct Login {
    pub code: Option<DeviceCode>,
    /// Код получить не вышло или вход отклонён.
    pub failed: bool,
    /// Сюда попали, потому что прошлый вход перестал действовать.
    pub expired: bool,
}

/// Что сказать человеку. Текст подбирает интерфейс.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// Не вышло: нет сети, сервер не ответил, нет звука… — по виду ошибки.
    Failed(ErrorKind),
    /// Трек не загрузился, играет следующий.
    TrackFailed,
    /// Играть нечего: в «Мне нравится» или плейлисте нет доступных треков.
    Empty,
}

#[derive(Debug, Default)]
pub struct Search {
    pub query: String,
    /// Идёт поиск: старые результаты ещё показаны, но устарели.
    pub searching: bool,
    /// Только доступные треки.
    pub results: Vec<Track>,
}

/// Свои плейлисты.
#[derive(Debug, Default)]
pub struct Own {
    pub playlists: Vec<Playlist>,
    /// Обложки первых плейлистов (по `kind`): их показывает полка на старте.
    pub covers: HashMap<u64, Arc<Cover>>,
    /// Список запрошен, ответа ещё нет.
    pub loading: bool,
    /// Последняя загрузка не удалась.
    pub failed: bool,
}

/// Текст песни трека.
#[derive(Debug, Clone)]
pub enum LyricsState {
    /// Запрошен, ответа ещё нет.
    Loading,
    Ready(Arc<Lyrics>),
    /// У трека текста нет.
    Missing,
    /// Не загрузился: нет сети, сервер не ответил.
    Failed,
}

/// С чем запустить контроллер.
pub struct Boot {
    pub token: Option<SavedToken>,
    pub volume: f32,
    pub shuffle: bool,
    pub visible: bool,
    /// Зерно для перемешивания: [`seed`] или постоянное в тестах.
    pub seed: u64,
    /// Сейчас, секунды Unix ([`crate::auth::unix_now`]): не пора ли продлить вход.
    pub now: u64,
}

/// Что показать в медиапанели системы.
#[derive(Debug, Clone, Copy)]
pub struct Media<'a> {
    pub track: &'a Track,
    pub playing: bool,
    pub position: Duration,
}

/// Сессия «Моей волны».
#[derive(Debug)]
struct Wave {
    session: String,
    /// Следующий пакет уже запрошен.
    fetching: bool,
    /// С какого трека очереди начинается каждый пакет и его id: отзыв о треке
    /// уходит с id его пакета. Волна не перемешивается, место в порядке игры и
    /// номер трека совпадают.
    batches: Vec<(usize, String)>,
}

impl Wave {
    fn new(session: String, batch: String) -> Self {
        Self {
            session,
            fetching: false,
            batches: vec![(0, batch)],
        }
    }

    fn batch_of(&self, pos: usize) -> &str {
        self.batches
            .iter()
            .rev()
            .find(|(from, _)| *from <= pos)
            .map_or("", |(_, b)| b)
    }
}

pub struct Controller<A: Audio = Player> {
    store: Box<dyn Store>,
    open: Box<dyn FnMut(Lost) -> Result<A>>,
    sink: Sink,
    fx: Effects,
    visible: bool,

    api: Option<Api>,
    /// Номер входа: ответы для прошлого входа отбрасываются.
    api_seq: u64,
    /// Чем продлить вход, когда токен перестанет действовать.
    refresh: Option<String>,
    /// Вход продлевается: отказы сервера ждут нового токена, а не выводят из аккаунта.
    renewing: bool,
    login: Login,
    /// Номер кода входа: ответы и таймеры прошлого кода отбрасываются.
    login_seq: u64,
    account: Option<Account>,

    audio: Option<A>,
    /// Номер открытия устройства: сообщения о потере старого отбрасываются.
    device_seq: u64,
    /// Сколько ещё раз пробовать открыть пропавшее устройство.
    device_retries: u8,
    /// Откуда и в каком состоянии продолжить трек, когда устройство откроется заново.
    resume: Option<Start>,

    playback: Playback,
    queue: Queue,
    ticket: Ticket,
    /// Позиция, когда звук не идёт: после остановки плеер отдаёт ноль.
    held: Duration,
    cover: Option<Arc<Cover>>,
    notice: Option<Notice>,

    wave: Option<Wave>,
    wave_starting: bool,
    /// Номер волны: ответ на старый запрос не трогает новую.
    wave_seq: u64,

    search: Search,
    /// Номер поиска: ответ и таймер паузы в печати для прошлого запроса отбрасываются.
    search_seq: u64,

    /// Лайкнутые треки: id без альбома.
    liked: HashSet<String>,
    /// Дизлайкнутые треки: id без альбома.
    disliked: HashSet<String>,
    /// Номер отметки: растёт с каждым лайком и дизлайком. Неудачу откатывает
    /// только ответ на последнюю отметку.
    rate_seq: u64,
    own: Own,
    /// Номер загрузки своих плейлистов: ответы прошлой и её обложки отбрасываются.
    own_seq: u64,
    /// Номер запроса «Мне нравится» или плейлиста: ответ на старый не играет,
    /// если с тех пор запустили что-то другое.
    play_seq: u64,

    /// Интерфейс показывает текст песни: грузить его для каждого нового трека.
    lyrics_wanted: bool,
    /// Текст последнего трека, для которого его просили: id трека и состояние.
    lyrics: Option<(String, LyricsState)>,
    /// Номер запроса текста: ответ для прошлого трека не нужен.
    lyrics_seq: u64,

    volume: f32,
    shuffle: bool,
    /// Номер изменения громкости или перемешивания: сохраняет только таймер последнего.
    settings_seq: u64,
    rng: Rng,
}

impl<A: Audio> Controller<A> {
    /// `open` открывает звуковое устройство (для настоящего плеера — `Player::new`),
    /// `sink` принимает сообщения из потоков звука и возвращает их в [`Self::apply`].
    pub fn new(
        boot: Boot,
        store: Box<dyn Store>,
        open: impl FnMut(Lost) -> Result<A> + 'static,
        sink: Sink,
    ) -> Self {
        let mut c = Self {
            store,
            open: Box::new(open),
            sink,
            fx: Effects::default(),
            visible: boot.visible,
            api: None,
            api_seq: 0,
            refresh: None,
            renewing: false,
            login: Login::default(),
            login_seq: 0,
            account: None,
            audio: None,
            device_seq: 0,
            device_retries: DEVICE_RETRIES,
            resume: None,
            playback: Playback::Idle,
            queue: Queue::default(),
            ticket: Ticket::default(),
            held: Duration::ZERO,
            cover: None,
            notice: None,
            wave: None,
            wave_starting: false,
            wave_seq: 0,
            search: Search::default(),
            search_seq: 0,
            liked: HashSet::new(),
            disliked: HashSet::new(),
            rate_seq: 0,
            own: Own::default(),
            own_seq: 0,
            play_seq: 0,
            lyrics_wanted: false,
            lyrics: None,
            lyrics_seq: 0,
            volume: boot.volume.clamp(0.0, 1.0),
            shuffle: boot.shuffle,
            settings_seq: 0,
            rng: Rng::new(boot.seed),
        };
        c.mark(Changes::ALL);
        match boot.token {
            Some(t) => {
                c.refresh = t.refresh;
                c.api = Some(Api::new(t.access));
                // Срок кончается (или кончился): продлеваем сразу. Старый токен пока
                // работает, а отказ на нём подождёт нового.
                if t.expires_at.is_some_and(|at| at <= boot.now + RENEW_BEFORE) {
                    c.renew();
                }
                c.fetch_account();
            }
            None if c.visible => c.request_code(),
            None => {}
        }
        c.open_player();
        c
    }

    pub fn apply(&mut self, input: Input<A::Track>) {
        match input {
            Input::Cmd(c) => self.command(c),
            Input::Done(d) => self.done(d),
            Input::Signal(s) => self.signal(s),
            Input::Timer(t) => self.timer(t),
        }
    }

    /// Забрать накопленное: работы, таймеры, лог и что изменилось. `out` очищается,
    /// его буферы контроллер берёт себе под следующие входы.
    pub fn flush(&mut self, out: &mut Effects) {
        out.clear();
        std::mem::swap(&mut self.fx, out);
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::Toggle => self.toggle(),
            // Windows шлёт «играть» или «пауза» по тому, что показано в её панели.
            Command::Play if matches!(self.playback, Playback::Paused | Playback::Idle) => {
                self.toggle();
            }
            Command::Pause if self.playback == Playback::Playing => self.toggle(),
            Command::Play | Command::Pause => {}
            Command::Next => self.skip(),
            Command::Prev => self.prev(),
            Command::SeekTo(at) => self.seek(at),
            Command::SeekBy(secs) => self.seek_by(secs),
            Command::SetVolume(v) => self.set_volume(v),
            Command::VolumeBy(d) => self.set_volume(self.volume + d),
            Command::ToggleShuffle => self.toggle_shuffle(),
            Command::StartWave => self.start_wave(),
            Command::SetQuery(q) => self.set_query(q),
            Command::SearchNow => self.search_now(),
            Command::PlayResult(i) => self.play_result(i),
            Command::ToggleLike => self.toggle_like(),
            Command::Dislike => self.dislike(),
            Command::LoadOwn => self.load_own(),
            Command::PlayLiked => self.play_liked(),
            Command::PlayPlaylist(i) => self.play_playlist(i),
            Command::Logout => self.logout(false),
            Command::RequestCode if self.api.is_none() => self.request_code(),
            Command::RequestCode => {}
            Command::SetVisible(v) => self.set_visible(v),
            Command::ShowLyrics(show) => self.show_lyrics(show),
        }
    }

    fn done(&mut self, d: Done<A::Track>) {
        match d {
            Done::Code(seq, r) => self.code_ready(seq, r),
            Done::Polled(seq, p) => self.polled(seq, p),
            Done::Account(seq, r) => self.account_ready(seq, r),
            Done::Renewed(seq, r) => self.renewed(seq, r),
            Done::Lyrics(seq, r) => self.lyrics_ready(seq, r),
            Done::Searched(seq, r) => self.searched(seq, r),
            Done::WaveStarted(seq, r) => self.wave_started(seq, r),
            Done::WaveMore(seq, r) => self.wave_more(seq, r),
            Done::Loaded(ticket, r) => self.loaded(ticket, r),
            Done::Cover(ticket, r) => self.cover_ready(ticket, r),
            Done::Ratings(seq, r) => self.ratings_ready(seq, r),
            Done::Rated {
                seq,
                rate,
                track_id,
                from,
                result,
            } => self.rated(seq, rate, track_id, from, result),
            Done::Playlists(seq, r) => self.playlists_ready(seq, r),
            Done::PlaylistCover(seq, kind, r) => self.playlist_cover_ready(seq, kind, r),
            Done::Collection(seq, source, r) => self.collection_ready(seq, source, r),
            Done::WaveFeedback(Ok(())) => {}
            // Волна без отзыва играет дальше: человеку об этом знать незачем.
            Done::WaveFeedback(Err(e)) => self.log(e),
        }
    }

    fn signal(&mut self, s: Signal) {
        match s {
            Signal::Ended(ticket) if ticket == self.ticket => {
                self.wave_finished();
                self.advance();
            }
            Signal::Ended(_) => {}
            Signal::DeviceLost(seq) if seq == self.device_seq => self.device_lost(),
            Signal::DeviceLost(_) => {}
        }
    }

    fn timer(&mut self, t: Timer) {
        match t {
            Timer::Poll(seq) => self.poll_due(seq),
            Timer::CodeExpired(seq) => self.code_expired(seq),
            Timer::Debounce(seq) if seq == self.search_seq => self.run_search(),
            Timer::DeviceRetry(seq) if seq == self.device_seq => self.reopen(),
            Timer::SaveSettings(seq) if seq == self.settings_seq => self.save_settings(),
            Timer::Debounce(_) | Timer::DeviceRetry(_) | Timer::SaveSettings(_) => {}
        }
    }

    // ——— Состояние для интерфейса ———

    pub fn signed_in(&self) -> bool {
        self.api.is_some()
    }

    pub fn login(&self) -> &Login {
        &self.login
    }

    pub fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    pub fn playback(&self) -> Playback {
        self.playback
    }

    pub fn queue(&self) -> &Queue {
        &self.queue
    }

    pub fn current(&self) -> Option<&Track> {
        self.queue.current()
    }

    /// Есть ли куда идти «вперёд»: в очереди или в волне, которая догрузит.
    pub fn has_next(&self) -> bool {
        self.queue.has_next() || (self.wave.is_some() && self.queue.pos().is_some())
    }

    /// Волна играет.
    pub fn in_wave(&self) -> bool {
        self.wave.is_some()
    }

    /// Волна запрошена, ответа ещё нет.
    pub fn wave_starting(&self) -> bool {
        self.wave_starting
    }

    pub fn search(&self) -> &Search {
        &self.search
    }

    /// Лайкнут ли трек. Пока список лайков не пришёл — нет.
    pub fn is_liked(&self, track: &Track) -> bool {
        self.liked.contains(&track.id)
    }

    pub fn is_disliked(&self, track: &Track) -> bool {
        self.disliked.contains(&track.id)
    }

    /// Сколько треков в «Мне нравится».
    pub fn liked_count(&self) -> usize {
        self.liked.len()
    }

    /// Свои плейлисты; список грузится по [`Command::LoadOwn`].
    pub fn own(&self) -> &Own {
        &self.own
    }

    pub fn cover(&self) -> Option<&Arc<Cover>> {
        self.cover.as_ref()
    }

    pub fn notice(&self) -> Option<Notice> {
        self.notice
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    /// Сработает ли `ToggleShuffle`. В волне — нет: сервер и так подбирает её на ходу,
    /// интерфейсу стоит так и сказать и приглушить пункт в палитре.
    pub fn can_shuffle(&self) -> bool {
        self.queue.source() != Some(&Source::Wave)
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    /// Где трек сейчас. Пока звук идёт — у плеера, с точностью до кадра звука.
    pub fn position(&self) -> Duration {
        match self.playback {
            Playback::Playing | Playback::Paused => {
                self.audio.as_ref().map_or(self.held, A::position)
            }
            Playback::Loading => self.resume.map_or(Duration::ZERO, |r| r.at),
            Playback::Idle => self.held,
        }
    }

    /// Что показать в медиапанели системы; None — убрать плеер из неё.
    pub fn media(&self) -> Option<Media<'_>> {
        if !self.signed_in() {
            return None;
        }
        Some(Media {
            track: self.queue.current()?,
            playing: self.playback == Playback::Playing,
            position: self.position(),
        })
    }

    /// Семплы для визуализатора; после [`Changes::DEVICE`] — новые.
    pub fn samples(&self) -> Option<&SampleRing> {
        self.audio.as_ref().map(A::samples)
    }

    // ——— Общее ———

    fn mark(&mut self, c: Changes) {
        self.fx.changed |= c;
    }

    fn log(&mut self, e: Error) {
        self.fx.log.push(e);
    }

    fn job(&mut self, j: Job) {
        self.fx.jobs.push(j);
    }

    fn after(&mut self, delay: Duration, t: Timer) {
        self.fx.timers.push((delay, t));
    }

    fn set_notice(&mut self, n: Option<Notice>) {
        if self.notice != n {
            self.notice = n;
            self.mark(Changes::NOTICE);
        }
    }

    /// Показать ошибку. Если вход больше не действует — продлить его, а если нечем —
    /// вернуться ко входу.
    fn fail(&mut self, e: Error) {
        let kind = e.kind;
        self.log(e);
        if kind == ErrorKind::Auth {
            if self.refresh.is_some() {
                self.renew();
            } else {
                self.logout(true);
            }
        } else {
            self.set_notice(Some(Notice::Failed(kind)));
        }
    }

    /// Выйти: забыть токен, остановить музыку, отбросить всё, что ещё в пути.
    /// `expired` — вход кончился сам, а не человек вышел. Громкость и перемешивание
    /// остаются.
    fn logout(&mut self, expired: bool) {
        self.store.clear_token();
        self.api = None;
        self.api_seq += 1;
        self.refresh = None;
        self.renewing = false;
        self.account = None;

        self.wave = None;
        self.wave_starting = false;
        self.wave_seq += 1;
        self.search = Search::default();
        self.search_seq += 1;
        // Коллекция — чужая для следующего входа; ответы на её запросы
        // отбрасываются по api_seq и номерам ниже.
        self.liked.clear();
        self.disliked.clear();
        self.rate_seq += 1;
        self.own = Own::default();
        self.own_seq += 1;
        self.play_seq += 1;
        self.lyrics = None;
        self.lyrics_seq += 1;

        if let Some(a) = &self.audio {
            a.stop();
        }
        self.ticket.0 += 1;
        self.playback = Playback::Idle;
        self.resume = None;
        self.queue.clear();
        self.held = Duration::ZERO;
        self.cover = None;
        self.notice = None;
        self.mark(
            Changes::AUTH
                | Changes::LOGIN
                | Changes::ACCOUNT
                | Changes::PLAYBACK
                | Changes::QUEUE
                | Changes::WAVE
                | Changes::SEARCH
                | Changes::COVER
                | Changes::NOTICE
                | Changes::MEDIA_TRACK
                | Changes::LIKES
                | Changes::OWN
                | Changes::LYRICS,
        );
        self.login.expired = expired;
        // Скрытое окно код не просит: попросит, когда его покажут.
        if self.visible {
            self.request_code();
        } else {
            self.login.code = None;
        }
    }

    // ——— Окно, громкость, перемешивание ———

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        // Пока окно скрыто, кадров нет и звук не копит семплы для спектра.
        if let Some(a) = &self.audio {
            a.set_analysis(visible);
        }
        // Вход прятали (или код кончился, пока окно было скрыто): код берём сейчас.
        if visible && self.api.is_none() && self.login.code.is_none() && !self.login.failed {
            self.request_code();
        }
    }

    fn set_volume(&mut self, level: f32) {
        if !level.is_finite() {
            return;
        }
        let level = level.clamp(0.0, 1.0);
        if level == self.volume {
            return;
        }
        self.volume = level;
        if let Some(a) = &self.audio {
            a.set_volume(level);
        }
        self.mark(Changes::VOLUME);
        self.save_later();
    }

    /// Перемешать очередь или вернуть порядок; в волне — ничего (см. [`Self::can_shuffle`]).
    fn toggle_shuffle(&mut self) {
        if !self.can_shuffle() {
            return;
        }
        self.shuffle = !self.shuffle;
        if self.shuffle {
            self.queue.shuffle(&mut self.rng);
        } else {
            self.queue.unshuffle();
        }
        self.mark(Changes::SHUFFLE | Changes::QUEUE);
        self.save_later();
    }

    fn save_later(&mut self) {
        self.settings_seq += 1;
        self.after(SAVE_AFTER, Timer::SaveSettings(self.settings_seq));
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.store.save_playback(self.volume, self.shuffle) {
            self.log(e);
        }
    }
}
