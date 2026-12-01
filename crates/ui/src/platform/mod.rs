//! То, чего нет в gpui: спрятать и показать окно, не закрывая его, узнать и задать
//! его место, донастроить рамку. На Windows — через HWND, на macOS — через NSWindow;
//! на остальных системах — заглушки, чтобы крейт собирался.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(any(windows, target_os = "macos")))]
mod other;
#[cfg(not(any(windows, target_os = "macos")))]
pub use other::*;
