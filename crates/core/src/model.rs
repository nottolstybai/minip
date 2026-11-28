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
        // id приходит то строкой, то числом.
        let id = match v.get("id")? {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return None,
        };
        let album_id = v.pointer("/albums/0/id").and_then(|a| match a {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
        let artists = v
            .get("artists")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.get("name")?.as_str().map(String::from))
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
            title: v
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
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

#[derive(Debug, Clone)]
pub struct Account {
    pub uid: String,
    pub login: String,
    pub name: String,
    pub has_plus: bool,
}

/// Прямая ссылка на аудио.
#[derive(Debug, Clone)]
pub struct Stream {
    pub url: String,
    pub codec: String,
    pub bitrate_kbps: u32,
}
