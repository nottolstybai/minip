//! Данные, которые ядро отдаёт интерфейсу.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: String,
    pub album_id: Option<String>,
    pub title: String,
    /// Версия трека, например «Remastered 2019».
    pub version: Option<String>,
    pub artists: Vec<String>,
    /// Шаблон адреса обложки с `%%` вместо размера.
    pub cover_uri: Option<String>,
    pub duration_ms: u64,
    /// Трек можно слушать (не удалён правообладателем).
    pub available: bool,
}

impl Track {
    /// `id:album_id`, в таком виде треки уходят в очередь волны.
    pub fn full_id(&self) -> String {
        match &self.album_id {
            Some(a) => format!("{}:{a}", self.id),
            None => self.id.clone(),
        }
    }

    pub fn artists_line(&self) -> String {
        self.artists.join(", ")
    }

    /// Не больше `n` исполнителей, остальные — числом: «A, B и ещё 2».
    pub fn artists_short(&self, n: usize) -> String {
        match self.artists.len() {
            len if len <= n => self.artists_line(),
            len => format!("{} и ещё {}", self.artists[..n].join(", "), len - n),
        }
    }

    /// Адрес обложки размером `size`×`size` пикселей.
    pub fn cover_url(&self, size: u32) -> Option<String> {
        let uri = self.cover_uri.as_deref()?;
        Some(format!(
            "https://{}",
            uri.trim_start_matches("https://")
                .replace("%%", &format!("{size}x{size}"))
        ))
    }

    pub(crate) fn from_json(v: &Value) -> Option<Self> {
        let id = id_of(v.get("id")?)?;
        let album_id = v.pointer("/albums/0/id").and_then(id_of);
        let artists = v
            .get("artists")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.get("name")?.as_str().map(tidy))
                    .collect()
            })
            .unwrap_or_default();
        let cover_uri = v
            .get("coverUri")
            .or_else(|| v.pointer("/albums/0/coverUri"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from);
        Some(Self {
            id,
            album_id,
            title: tidy(v.get("title").and_then(Value::as_str).unwrap_or_default()),
            version: v
                .get("version")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from),
            artists,
            cover_uri,
            duration_ms: v.get("durationMs").and_then(Value::as_u64).unwrap_or(0),
            available: v.get("available").and_then(Value::as_bool).unwrap_or(true),
        })
    }
}

/// id в ответах Яндекса приходит то строкой, то числом.
pub(crate) fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Схлопнуть пробелы: в каталоге встречается «Missy  Elliott».
fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone)]
pub struct Account {
    pub uid: String,
    pub login: String,
    pub name: String,
    pub has_plus: bool,
}

/// Плейлист пользователя.
#[derive(Debug, Clone, PartialEq)]
pub struct Playlist {
    /// Номер плейлиста у владельца: по нему просят треки.
    pub kind: u64,
    pub title: String,
    pub track_count: u32,
    /// Шаблон адреса обложки с `%%` вместо размера, как у трека.
    pub cover_uri: Option<String>,
}

impl Playlist {
    pub(crate) fn from_json(v: &Value) -> Option<Self> {
        let kind = v.get("kind")?.as_u64()?;
        // Обложка своего плейлиста — картинка (`uri`), собранного из треков — мозаика
        // (`itemsUri`); у пустого её нет, тогда берём картинку для ссылок.
        let cover_uri = v
            .pointer("/cover/uri")
            .or_else(|| v.pointer("/cover/itemsUri/0"))
            .or_else(|| v.get("ogImage"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from);
        Some(Self {
            kind,
            title: tidy(v.get("title").and_then(Value::as_str).unwrap_or_default()),
            track_count: v.get("trackCount").and_then(Value::as_u64).unwrap_or(0) as u32,
            cover_uri,
        })
    }
}

/// Отзыв «Моей волне» о треке. `track_id` — полный id («трек:альбом»),
/// `played` — сколько секунд трека прозвучало.
#[derive(Debug, Clone, PartialEq)]
pub enum WaveEvent {
    /// Трек заиграл.
    Started {
        track_id: String,
    },
    /// Доиграл до конца.
    Finished {
        track_id: String,
        played: f64,
    },
    /// Пропущен раньше конца.
    Skipped {
        track_id: String,
        played: f64,
    },
    Liked {
        track_id: String,
    },
    Unliked {
        track_id: String,
    },
    Disliked {
        track_id: String,
        played: f64,
    },
}

impl WaveEvent {
    /// Тип события, как его называет сервер.
    pub fn kind(&self) -> &'static str {
        match self {
            WaveEvent::Started { .. } => "trackStarted",
            WaveEvent::Finished { .. } => "trackFinished",
            WaveEvent::Skipped { .. } => "skip",
            WaveEvent::Liked { .. } => "like",
            WaveEvent::Unliked { .. } => "unlike",
            WaveEvent::Disliked { .. } => "dislike",
        }
    }

    pub fn track_id(&self) -> &str {
        match self {
            WaveEvent::Started { track_id }
            | WaveEvent::Finished { track_id, .. }
            | WaveEvent::Skipped { track_id, .. }
            | WaveEvent::Liked { track_id }
            | WaveEvent::Unliked { track_id }
            | WaveEvent::Disliked { track_id, .. } => track_id,
        }
    }

    /// Сколько секунд прозвучало — для событий, где сервер этого ждёт.
    pub fn played(&self) -> Option<f64> {
        match self {
            WaveEvent::Finished { played, .. }
            | WaveEvent::Skipped { played, .. }
            | WaveEvent::Disliked { played, .. } => Some(*played),
            _ => None,
        }
    }
}

/// Прямая ссылка на аудио.
#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub url: String,
    pub codec: String,
    pub bitrate_kbps: u32,
}
