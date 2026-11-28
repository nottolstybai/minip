//! То, чего нет в gpui: спрятать и показать окно, не закрывая его, и донастроить
//! рамку Windows 11.

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindow};

fn hwnd(window: &Window) -> Option<HWND> {
    // У Window есть и свой window_handle() — дескриптор gpui; нужен системный.
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}

/// Скруглённые углы и без светлой рамки в 1 пиксель (на Windows 10 вызовы не сработают).
pub fn style(window: &Window) {
    let Some(h) = hwnd(window) else { return };
    let round = DWMWCP_ROUND;
    let none = DWMWA_COLOR_NONE;
    // SAFETY: h — живое окно этого процесса, указатели на наши значения и их размеры.
    unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
        DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR as u32,
            (&raw const none).cast(),
            size_of::<u32>() as u32,
        );
    }
}

pub fn hide(window: &Window) {
    if let Some(h) = hwnd(window) {
        // SAFETY: h — живое окно этого процесса.
        unsafe { ShowWindow(h, SW_HIDE) };
    }
}

pub fn show(window: &Window) {
    if let Some(h) = hwnd(window) {
        // SAFETY: h — живое окно этого процесса.
        unsafe { ShowWindow(h, SW_SHOW) };
    }
}
