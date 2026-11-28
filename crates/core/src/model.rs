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

/// Прямая ссылка на аудио.
#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub url: String,
    pub codec: String,
    pub bitrate_kbps: u32,
}
