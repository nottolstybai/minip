//! Вход по коду устройства (RFC 8628): приложение показывает код, пользователь вводит
//! его на ya.ru/device в любом браузере, где уже вошёл в Яндекс, приложение получает
//! токен. Пароль в приложение не вводится.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::config::SavedToken;
use crate::error::short;
use crate::http::{OAUTH_BASE, OAUTH_CLIENT_ID, OAUTH_CLIENT_SECRET, agent};
use crate::{Error, Result};

/// Права токена: слушать, читать и менять коллекцию (лайки).
const SCOPE: &str = "music:content music:read music:write";

/// Код входа, выданный Яндексом.
#[derive(Debug, Clone)]
pub struct DeviceCode {
    /// Внутренний код, по нему спрашиваем сервер, ввёл ли пользователь код.
    pub device_code: String,
    /// Код, который пользователь вводит на странице.
    pub user_code: String,
    /// Куда идти вводить код (обычно https://ya.ru/device).
    pub verification_url: String,
    /// Как часто можно спрашивать сервер.
    pub interval: Duration,
    /// Сколько живёт код.
    pub expires_in: Duration,
}

/// Ответ на вопрос «ввёл ли пользователь код».
#[derive(Debug, Clone)]
pub enum Poll {
    /// Пользователь ещё не ввёл код.
    Pending,
    /// Сервер просит спрашивать реже: добавить к интервалу 5 секунд (RFC 8628).
    SlowDown,
    Done(SavedToken),
    /// Код истёк или вход отклонён: нужен новый код.
    Failed(String),
}

/// Попросить у Яндекса код для входа.
pub fn request_code() -> Result<DeviceCode> {
    let v = post(
        "/device/code",
        &[
            ("client_id", OAUTH_CLIENT_ID),
            ("device_id", crate::config::device_id()),
            // Это имя Яндекс показывает при вводе кода и в списке устройств аккаунта.
            ("device_name", crate::APP_NAME),
            ("scope", SCOPE),
        ],
    )?;
    let secs = |k: &str| v.get(k).and_then(Value::as_u64);
    let (Some(device_code), Some(user_code)) =
        (str_field(&v, "device_code"), str_field(&v, "user_code"))
    else {
        return Err(Error::server(
            str_field(&v, "error_description")
                .unwrap_or_else(|| "Яндекс не выдал код входа".into()),
        ));
    };
    Ok(DeviceCode {
        device_code,
        user_code,
        verification_url: str_field(&v, "verification_url")
            .unwrap_or_else(|| "https://ya.ru/device".into()),
        interval: Duration::from_secs(secs("interval").unwrap_or(5).max(1)),
        expires_in: Duration::from_secs(secs("expires_in").unwrap_or(300)),
    })
}

/// Спросить, ввёл ли пользователь код. Звать не чаще, чем раз в `DeviceCode::interval`.
pub fn poll(code: &DeviceCode) -> Poll {
    let v = match post(
        "/token",
        &[
            ("grant_type", "device_code"),
            ("code", &code.device_code),
            ("client_id", OAUTH_CLIENT_ID),
            ("client_secret", OAUTH_CLIENT_SECRET),
        ],
    ) {
        Ok(v) => v,
        // Сеть мигнула: спросим ещё раз на следующем шаге.
        Err(_) => return Poll::Pending,
    };
    if let Some(t) = token_from(&v) {
        return Poll::Done(t);
    }
    match v.get("error").and_then(Value::as_str) {
        Some("authorization_pending") => Poll::Pending,
        Some("slow_down") => Poll::SlowDown,
        _ => Poll::Failed(
            str_field(&v, "error_description").unwrap_or_else(|| "вход не удался".into()),
        ),
    }
}

/// Продлить вход по refresh-токену.
pub fn refresh(refresh_token: &str) -> Result<SavedToken> {
    let v = post(
        "/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", OAUTH_CLIENT_ID),
            ("client_secret", OAUTH_CLIENT_SECRET),
        ],
    )?;
    token_from(&v).ok_or_else(|| {
        Error::auth(
            str_field(&v, "error_description").unwrap_or_else(|| "не удалось продлить вход".into()),
        )
    })
}

/// Сейчас, секунды Unix: в них сохраняется срок токена.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// POST формы на сервер входа. Ошибки OAuth приходят JSON с кодом 4xx: разбираем и их.
fn post(path: &str, form: &[(&str, &str)]) -> Result<Value> {
    let mut resp = agent()
        .post(format!("{OAUTH_BASE}{path}"))
        .send_form(form.iter().copied())?;
    let text = resp.body_mut().read_to_string()?;
    serde_json::from_str(&text).map_err(|_| Error::server(format!("ответ OAuth: {}", short(&text))))
}

fn token_from(v: &Value) -> Option<SavedToken> {
    let now = unix_now();
    Some(SavedToken {
        access: str_field(v, "access_token")?,
        refresh: str_field(v, "refresh_token"),
        expires_at: v.get("expires_in").and_then(Value::as_u64).map(|s| now + s),
    })
}

fn str_field(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(String::from)
}
