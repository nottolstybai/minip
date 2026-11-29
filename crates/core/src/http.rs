//! Общий HTTP-клиент и то, как приложение представляется серверам Яндекса.
//!
//! Всё, что может поменяться на стороне Яндекса (OAuth-приложение, ключи подписи,
//! заголовки клиента), собрано здесь: если что-то сломается, править только этот файл.

use std::sync::OnceLock;
use std::time::Duration;

use ureq::Agent;
use ureq::config::RedirectAuthHeaders;

pub const API_BASE: &str = "https://api.music.yandex.net";
pub const OAUTH_BASE: &str = "https://oauth.yandex.ru";

/// OAuth-приложение Яндекс Музыки для Android, им пользуются сторонние клиенты.
pub const OAUTH_CLIENT_ID: &str = "23cabbbdc6cd418abb4b39c32c41195d";
pub const OAUTH_CLIENT_SECRET: &str = "53bc75238f0c4d08a118e51fe9203300";

/// Соль ссылки на mp3 из download-info.
pub const MP3_SALT: &str = "XGRlBW9FXlekgbPrRHuSiA";
/// Ключ подписи запросов get-file-info и текста песни.
pub const SIGN_KEY: &str = "p93jhgh689SBReK6ghtw62";

/// Заголовок клиента для обычных методов (поиск, ссылки на аудио, коллекция).
pub const ANDROID_CLIENT: &str = "YandexMusicAndroid/24023621";
/// Заголовок клиента для сессий «Моей волны»: их сервер отдаёт десктопному клиенту.
pub const DESKTOP_CLIENT: &str = "YandexMusicDesktopAppWindows/5.126.1";

/// Домены, на которые можно слать токен (и их поддомены).
const TOKEN_DOMAINS: [&str; 2] = ["yandex.net", "yandex.ru"];

/// Буфер запроса: запросы у нас — строка адреса и пара заголовков.
const OUTPUT_BUFFER: usize = 8 * 1024;

/// Агент для API: ответы небольшие, весь запрос укладывается в 30 секунд.
pub fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        config()
            // Ответы API — JSON в десятки килобайт; хостов два-три (API, обложки, вход).
            .input_buffer_size(32 * 1024)
            .max_idle_connections(2)
            .timeout_global(Some(Duration::from_secs(30)))
            // Ответы 4xx/5xx читаем сами: в них JSON с описанием ошибки.
            .http_status_as_error(false)
            .build()
            .new_agent()
    })
}

/// Агент для скачивания аудио. Общего таймаута нет: трек качается дольше 30 секунд.
/// Таймауты на ответ сервера и на каждое чтение тела есть: без них оборванное
/// соединение (смена Wi-Fi, сон) вешает загрузку навсегда.
pub fn media_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        config()
            // Трек качается с одного хоста; одно соединение в запасе избавляет
            // следующий трек от нового рукопожатия TLS.
            .input_buffer_size(64 * 1024)
            .max_idle_connections(1)
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(15)))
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
    TOKEN_DOMAINS.iter().any(|domain| {
        host.strip_suffix(domain)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

/// Общие настройки агентов.
///
/// Буферы и запас простаивающих соединений меньше, чем у ureq по умолчанию
/// (128 КБ + 128 КБ на соединение, до десяти соединений в запасе). Простаивающее
/// соединение держит свои буферы, пока агентом не воспользуются снова, а между
/// запросами у плеера проходит целый трек: по умолчанию в памяти так лежало 2,5 МБ.
fn config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    Agent::config_builder()
        .output_buffer_size(OUTPUT_BUFFER)
        .max_idle_connections_per_host(1)
        .timeout_connect(Some(Duration::from_secs(10)))
        // Так и по умолчанию, но явно: при редиректе токен не уходит на чужой хост.
        .redirect_auth_headers(RedirectAuthHeaders::Never)
        .user_agent(format!("{}/{}", crate::APP_NAME, env!("CARGO_PKG_VERSION")))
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
        assert!(token_allowed("https://yandex.ru/"));
        assert!(!token_allowed("http://api.music.yandex.net/"));
        assert!(!token_allowed("https://evil.com/yandex.net"));
        assert!(!token_allowed("https://yandex.net.evil.com/"));
        assert!(!token_allowed("https://music.yandex.ru@evil.com/"));
        assert!(!token_allowed("https://notyandex.ru/"));
    }
}
