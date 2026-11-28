//! Общий HTTP-клиент и то, как приложение представляется серверам Яндекса.
//!
//! Всё, что может поменяться на стороне Яндекса (OAuth-приложение, ключи подписи,
//! заголовки клиента), собрано здесь: если что-то сломается, править только этот файл.

use std::sync::OnceLock;
use std::time::Duration;

use ureq::Agent;
use ureq::config::RedirectAuthHeaders;

/// Адрес API Музыки.
pub const API_BASE: &str = "https://api.music.yandex.net";
pub const OAUTH_BASE: &str = "https://oauth.yandex.ru";

/// OAuth-приложение Яндекс Музыки для Android, им пользуются сторонние клиенты.
pub const OAUTH_CLIENT_ID: &str = "23cabbbdc6cd418abb4b39c32c41195d";
pub const OAUTH_CLIENT_SECRET: &str = "53bc75238f0c4d08a118e51fe9203300";

/// Соль ссылки на mp3 из download-info.
pub const MP3_SALT: &str = "XGRlBW9FXlekgbPrRHuSiA";
/// Ключ подписи запроса get-file-info.
pub const SIGN_KEY: &str = "p93jhgh689SBReK6ghtw62";

/// Заголовок клиента для обычных методов (поиск, ссылки на аудио).
pub const ANDROID_CLIENT: &str = "YandexMusicAndroid/24023621";
/// Заголовок клиента для сессий «Моей волны»: их сервер отдаёт десктопному клиенту.
pub const DESKTOP_CLIENT: &str = "YandexMusicDesktopAppWindows/5.126.1";

/// Один агент на всё приложение: он держит пул соединений.
pub fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(30)))
            // Ответы 4xx/5xx читаем сами: в них JSON с описанием ошибки.
            .http_status_as_error(false)
            // Чтение тела, а не весь запрос: длинный ответ не обрывается, а мёртвое
            // соединение не висит вечно.
            .timeout_per_read(Some(Duration::from_secs(15)))
            // Так по умолчанию, но явно: при редиректе токен не уходит на чужой хост.
            .redirect_auth_headers(RedirectAuthHeaders::Never)
            .user_agent(format!("{}/{}", crate::APP_NAME, env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent()
    })
}

/// Агент для скачивания аудио: без общего таймаута (трек качается дольше 30 секунд),
/// но с таймаутом на первый ответ сервера.
pub fn media_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            // Без этого оборванное соединение (смена Wi-Fi, сон) вешает загрузку навсегда.
            .timeout_per_read(Some(Duration::from_secs(15)))
            .redirect_auth_headers(RedirectAuthHeaders::Never)
            .user_agent(format!("{}/{}", crate::APP_NAME, env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent()
    })
}

/// Токен уходит только по https и только на хосты Яндекса.
pub fn token_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.contains('@') {
        return false;
    }
    let host = host.split(':').next().unwrap_or("");
    ["yandex.net", "yandex.ru"]
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

#[cfg(test)]
mod tests {
    use super::token_allowed;

    #[test]
    fn token_only_to_yandex() {
        assert!(token_allowed("https://api.music.yandex.net/account/status"));
        assert!(token_allowed(
            "https://storage.mds.yandex.net/download-info/1"
        ));
        assert!(!token_allowed("http://api.music.yandex.net/"));
        assert!(!token_allowed("https://evil.com/yandex.net"));
        assert!(!token_allowed("https://yandex.net.evil.com/"));
        assert!(!token_allowed("https://music.yandex.ru@evil.com/"));
        assert!(!token_allowed("https://notyandex.ru/"));
    }
}
