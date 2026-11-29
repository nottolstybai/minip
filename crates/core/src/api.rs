//! Клиент API Яндекс Музыки: аккаунт, поиск, ссылка на аудио, текст песни,
//! «Моя волна», коллекция (лайки, дизлайки, плейлисты; см.
//! `docs/yandex-api-collection.md`).

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use hmac::{Hmac, KeyInit as _, Mac as _};
use md5::{Digest as _, Md5};
use serde_json::{Value, json};
use sha2::Sha256;
use ureq::RequestBuilder;

use crate::auth::unix_now;
use crate::error::short;
use crate::http::{self, ANDROID_CLIENT, API_BASE, DESKTOP_CLIENT, MP3_SALT, SIGN_KEY, agent};
use crate::lyrics::Lyrics;
use crate::model::{Account, Playlist, StreamInfo, Track, WaveEvent, id_of};
use crate::{Error, ErrorKind, Result};

/// Станция «Моей волны».
pub const MY_WAVE: &str = "user:onyourwave";

/// Сколько треков просить за раз в [`Api::tracks`]. Предел сервера не известен
/// (178 за раз проходят), поэтому большой список — пачками.
pub const TRACKS_PER_REQUEST: usize = 250;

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

/// Без токена: Debug попадает в логи.
impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Api { token: *** }")
    }
}

impl Api {
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
        }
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
        let ts = unix_now().to_string();
        // Только mp3: декодер собран без AAC, так бинарник меньше.
        let (quality, codecs, transports) = ("nq", "mp3", "raw");
        // В подписи параметры идут подряд, списки — без запятых.
        let mut sign =
            sign(&format!("{ts}{track_id}{quality}{codecs}{transports}").replace(',', ""))?;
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

    /// Текст песни: с отметками времени, если они есть, иначе простой. None — у трека
    /// нет текста.
    pub fn lyrics(&self, track_id: &str) -> Result<Option<Lyrics>> {
        if let Some(l) = self
            .lyrics_text(track_id, true)?
            .as_deref()
            .and_then(Lyrics::from_lrc)
        {
            return Ok(Some(l));
        }
        Ok(self
            .lyrics_text(track_id, false)?
            .as_deref()
            .and_then(Lyrics::from_text))
    }

    /// Текст песни как его отдаёт Яндекс: LRC (`synced`, строки с отметками
    /// `[мм:сс.сс]`) или простой текст. None — у трека нет текста в таком виде.
    pub fn lyrics_text(&self, track_id: &str, synced: bool) -> Result<Option<String>> {
        let ts = unix_now().to_string();
        // Подпись — целиком, с `=` на конце (у get-file-info — без него).
        let sign = sign(&format!("{track_id}{ts}"))?;
        let format = if synced { "LRC" } else { "TEXT" };
        let (status, text) = self.get_raw(
            &format!("/tracks/{track_id}/lyrics"),
            &[("format", format), ("timeStamp", &ts), ("sign", &sign)],
        )?;
        // Текста нет — сервер отвечает 404.
        if status == 404 {
            return Ok(None);
        }
        let v = result(status, &text)?;
        let url = v
            .get("downloadUrl")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::server("текст песни: нет downloadUrl"))?;
        // Сам текст — по ссылке, без токена.
        let (status, text) = status_and_text(agent().get(url).call()?)?;
        if !(200..300).contains(&status) {
            return Err(Error::server(format!(
                "текст песни: HTTP {status}: {}",
                short(&text)
            )));
        }
        Ok(Some(text))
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

    /// Отзыв волне о треке: начал играть, доиграл, пропущен, лайк, дизлайк.
    /// Время события ставится здесь, в момент отправки.
    pub fn wave_feedback(&self, session_id: &str, batch_id: &str, event: &WaveEvent) -> Result<()> {
        self.post_desktop(
            &format!("/rotor/session/{session_id}/feedback"),
            &feedback_body(batch_id, event, &iso_now()),
        )?;
        Ok(())
    }

    // ——— Коллекция ———

    /// Полные идентификаторы («трек:альбом») лайкнутых треков, от новых к старым.
    pub fn liked_ids(&self, uid: &str) -> Result<Vec<String>> {
        parse_library(&self.get(&format!("/users/{uid}/likes/tracks"), &[])?)
    }

    /// То же для дизлайков.
    pub fn disliked_ids(&self, uid: &str) -> Result<Vec<String>> {
        parse_library(&self.get(&format!("/users/{uid}/dislikes/tracks"), &[])?)
    }

    /// Треки по идентификаторам (`id` или `id:альбом`), в том же порядке. Большой
    /// список запрашивается пачками по [`TRACKS_PER_REQUEST`]. Чего сервер не вернул,
    /// того в ответе нет.
    pub fn tracks(&self, ids: &[String]) -> Result<Vec<Track>> {
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(TRACKS_PER_REQUEST) {
            let v = self.post_form("/tracks", &tracks_form(chunk))?;
            out.extend(in_order(chunk, parse_tracks(&v)?));
        }
        Ok(out)
    }

    /// Поставить (`on = true`) или снять лайк.
    pub fn like(&self, uid: &str, track: &Track, on: bool) -> Result<()> {
        let (path, form) = rate_request(uid, "likes", track, on);
        parse_revision(&self.post_form(&path, &form)?)
    }

    /// Поставить или снять дизлайк.
    pub fn dislike(&self, uid: &str, track: &Track, on: bool) -> Result<()> {
        let (path, form) = rate_request(uid, "dislikes", track, on);
        parse_revision(&self.post_form(&path, &form)?)
    }

    /// Плейлисты пользователя.
    pub fn playlists(&self, uid: &str) -> Result<Vec<Playlist>> {
        parse_playlists(&self.get(&format!("/users/{uid}/playlists/list"), &[])?)
    }

    /// Треки плейлиста по порядку. Если сервер отдал часть треков без описания
    /// (только id), они дозапрашиваются через [`Self::tracks`].
    pub fn playlist_tracks(&self, uid: &str, kind: u64) -> Result<Vec<Track>> {
        let v = self.get(
            &format!("/users/{uid}/playlists/{kind}"),
            &[("rich-tracks", "true")],
        )?;
        let entries = parse_playlist(&v)?;
        let missing: Vec<String> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Bare(id) => Some(id.clone()),
                Entry::Full(_) => None,
            })
            .collect();
        let fetched = if missing.is_empty() {
            Vec::new()
        } else {
            self.tracks(&missing)?
        };
        Ok(fill_playlist(entries, fetched))
    }

    // ——— HTTP ———

    /// Заголовок с токеном, если адрес на сервере Яндекса.
    fn auth(&self, url: &str) -> Option<String> {
        http::token_allowed(url).then(|| format!("OAuth {}", self.token))
    }

    /// Добавить к запросу токен (см. [`Self::auth`]).
    fn authorized<B>(&self, req: RequestBuilder<B>, url: &str) -> RequestBuilder<B> {
        match self.auth(url) {
            Some(a) => req.header("Authorization", a),
            None => req,
        }
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let (status, text) = self.get_raw(path, query)?;
        result(status, &text)
    }

    /// GET без разбора ответа: код и тело.
    fn get_raw(&self, path: &str, query: &[(&str, &str)]) -> Result<(u16, String)> {
        let url = format!("{API_BASE}{path}");
        let req = agent()
            .get(&url)
            .header("X-Yandex-Music-Client", ANDROID_CLIENT);
        let mut req = self.authorized(req, &url);
        for (k, v) in query {
            req = req.query(*k, *v);
        }
        status_and_text(req.call()?)
    }

    /// POST от имени десктопного клиента: так сервер отдаёт сессии волны.
    fn post_desktop(&self, path: &str, body: &Value) -> Result<Value> {
        let url = format!("{API_BASE}{path}");
        let req = agent()
            .post(&url)
            .header("X-Yandex-Music-Client", DESKTOP_CLIENT)
            .header("X-Yandex-Music-Device", device_header())
            .header("X-Yandex-Music-Without-Invocation-Info", "1");
        let (status, text) = status_and_text(self.authorized(req, &url).send_json(body)?)?;
        result(status, &text)
    }

    /// POST с телом-формой: так устроены методы коллекции (лайки, треки по id).
    fn post_form(&self, path: &str, form: &[(&str, String)]) -> Result<Value> {
        let url = format!("{API_BASE}{path}");
        let req = agent()
            .post(&url)
            .header("X-Yandex-Music-Client", ANDROID_CLIENT);
        let resp = self
            .authorized(req, &url)
            .send_form(form.iter().map(|(k, v)| (*k, v.as_str())))?;
        let (status, text) = status_and_text(resp)?;
        result(status, &text)
    }
}

// ——— Ответы ———

/// Код ответа и тело целиком.
fn status_and_text(mut resp: ureq::http::Response<ureq::Body>) -> Result<(u16, String)> {
    let status = resp.status().as_u16();
    Ok((status, resp.body_mut().read_to_string()?))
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

/// Лайки и дизлайки: `{"library": {"tracks": [{"id", "albumId", "timestamp"}]}}`.
fn parse_library(v: &Value) -> Result<Vec<String>> {
    let tracks = v
        .pointer("/library/tracks")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::server("в ответе нет library.tracks"))?;
    Ok(tracks.iter().filter_map(full_id_of).collect())
}

/// Ответ `/tracks`: просто массив треков.
fn parse_tracks(v: &Value) -> Result<Vec<Track>> {
    let a = v
        .as_array()
        .ok_or_else(|| Error::server("в ответе нет списка треков"))?;
    Ok(a.iter().filter_map(Track::from_json).collect())
}

/// Треки в порядке запроса: сервер свой порядок не обещает.
fn in_order(ids: &[String], tracks: Vec<Track>) -> Vec<Track> {
    let mut by_id = by_plain_id(tracks);
    ids.iter()
        .filter_map(|id| by_id.remove(plain_id(id)))
        .collect()
}

/// Лайк и дизлайк отвечают новой ревизией библиотеки: `{"revision": 123}`.
fn parse_revision(v: &Value) -> Result<()> {
    match v.get("revision") {
        Some(_) => Ok(()),
        None => Err(Error::server("сервер не подтвердил изменение")),
    }
}

fn parse_playlists(v: &Value) -> Result<Vec<Playlist>> {
    let a = v
        .as_array()
        .ok_or_else(|| Error::server("в ответе нет списка плейлистов"))?;
    Ok(a.iter().filter_map(Playlist::from_json).collect())
}

/// Строка плейлиста: трек целиком или только его id.
#[derive(Debug, PartialEq)]
enum Entry {
    Full(Track),
    Bare(String),
}

/// Плейлист: `{"tracks": [{"id", "albumId"?, "track": {…}?}]}`.
fn parse_playlist(v: &Value) -> Result<Vec<Entry>> {
    let a = v
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::server("в ответе нет треков плейлиста"))?;
    Ok(a.iter()
        .filter_map(|it| match it.get("track").and_then(Track::from_json) {
            Some(t) => Some(Entry::Full(t)),
            None => full_id_of(it).map(Entry::Bare),
        })
        .collect())
}

/// Подставить дозапрошенные треки на места строк без описания.
fn fill_playlist(entries: Vec<Entry>, fetched: Vec<Track>) -> Vec<Track> {
    let mut by_id = by_plain_id(fetched);
    entries
        .into_iter()
        .filter_map(|e| match e {
            Entry::Full(t) => Some(t),
            Entry::Bare(id) => by_id.remove(plain_id(&id)),
        })
        .collect()
}

/// «id:альбом» из `{"id", "albumId"?}`; без альбома — просто id.
fn full_id_of(item: &Value) -> Option<String> {
    let id = id_of(item.get("id")?)?;
    Some(match item.get("albumId").and_then(id_of) {
        Some(album) => format!("{id}:{album}"),
        None => id,
    })
}

/// `id` из «id:альбом».
fn plain_id(full: &str) -> &str {
    full.split(':').next().unwrap_or(full)
}

/// Треки по простому id: сервер отвечает простыми id, а просили полными.
fn by_plain_id(tracks: Vec<Track>) -> HashMap<String, Track> {
    tracks.into_iter().map(|t| (t.id.clone(), t)).collect()
}

// ——— Что уходит на сервер ———

/// Тело запроса `/tracks`: id через запятую.
fn tracks_form(ids: &[String]) -> Vec<(&'static str, String)> {
    vec![
        ("track-ids", ids.join(",")),
        ("with-positions", "false".into()),
    ]
}

/// Адрес и тело лайка или дизлайка. `what` — `likes` или `dislikes`.
fn rate_request(
    uid: &str,
    what: &str,
    track: &Track,
    on: bool,
) -> (String, Vec<(&'static str, String)>) {
    let action = if on { "add-multiple" } else { "remove" };
    (
        format!("/users/{uid}/{what}/tracks/{action}"),
        vec![("track-ids", track.full_id())],
    )
}

/// Тело отзыва волне.
fn feedback_body(batch_id: &str, event: &WaveEvent, timestamp: &str) -> Value {
    let mut ev = json!({
        "type": event.kind(),
        "timestamp": timestamp,
        "trackId": event.track_id(),
    });
    if let Some(played) = event.played() {
        ev["totalPlayedSeconds"] = json!(played);
    }
    let mut body = json!({ "event": ev });
    if !batch_id.is_empty() {
        body["batchId"] = json!(batch_id);
    }
    body
}

/// Заголовок устройства, как у десктопного клиента. uuid и device_id выводятся
/// из постоянного id устройства, поэтому между запусками не меняются.
fn device_header() -> &'static str {
    static HEADER: OnceLock<String> = OnceLock::new();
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

// ——— Подписи ———

/// Подпись запроса ключом приложения: HMAC-SHA256 в base64.
fn sign(message: &str) -> Result<String> {
    let mut mac = Hmac::<Sha256>::new_from_slice(SIGN_KEY.as_bytes())
        .map_err(|e| Error::other(e.to_string()))?;
    mac.update(message.as_bytes());
    Ok(base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes()))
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

/// Текст тега `<name>…</name>`: download-info — маленький XML без вложенности.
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ——— Время ———

fn iso_now() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    iso(d.as_secs(), d.subsec_millis())
}

/// Время UTC в ISO 8601 с миллисекундами: `2024-01-01T12:00:00.000Z`.
fn iso(secs: u64, millis: u32) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Дата из числа дней (алгоритм Говарда Хиннанта, civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Поле `result` удачного ответа.
    fn res(text: &str) -> Value {
        result(200, text).unwrap()
    }

    fn track(id: &str, album: &str) -> Track {
        Track {
            id: id.into(),
            album_id: Some(album.into()),
            title: "Песня".into(),
            version: None,
            artists: vec![],
            cover_uri: None,
            duration_ms: 1000,
            available: true,
        }
    }

    #[test]
    fn only_401_means_the_login_is_gone() {
        // 401 бывает и без JSON в теле.
        assert_eq!(
            result(401, "<html>Unauthorized</html>").unwrap_err().kind,
            ErrorKind::Auth
        );
        let forbidden = r#"{"error":{"name":"forbidden","message":"region"}}"#;
        assert_eq!(result(403, forbidden).unwrap_err().kind, ErrorKind::Server);
        assert_eq!(res(r#"{"result":{"a":1}}"#), json!({"a": 1}));
    }

    #[test]
    fn likes_come_as_full_ids_newest_first() {
        // Сокращённый ответ /users/{uid}/likes/tracks; dislikes устроен так же.
        let text = r#"{"invocationInfo":{"req-id":"x"},"result":{"library":{
            "uid":1234567,"revision":224,"playlistUuid":"lk.00000000-0000",
            "tracks":[
                {"albumId":"36202297","id":"72541592","timestamp":"2026-06-24T08:58:03+00:00"},
                {"albumId":34487719,"id":134116337,"timestamp":"2026-06-24T08:57:50+00:00"},
                {"id":"77682198","timestamp":"2020-01-01T00:00:00+00:00"}
            ]}}}"#;
        assert_eq!(
            parse_library(&res(text)).unwrap(),
            ["72541592:36202297", "134116337:34487719", "77682198"]
        );
        assert!(parse_library(&res(r#"{"result":{}}"#)).is_err());
    }

    #[test]
    fn tracks_are_asked_by_comma_list_and_returned_in_request_order() {
        let ids = vec!["2:20".to_string(), "1:10".to_string(), "3".to_string()];
        assert_eq!(
            tracks_form(&ids),
            [
                ("track-ids", "2:20,1:10,3".to_string()),
                ("with-positions", "false".to_string())
            ]
        );
        // Ответ /tracks — массив треков; порядок у сервера свой, одного трека нет.
        let text = r#"{"result":[
            {"id":"1","title":"Один","albums":[{"id":10}],"durationMs":1000,"available":true,
             "artists":[{"name":"Группа"}]},
            {"id":"2","title":"Два","albums":[{"id":20}],"durationMs":2000,"available":false}
        ]}"#;
        let got = in_order(&ids, parse_tracks(&res(text)).unwrap());
        let order: Vec<_> = got.iter().map(|t| t.full_id()).collect();
        assert_eq!(order, ["2:20", "1:10"]);
        assert!(!got[0].available, "недоступный трек остаётся как есть");
    }

    #[test]
    fn like_and_dislike_requests() {
        let t = track("72541592", "36202297");
        assert_eq!(
            rate_request("42", "likes", &t, true),
            (
                "/users/42/likes/tracks/add-multiple".to_string(),
                vec![("track-ids", "72541592:36202297".to_string())]
            )
        );
        assert_eq!(
            rate_request("42", "dislikes", &t, false).0,
            "/users/42/dislikes/tracks/remove"
        );
        assert!(parse_revision(&res(r#"{"result":{"revision":225}}"#)).is_ok());
        assert!(parse_revision(&res(r#"{"result":"ok"}"#)).is_err());
    }

    #[test]
    fn playlists_with_picture_mosaic_and_no_cover() {
        let text = r#"{"result":[
            {"kind":1001,"title":"Вечер","trackCount":3,"uid":1234567,
             "cover":{"type":"mosaic","custom":false,"itemsUri":["avatars.example/a/%%","avatars.example/b/%%"]},
             "ogImage":"avatars.example/og/%%"},
            {"kind":1002,"title":"Своя  обложка","trackCount":5,
             "cover":{"type":"pic","uri":"avatars.example/pic/%%","custom":true}},
            {"kind":1000,"title":"Пустой","trackCount":0,"cover":{"error":"cover doesn't exist"},"ogImage":""}
        ]}"#;
        let got = parse_playlists(&res(text)).unwrap();
        assert_eq!(
            got,
            [
                Playlist {
                    kind: 1001,
                    title: "Вечер".into(),
                    track_count: 3,
                    cover_uri: Some("avatars.example/a/%%".into())
                },
                Playlist {
                    kind: 1002,
                    title: "Своя обложка".into(),
                    track_count: 5,
                    cover_uri: Some("avatars.example/pic/%%".into())
                },
                Playlist {
                    kind: 1000,
                    title: "Пустой".into(),
                    track_count: 0,
                    cover_uri: None
                },
            ]
        );
    }

    #[test]
    fn a_playlist_keeps_order_and_fills_bare_rows() {
        // Ответ /users/{uid}/playlists/{kind}: строки с треком целиком и без.
        let text = r#"{"result":{"kind":102,"title":"Распознано","trackCount":3,
            "pager":{"page":0,"perPage":3,"total":3},
            "tracks":[
                {"id":27395628,"originalIndex":0,"timestamp":"2020-01-01T00:00:00+00:00",
                 "track":{"id":"27395628","title":"Only You","albums":[{"id":3280462}],"available":true}},
                {"id":5,"albumId":50,"originalIndex":1},
                {"id":"77682198","originalIndex":2,
                 "track":{"id":"77682198","title":"Goyo","albums":[],"available":false,"durationMs":null}}
            ]}}"#;
        let entries = parse_playlist(&res(text)).unwrap();
        assert_eq!(entries[1], Entry::Bare("5:50".into()));
        let got = fill_playlist(entries, vec![track("5", "50")]);
        let ids: Vec<_> = got.iter().map(|t| t.full_id()).collect();
        assert_eq!(ids, ["27395628:3280462", "5:50", "77682198"]);
        assert!(!got[2].available);
    }

    #[test]
    fn wave_feedback_body() {
        let ev = WaveEvent::Skipped {
            track_id: "1:10".into(),
            played: 12.5,
        };
        assert_eq!(
            feedback_body("b.1", &ev, "2024-01-01T12:00:00.000Z"),
            json!({
                "event": {
                    "type": "skip",
                    "timestamp": "2024-01-01T12:00:00.000Z",
                    "trackId": "1:10",
                    "totalPlayedSeconds": 12.5
                },
                "batchId": "b.1"
            })
        );
        let started = feedback_body(
            "",
            &WaveEvent::Started {
                track_id: "1:10".into(),
            },
            "t",
        );
        assert_eq!(
            started,
            json!({"event": {"type": "trackStarted", "timestamp": "t", "trackId": "1:10"}})
        );
        // Отзыв подтверждается простым "ok": разбор — обычный `result`.
        assert_eq!(res(r#"{"result":"ok"}"#), json!("ok"));
    }

    #[test]
    fn iso_time() {
        assert_eq!(iso(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_700_000_000, 42), "2023-11-14T22:13:20.042Z");
        assert_eq!(iso(951_782_400, 0), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn mp3_url_is_signed_like_the_official_client() {
        let xml = "<?xml version=\"1.0\" encoding=\"utf-8\"?><download-info><host>s123.storage.yandex.net</host>\
                   <path>/rmusic/U2FsdGVk/abc</path><ts>0005f1a2b3c4d</ts><region>-1</region><s>f00dfeed</s></download-info>";
        // md5("XGRlBW9FXlekgbPrRHuSiA" + "rmusic/U2FsdGVk/abc" + "f00dfeed"), посчитано отдельно.
        assert_eq!(
            mp3_url(xml).unwrap(),
            "https://s123.storage.yandex.net/get-mp3/860fd255fe97f028c326a7db78da0cc4/0005f1a2b3c4d/rmusic/U2FsdGVk/abc"
        );
    }
}
