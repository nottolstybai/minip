//! Что приходит в контроллер и что он отдаёт хосту.

use std::sync::Arc;
use std::time::Duration;

use crate::api::{Api, WaveBatch};
use crate::audio::{Loaded, Player};
use crate::auth::{self, DeviceCode, Poll};
use crate::config::SavedToken;
use crate::cover::{self, Cover};
use crate::lyrics::Lyrics;
use crate::media::MediaEvent;
use crate::model::{Account, Playlist, Track, WaveEvent};
use crate::{Error, Result};

use super::Source;

/// Всё, что меняет контроллер. Обобщён только результат загрузки трека: настоящий
/// трек — раскрытый декодер, в тестах его подменяет простое значение.
#[derive(Debug)]
pub enum Input<T = Loaded> {
    Cmd(Command),
    Done(Done<T>),
    Signal(Signal),
    Timer(Timer),
}

/// Просьба интерфейса, медиапанели системы или глобального сочетания.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Пауза ↔ игра; если ничего не играет — текущий трек снова, без трека — волна.
    Toggle,
    /// Явные «играть» и «пауза»: их шлёт медиапанель Windows.
    Play,
    Pause,
    Next,
    /// Первые 3 секунды — прошлый трек, дальше — в начало текущего.
    Prev,
    SeekTo(Duration),
    /// Перемотать на столько секунд вперёд, или назад — если меньше нуля.
    SeekBy(i32),
    /// Громкость от 0 до 1.
    SetVolume(f32),
    /// Громче или тише на шаг.
    VolumeBy(f32),
    ToggleShuffle,
    StartWave,
    /// Новый текст поиска: искать, когда печатать перестанут.
    SetQuery(String),
    /// Искать сейчас, не дожидаясь паузы в печати.
    SearchNow,
    /// Играть результат поиска с этим номером; очередь — все результаты.
    PlayResult(usize),
    /// Лайк текущему треку или снять его.
    ToggleLike,
    /// Дизлайк текущему треку и играть следующий.
    Dislike,
    /// Загрузить список своих плейлистов.
    LoadOwn,
    /// Играть «Мне нравится».
    PlayLiked,
    /// Играть плейлист с этим номером в `own().playlists`.
    PlayPlaylist(usize),
    Logout,
    /// Новый код входа (после неудачи — кнопка «Повторить»).
    RequestCode,
    /// Окно показали или спрятали.
    SetVisible(bool),
    /// Интерфейс показывает текст песни (или перестал): пока показывает, текст
    /// текущего трека грузится сам, и при смене трека тоже.
    ShowLyrics(bool),
}

impl From<MediaEvent> for Command {
    fn from(e: MediaEvent) -> Self {
        match e {
            MediaEvent::Toggle => Command::Toggle,
            MediaEvent::Play => Command::Play,
            MediaEvent::Pause => Command::Pause,
            MediaEvent::Next => Command::Next,
            MediaEvent::Previous => Command::Prev,
            MediaEvent::SeekTo(at) => Command::SeekTo(at),
        }
    }
}

/// Номер запуска трека: растёт при каждой смене. Загрузка и конец трека с чужим
/// номером ничего не меняют.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ticket(pub(super) u64);

/// Результат фоновой работы ([`Job`]) с номером, по которому видно, не устарел ли он.
#[derive(Debug)]
pub enum Done<T = Loaded> {
    Code(u64, Result<DeviceCode>),
    Polled(u64, Poll),
    Account(u64, Result<Account>),
    /// Вход продлён: новый токен (или почему не вышло).
    Renewed(u64, Result<SavedToken>),
    /// Текст песни трека; None — у трека его нет.
    Lyrics(u64, Result<Option<Lyrics>>),
    Searched(u64, Result<Vec<Track>>),
    WaveStarted(u64, Result<WaveBatch>),
    WaveMore(u64, Result<WaveBatch>),
    Loaded(Ticket, Result<T>),
    Cover(Ticket, Result<Arc<Cover>>),
    /// Лайкнутые и дизлайкнутые треки (полные id).
    Ratings(u64, Result<(Vec<String>, Vec<String>)>),
    /// Сервер ответил на лайк или дизлайк. `rate` — номер отметки: откатывать
    /// неудачу можно, только если после неё ничего не отмечали.
    Rated {
        seq: u64,
        rate: u64,
        track_id: String,
        /// Что было до отметки: к этому откатить, если не вышло.
        from: Rating,
        result: Result<()>,
    },
    Playlists(u64, Result<Vec<Playlist>>),
    /// Обложка плейлиста: номер загрузки списка, `kind` плейлиста.
    PlaylistCover(u64, u64, Result<Arc<Cover>>),
    /// Треки «Мне нравится» или плейлиста — новая очередь.
    Collection(u64, Source, Result<Vec<Track>>),
    /// Отзыв волне ушёл (или нет — тогда только в лог).
    WaveFeedback(Result<()>),
}

/// Отметка трека.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rating {
    None,
    Liked,
    Disliked,
}

/// Сообщения из потоков звука. Хост передаёт их контроллеру как есть.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Трек доиграл до конца.
    Ended(Ticket),
    /// Звуковое устройство пропало (выдернули наушники, сменили устройство).
    DeviceLost(u64),
}

/// Таймер: хост ставит его, когда контроллер просит, и через заданное время
/// возвращает. Своего времени у контроллера нет — поэтому тесты не ждут.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timer {
    /// Пора спросить сервер, ввёл ли пользователь код.
    Poll(u64),
    /// Код входа истёк.
    CodeExpired(u64),
    /// Печатать перестали: пора искать.
    Debounce(u64),
    /// Снова попробовать открыть звуковое устройство.
    DeviceRetry(u64),
    /// Сохранить громкость и перемешивание (после серии изменений, а не на каждое).
    SaveSettings(u64),
}

/// refresh-токен. Debug — без самого токена: работы попадают в логи.
#[derive(Clone)]
pub struct RefreshToken(pub(super) String);

impl std::fmt::Debug for RefreshToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RefreshToken(..)")
    }
}

/// Блокирующая работа, которую хост выполняет в фоне ([`Job::run`]) и возвращает
/// контроллеру результатом.
#[derive(Debug)]
pub enum Job {
    RequestCode {
        seq: u64,
    },
    Poll {
        seq: u64,
        code: DeviceCode,
    },
    Account {
        seq: u64,
        api: Api,
    },
    /// Продлить вход.
    Renew {
        seq: u64,
        refresh: RefreshToken,
    },
    Lyrics {
        seq: u64,
        api: Api,
        track_id: String,
    },
    Search {
        seq: u64,
        api: Api,
        query: String,
    },
    WaveStart {
        seq: u64,
        api: Api,
    },
    WaveMore {
        seq: u64,
        api: Api,
        session: String,
        recent: Vec<String>,
    },
    Load {
        ticket: Ticket,
        api: Api,
        track_id: String,
    },
    Cover {
        ticket: Ticket,
        url: String,
    },
    /// Обложка плейлиста для полки на старте.
    PlaylistCover {
        seq: u64,
        kind: u64,
        url: String,
    },
    /// Лайкнутые и дизлайкнутые id.
    Ratings {
        seq: u64,
        api: Api,
        uid: String,
    },
    /// Поменять отметку трека с `from` на `to` (лайк, дизлайк или ничего).
    Rate {
        seq: u64,
        rate: u64,
        api: Api,
        uid: String,
        track: Track,
        from: Rating,
        to: Rating,
    },
    Playlists {
        seq: u64,
        api: Api,
        uid: String,
    },
    /// Треки «Мне нравится»: id лайков, потом сами треки.
    Liked {
        seq: u64,
        api: Api,
        uid: String,
    },
    /// Треки плейлиста; название — для подписи источника очереди.
    Playlist {
        seq: u64,
        api: Api,
        uid: String,
        kind: u64,
        title: String,
    },
    WaveFeedback {
        api: Api,
        session: String,
        batch: String,
        event: WaveEvent,
    },
}

impl Job {
    /// Сделать работу: сеть, раскрытие трека. Блокирует, звать в фоновом потоке.
    pub fn run(self) -> Done {
        match self {
            Job::RequestCode { seq } => Done::Code(seq, auth::request_code()),
            Job::Poll { seq, code } => Done::Polled(seq, auth::poll(&code)),
            Job::Account { seq, api } => Done::Account(seq, api.account()),
            Job::Renew { seq, refresh } => Done::Renewed(seq, auth::refresh(&refresh.0)),
            Job::Lyrics { seq, api, track_id } => Done::Lyrics(seq, api.lyrics(&track_id)),
            Job::Search { seq, api, query } => Done::Searched(seq, api.search(&query)),
            Job::WaveStart { seq, api } => Done::WaveStarted(seq, api.wave_start()),
            Job::WaveMore {
                seq,
                api,
                session,
                recent,
            } => Done::WaveMore(seq, api.wave_more(&session, &recent)),
            Job::Load {
                ticket,
                api,
                track_id,
            } => Done::Loaded(
                ticket,
                api.stream(&track_id).and_then(|s| Player::load(&s.url)),
            ),
            Job::Cover { ticket, url } => Done::Cover(ticket, cover::load(&url).map(Arc::new)),
            Job::PlaylistCover { seq, kind, url } => {
                Done::PlaylistCover(seq, kind, cover::load(&url).map(Arc::new))
            }
            Job::Ratings { seq, api, uid } => Done::Ratings(
                seq,
                api.liked_ids(&uid)
                    .and_then(|liked| api.disliked_ids(&uid).map(|disliked| (liked, disliked))),
            ),
            Job::Rate {
                seq,
                rate,
                api,
                uid,
                track,
                from,
                to,
            } => Done::Rated {
                seq,
                rate,
                result: rate_on_server(&api, &uid, &track, from, to),
                track_id: track.id,
                from,
            },
            Job::Playlists { seq, api, uid } => Done::Playlists(seq, api.playlists(&uid)),
            Job::Liked { seq, api, uid } => Done::Collection(
                seq,
                Source::Liked,
                api.liked_ids(&uid).and_then(|ids| api.tracks(&ids)),
            ),
            Job::Playlist {
                seq,
                api,
                uid,
                kind,
                title,
            } => Done::Collection(
                seq,
                Source::Playlist { kind, title },
                api.playlist_tracks(&uid, kind),
            ),
            Job::WaveFeedback {
                api,
                session,
                batch,
                event,
            } => Done::WaveFeedback(api.wave_feedback(&session, &batch, &event)),
        }
    }
}

/// Что изменилось с прошлой выдачи: интерфейс перерисовывает только это.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changes(u32);

impl Changes {
    /// Вошли или вышли.
    pub const AUTH: Self = Self(1 << 0);
    /// Код входа, ошибка входа, «вход истёк».
    pub const LOGIN: Self = Self(1 << 1);
    /// Выдан новый код и окно видно: его можно положить в буфер обмена.
    pub const CODE_ISSUED: Self = Self(1 << 2);
    pub const ACCOUNT: Self = Self(1 << 3);
    /// Состояние воспроизведения, текущий трек, перемотка.
    pub const PLAYBACK: Self = Self(1 << 4);
    /// Треки, их порядок или источник.
    pub const QUEUE: Self = Self(1 << 5);
    /// Волна запускается, играет или кончилась.
    pub const WAVE: Self = Self(1 << 6);
    pub const SEARCH: Self = Self(1 << 7);
    pub const COVER: Self = Self(1 << 8);
    pub const NOTICE: Self = Self(1 << 9);
    pub const VOLUME: Self = Self(1 << 10);
    pub const SHUFFLE: Self = Self(1 << 11);
    /// Звуковое устройство открыто заново: визуализатор берёт новое кольцо семплов.
    pub const DEVICE: Self = Self(1 << 12);
    /// В медиапанели системы — другой трек (или его больше нет).
    pub const MEDIA_TRACK: Self = Self(1 << 13);
    /// В медиапанели — играет или пауза, и с какого места.
    pub const MEDIA_PLAYBACK: Self = Self(1 << 14);
    /// Изменился набор лайков (и дизлайков) или лайк текущего трека.
    pub const LIKES: Self = Self(1 << 15);
    /// Список своих плейлистов загружен, грузится или не загрузился.
    pub const OWN: Self = Self(1 << 16);
    /// Текст песни текущего трека загрузился, грузится или его нет.
    pub const LYRICS: Self = Self(1 << 17);
    pub const ALL: Self = Self((1 << 18) - 1);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for Changes {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Changes {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Что сделать хосту после очередных входов: работы в фон, таймеры, что записать
/// в лог и что перерисовать. Буферы переживают выдачи — их память переиспользуется.
#[derive(Debug, Default)]
pub struct Effects {
    pub jobs: Vec<Job>,
    pub timers: Vec<(Duration, Timer)>,
    /// Ошибки для лога: человеку их уже показали (или показывать не нужно).
    pub log: Vec<Error>,
    pub changed: Changes,
}

impl Effects {
    pub fn clear(&mut self) {
        self.jobs.clear();
        self.timers.clear();
        self.log.clear();
        self.changed = Changes::default();
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
            && self.timers.is_empty()
            && self.log.is_empty()
            && self.changed.is_empty()
    }
}

/// Сходить на сервер, чтобы отметка трека стала `to`. Прежнюю противоположную
/// снимаем явно: сервер может держать лайк и дизлайк одновременно.
fn rate_on_server(api: &Api, uid: &str, track: &Track, from: Rating, to: Rating) -> Result<()> {
    match (from, to) {
        (Rating::Disliked, Rating::Liked) => {
            api.dislike(uid, track, false)?;
            api.like(uid, track, true)
        }
        (Rating::Liked, Rating::Disliked) => {
            api.like(uid, track, false)?;
            api.dislike(uid, track, true)
        }
        (_, Rating::Liked) => api.like(uid, track, true),
        (_, Rating::Disliked) => api.dislike(uid, track, true),
        (Rating::Liked, Rating::None) => api.like(uid, track, false),
        (Rating::Disliked, Rating::None) => api.dislike(uid, track, false),
        (Rating::None, Rating::None) => Ok(()),
    }
}
