//! Windows: всё через HWND окна gpui.

use std::ffi::c_void;

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos, ShowWindow,
};

fn hwnd(window: &Window) -> Option<HWND> {
    // У Window есть и свой window_handle() — дескриптор gpui; нужен системный.
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}

/// Окно для медиапанели системы: ей нужен HWND.
pub fn handle(window: &Window) -> Option<*mut c_void> {
    hwnd(window)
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

/// Спрятать, не закрывая: окно и видеокарта остаются, показ мгновенный.
pub fn hide(window: &Window) {
    if let Some(h) = hwnd(window) {
        // SAFETY: h — живое окно этого процесса.
        unsafe { ShowWindow(h, SW_HIDE) };
    }
}

/// Окно без ссылки на gpui: его можно показать вне обработчика gpui.
///
/// Показ шлёт окну WM_SHOWWINDOW сразу, и gpui прямо в нём рисует кадр. Если
/// показать окно изнутри обработчика gpui, кадр не может достучаться до приложения
/// (оно занято этим обработчиком) и выбрасывает отложенные обратные вызовы кадра:
/// визуализатор встаёт навсегда. Поэтому показ — из отдельной задачи, через `Raw`.
#[derive(Clone, Copy)]
pub struct Raw(isize);

pub fn raw(window: &Window) -> Option<Raw> {
    hwnd(window).map(|h| Raw(h as isize))
}

impl Raw {
    /// Показать; `activate: false` — не отдавая окну фокус.
    pub fn show(self, activate: bool) {
        let how = if activate { SW_SHOW } else { SW_SHOWNOACTIVATE };
        // SAFETY: окно этого процесса; если его уже нет, ShowWindow просто вернёт 0.
        unsafe { ShowWindow(self.0 as HWND, how) };
    }
}

fn rect(h: HWND) -> Option<RECT> {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: h — живое окно этого процесса, r — наша структура.
    (unsafe { GetWindowRect(h, &raw mut r) } != 0).then_some(r)
}

/// Левый верхний угол окна в физических пикселях экрана: так место не зависит
/// от масштаба монитора, на который окно потом вернётся.
pub fn position(window: &Window) -> Option<[i32; 2]> {
    let h = hwnd(window)?;
    // Свёрнутое окно Windows держит в (-32000, -32000): это не место.
    // SAFETY: h — живое окно этого процесса.
    if unsafe { IsIconic(h) } != 0 {
        return None;
    }
    rect(h).map(|r| [r.left, r.top])
}

/// Поставить окно левым верхним углом в `at`. Если там больше нет монитора
/// (отключили), окно остаётся, где было; тогда возвращает false.
pub fn place(window: &Window, at: [i32; 2]) -> bool {
    let Some(h) = hwnd(window) else { return false };
    let Some(now) = rect(h) else { return false };
    let target = RECT {
        left: at[0],
        top: at[1],
        right: at[0] + (now.right - now.left),
        bottom: at[1] + (now.bottom - now.top),
    };
    // SAFETY: target — наша структура; h — живое окно этого процесса.
    unsafe {
        if MonitorFromRect(&raw const target, MONITOR_DEFAULTTONULL).is_null() {
            return false;
        }
        SetWindowPos(
            h,
            std::ptr::null_mut(),
            at[0],
            at[1],
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        ) != 0
    }
}
