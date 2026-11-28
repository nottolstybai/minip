//! То, чего нет в iced и что делается вызовами системы.

use iced::window;

/// Радиус панели. На Windows углы скругляет система, своих скруглений не нужно.
pub const RADIUS: f32 = if cfg!(windows) { 0.0 } else { 12.0 };

/// Донастроить окно после открытия.
pub fn style_window<T: Send + 'static>(id: window::Id) -> iced::Task<T> {
    window::run(id, |w| platform::style(w)).discard()
}

#[cfg(windows)]
mod platform {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute,
    };

    pub fn style(w: &dyn iced::window::Window) {
        let Ok(handle) = w.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return;
        };
        // Windows 11 рисует вокруг окна светлую рамку в 1 пиксель: на тёмной панели
        // она видна белыми точками в углах. Убираем её (на Windows 10 вызов просто не сработает).
        let none = DWMWA_COLOR_NONE;
        unsafe {
            DwmSetWindowAttribute(
                h.hwnd.get() as _,
                DWMWA_BORDER_COLOR as u32,
                (&raw const none).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn style(_: &dyn iced::window::Window) {}
}
