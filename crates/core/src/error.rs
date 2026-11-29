//! Ошибка ядра: вид (по нему решают, что делать) и текст для человека.

use std::fmt;

/// Что пошло не так: по этому интерфейс решает, что делать (войти заново, повторить…).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Токен не подошёл или истёк: нужен вход заново.
    Auth,
    /// Нет сети, таймаут, оборвалось соединение: можно повторить.
    Network,
    /// Сервер ответил ошибкой или не тем, что ждали.
    Server,
    /// Звук: устройство, декодер, перемотка.
    Audio,
    /// Всё остальное: файлы, потоки.
    Other,
}

/// Ошибка ядра. Текст для человека, его можно показать прямо в интерфейсе.
#[derive(Debug, Clone)]
pub struct Error {
    pub kind: ErrorKind,
    msg: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(kind: ErrorKind, msg: impl Into<String>) -> Self {
        Self {
            kind,
            msg: msg.into(),
        }
    }

    pub fn auth(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Auth, msg)
    }

    pub fn server(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Server, msg)
    }

    pub fn audio(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Audio, msg)
    }

    pub fn other(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Other, msg)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for Error {}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Self::new(ErrorKind::Network, format!("сеть: {e}"))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::other(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::server(format!("ответ сервера: {e}"))
    }
}

/// Начало длинного ответа сервера (200 символов) для текста ошибки.
pub(crate) fn short(s: &str) -> String {
    s.chars().take(200).collect()
}
