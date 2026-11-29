//! Ядро minip.
//!
//! Здесь живёт всё, что не зависит от GUI: вход, API Яндекс Музыки, «Моя волна»,
//! воспроизведение, визуализатор, цвета из обложки, настройки, системные
//! медиакнопки.
//! Интерфейс (`crates/ui`, на gpui) только показывает состояние ядра
//! и передаёт ему действия пользователя, поэтому сюда нельзя тянуть типы GUI.
//!
//! Все сетевые вызовы блокирующие: GUI запускает их в своём фоновом потоке или
//! исполнителе. Так ядро не привязано ни к tokio, ни к исполнителю gpui.

pub mod api;
pub mod audio;
pub mod auth;
pub mod brand;
pub mod color;
pub mod config;
pub mod controller;
pub mod cover;
mod error;
pub mod hotkey;
mod http;
pub mod lyrics;
pub mod media;
pub mod model;
pub mod single;
#[cfg(test)]
mod testing;
#[cfg(any(windows, target_os = "macos"))]
pub mod tray;
pub mod visual;

pub use error::{Error, ErrorKind, Result};

/// Имя приложения: в заголовках, путях настроек и в списке устройств Яндекса.
pub const APP_NAME: &str = "minip";
