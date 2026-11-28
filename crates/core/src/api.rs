//! Клиент API Яндекс Музыки: аккаунт, поиск, ссылка на аудио, «Моя волна».

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use hmac::{Hmac, KeyInit as _, Mac as _};
use md5::{Digest as _, Md5};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::error::short;
use crate::http::{self, ANDROID_CLIENT, API_BASE, DESKTOP_CLIENT, MP3_SALT, SIGN_KEY, agent};
use crate::model::{Account, StreamInfo, Track, id_of};
use crate::{Error, ErrorKind, Result};

/// Станция «Моей волны».
pub const MY_WAVE: &str = "user:onyourwave";

/// Пакет треков волны.
#[derive(Debug, Clone)]
pub struct WaveBatch {
    pub session_id: String,
    pub batch_id: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone)]
pub struct Api {
    token: String,
}

impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Api { token: *** }")
    }
}

/// Ответ API: проверить статус и достать поле `result`.
/// Статус смотрим до разбора JSON: на 401 тело бывает и не JSON.
fn result(status: u16, text: &str) -> Result<Value> {
    if !(200..300).contains(&status) {
        let msg = serde_json::from_str::<Value>(text)
            .ok()
            .and_then(|v| {
                let m = v
                    .pointer("/error/message")
                    .or_else(|| v.pointer("/error/name"))?;
                m.as_str().map(String::from)
            })
            .unwrap_or_else(|| short(text));
        // Вход кончился — только 401. 403 бывает и с живым токеном (регион, нет Плюса),
        // из-за него выкидывать из аккаунта нельзя.
        return Err(match status {
            401 => Error::auth(format!("вход больше не действует (HTTP 401): {msg}")),
            _ => Error::server(format!("HTTP {status}: {msg}")),
        });
    }
    let v: Value = serde_json::from_str(text)
        .map_err(|_| Error::server(format!("HTTP {status}: {}", short(text))))?;
    // Забираем `result` без копирования: ответ поиска — сотни килобайт.
    match v {
        Value::Object(mut m) => Ok(m.remove("result").unwrap_or(Value::Object(m))),
        v => Ok(v),
    }
}

impl Api {
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
        }
    }

    fn auth(&self, url: &str) -> Option<String> {
        http::token_allowed(url).then(|| format!("OAuth {}", self.token))
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let url = format!("{API_BASE}{path}");
        let mut req = agent()
            .get(&url)
            .header("X-Yandex-Music-Client", ANDROID_CLIENT);
        if let Some(a) = self.auth(&url) {
            req = req.header("Authorization", a);
        }
        for (k, v) in query {
            req = req.query(*k, *v);
        }
        let mut resp = req.call()?;
        let status = resp.status().as_u16();
        result(status, &resp.body_mut().read_to_string()?)
    }

    /// POST от имени десктопного клиента: так сервер отдаёт сессии волны.
    fn post_desktop(&self, path: &str, body: &Value) -> Result<Value> {
        let url = format!("{API_BASE}{path}");
        let mut req = agent()
            .post(&url)
            .header("X-Yandex-Music-Client", DESKTOP_CLIENT)
            .header("X-Yandex-Music-Device", device_header())
            .header("X-Yandex-Music-Without-Invocation-Info", "1");
        if let Some(a) = self.auth(&url) {
            req = req.header("Authorization", a);
        }
        let mut resp = req.send_json(body)?;
        let status = resp.status().as_u16();
        result(status, &resp.body_mut().read_to_string()?)
    }

    /// Кто вошёл и есть ли Плюс.
    pub fn account(&self) -> Result<Account> {
        let v = self.get("/account/status", &[])?;
        let acc = v
            .get("account")
            .ok_or_else(|| Error::server("в ответе нет account"))?;
        let uid = acc
            .get("uid")
            .and_then(id_of)
            .ok_or_else(|| Error::auth("Яндекс не узнал токен: нужно войти заново"))?;
        let s = |k: &str| {
            acc.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Ok(Account {
            uid,
            login: s("login"),
            name: Some(s("displayName"))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| s("login")),
            has_plus: v
                .pointer("/plus/hasPlus")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    /// Поиск треков.
    pub fn search(&self, text: &str) -> Result<Vec<Track>> {
        let v = self.get(
            "/search",
            &[
                ("text", text),
                ("type", "track"),
                ("page", "0"),
                ("nocorrect", "false"),
            ],
        )?;
        Ok(v.pointer("/tracks/results")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Track::from_json).collect())
            .unwrap_or_default())
    }

    /// Прямая ссылка на аудио: сначала mp3 до 320 кбит/с через download-info,
    /// если не вышло, то через get-file-info.
    pub fn stream(&self, track_id: &str) -> Result<StreamInfo> {
        match self.stream_mp3(track_id) {
            Ok(s) => Ok(s),
            Err(e1) => self.stream_file_info(track_id).map_err(|e2| {
                // Вход кончился, если хоть один из способов так сказал.
                let kind = if e1.kind == ErrorKind::Auth {
                    e1.kind
                } else {
                    e2.kind
                };
                Error::new(kind, format!("download-info: {e1}; get-file-info: {e2}"))
            }),
        }
    }

    fn stream_mp3(&self, track_id: &str) -> Result<StreamInfo> {
        let v = self.get(&format!("/tracks/{track_id}/download-info"), &[])?;
        let variants = v
            .as_array()
            .ok_or_else(|| Error::server("пустой download-info"))?;
        let bitrate = |x: &Value| x.get("bitrateInKbps").and_then(Value::as_u64).unwrap_or(0);
        let full = |x: &Value| !x.get("preview").and_then(Value::as_bool).unwrap_or(false);
        let pick = variants
            .iter()
            .filter(|x| x.get("codec").and_then(Value::as_str) == Some("mp3"))
            .max_by_key(|x| (full(x), bitrate(x)))
            .ok_or_else(|| Error::server("нет mp3"))?;
        let info_url = pick
            .get("downloadInfoUrl")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::server("нет downloadInfoUrl"))?;
        let auth = self
            .auth(info_url)
            .ok_or_else(|| Error::server("download-info: адрес не на сервере Яндекса"))?;
        let mut resp = agent().get(info_url).header("Authorization", auth).call()?;
        if !resp.status().is_success() {
            return Err(Error::server(format!(
                "download-info HTTP {}",
                resp.status().as_u16()
            )));
        }
        let xml = resp.body_mut().read_to_string()?;
        Ok(StreamInfo {
            url: mp3_url(&xml)?,
            codec: "mp3".into(),
            bitrate_kbps: bitrate(pick) as u32,
        })
    }

    fn stream_file_info(&self, track_id: &str) -> Result<StreamInfo> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .to_string();
        // Только mp3: декодер собран без AAC, так бинарник меньше.
        let (quality, codecs, transports) = ("nq", "mp3", "raw");
        let mut mac = Hmac::<Sha256>::new_from_slice(SIGN_KEY.as_bytes())
            .map_err(|e| Error::other(e.to_string()))?;
        mac.update(
            format!("{ts}{track_id}{quality}{codecs}{transports}")
                .replace(',', "")
                .as_bytes(),
        );
        let mut sign =
            base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        // Сервер ждёт подпись без последнего символа ('=').
        sign.pop();
        let v = self.get(
            "/get-file-info",
            &[
                ("ts", &ts),
                ("trackId", track_id),
                ("quality", quality),
                ("codecs", codecs),
                ("transports", transports),
                ("sign", &sign),
            ],
        )?;
        let info = v
            .get("downloadInfo")
            .ok_or_else(|| Error::server("нет downloadInfo"))?;
        let url = info
            .get("url")
            .and_then(Value::as_str)
            .or_else(|| info.pointer("/urls/0").and_then(Value::as_str))
            .ok_or_else(|| Error::server("нет url в downloadInfo"))?;
        Ok(StreamInfo {
            url: url.to_string(),
            codec: info
                .get("codec")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_string(),
            bitrate_kbps: info.get("bitrate").and_then(Value::as_u64).unwrap_or(0) as u32,
        })
    }

    /// Начать «Мою волну»: новая сессия и первый пакет треков.
    pub fn wave_start(&self) -> Result<WaveBatch> {
        let v = self.post_desktop(
            "/rotor/session/new",
            &json!({
                "seeds": [MY_WAVE],
                "includeTracksInResponse": true,
                "includeWaveModel": true,
                "interactive": true,
            }),
        )?;
        let session = v
            .get("radioSessionId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::server("волна не вернула id сессии"))?;
        parse_batch(&v, session.to_string())
    }

    /// Следующий пакет волны. `queue`: `full_id` треков, что уже прозвучали в этой сессии
    /// (последние несколько), чтобы сервер не повторялся.
    pub fn wave_more(&self, session_id: &str, queue: &[String]) -> Result<WaveBatch> {
        let v = self.post_desktop(
            &format!("/rotor/session/{session_id}/tracks"),
            &json!({ "queue": queue }),
        )?;
        parse_batch(&v, session_id.to_string())
    }
}

fn parse_batch(v: &Value, session_id: String) -> Result<WaveBatch> {
    let tracks: Vec<Track> = v
        .get("sequence")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|it| Track::from_json(it.get("track")?))
                .collect()
        })
        .unwrap_or_default();
    if tracks.is_empty() {
        return Err(Error::server("волна вернула пустой список"));
    }
    Ok(WaveBatch {
        session_id,
        batch_id: v
            .get("batchId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        tracks,
    })
}

/// Заголовок устройства, как у десктопного клиента. uuid и device_id выводятся
/// из постоянного id устройства, поэтому между запусками не меняются.
fn device_header() -> &'static str {
    static HEADER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HEADER.get_or_init(|| {
        let id = crate::config::device_id();
        let uuid = format!(
            "{}-{}-{}-{}-{}",
            &id[..8],
            &id[8..12],
            &id[12..16],
            &id[16..20],
            &id[20..32]
        );
        let device = hex(&Sha256::digest(id.as_bytes()));
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "win32"
        };
        format!(
            "manufacturer=; model=; uuid={uuid}; os={os}; os_version=; device_id={device}; clid=0"
        )
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Ссылка на mp3 из ответа download-info: подпись — md5 от соли, пути без первого
/// символа и поля `s`.
fn mp3_url(xml: &str) -> Result<String> {
    let host = xml_tag(xml, "host")?;
    let path = xml_tag(xml, "path")?;
    let ts = xml_tag(xml, "ts")?;
    let s = xml_tag(xml, "s")?;
    let sign = hex(&Md5::digest(
        format!("{MP3_SALT}{}{s}", path.get(1..).unwrap_or("")).as_bytes(),
    ));
    Ok(format!("https://{host}/get-mp3/{sign}/{ts}{path}"))
}

fn xml_tag<'a>(xml: &'a str, name: &str) -> Result<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = xml
        .find(&open)
        .ok_or_else(|| Error::server(format!("нет <{name}> в download-info")))?
        + open.len();
    let end = xml[start..]
        .find(&close)
        .ok_or_else(|| Error::server(format!("нет </{name}>")))?
        + start;
    Ok(&xml[start..end])
}

#[cfg(test)]
mod tests {
    use crate::ErrorKind;

    #[test]
    fn only_401_means_the_login_is_gone() {
        // 401 бывает и без JSON в теле.
        assert_eq!(
            super::result(401, "<html>Unauthorized</html>")
                .unwrap_err()
                .kind,
            ErrorKind::Auth
        );
        let forbidden = r#"{"error":{"name":"forbidden","message":"region"}}"#;
        assert_eq!(
            super::result(403, forbidden).unwrap_err().kind,
            ErrorKind::Server
        );
        assert_eq!(
            super::result(200, r#"{"result":{"a":1}}"#).unwrap(),
            serde_json::json!({"a": 1})
        );
    }
    #[test]
    fn mp3_url_is_signed_like_the_official_client() {
        let xml = "<?xml version=\"1.0\" encoding=\"utf-8\"?><download-info><host>s123.storage.yandex.net</host>\
                   <path>/rmusic/U2FsdGVk/abc</path><ts>0005f1a2b3c4d</ts><region>-1</region><s>f00dfeed</s></download-info>";
        // md5("XGRlBW9FXlekgbPrRHuSiA" + "rmusic/U2FsdGVk/abc" + "f00dfeed"), посчитано отдельно.
        assert_eq!(
            super::mp3_url(xml).unwrap(),
            "https://s123.storage.yandex.net/get-mp3/860fd255fe97f028c326a7db78da0cc4/0005f1a2b3c4d/rmusic/U2FsdGVk/abc"
        );
    }
}
