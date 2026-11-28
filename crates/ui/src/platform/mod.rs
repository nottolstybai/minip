//! То, чего нет в gpui: спрятать и показать окно, не закрывая его, узнать и задать
//! его место, донастроить рамку. На Windows — через HWND; на остальных системах
//! пока заглушки, чтобы крейт собирался.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
pub use other::*;
