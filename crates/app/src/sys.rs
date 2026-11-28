//! То, чего нет в iced и что делается вызовами системы.

use iced::{Task, window};

/// Радиус панели. На Windows углы скругляет система, своих скруглений не нужно.
pub const RADIUS: f32 = if cfg!(windows) { 0.0 } else { 12.0 };

/// Донастроить окно после открытия.
pub fn style_window<T: Send + 'static>(id: window::Id) -> Task<T> {
    window::run(id, |w| platform::style(w)).discard()
}

/// Где окно сейчас, для запоминания. None — окно свёрнуто или место не узнать.
pub fn position(id: window::Id) -> Task<Option<[i32; 2]>> {
    platform::position(id)
}

/// Дескриптор окна для системных медиакнопок (нужен только на Windows). Число, а не
/// указатель: указатель нельзя передать в задаче между потоками.
pub fn handle(id: window::Id) -> Task<Option<usize>> {
    platform::handle(id)
}

/// Поставить окно на запомненное место, если оно ещё на каком-нибудь мониторе.
pub fn place<T: Send + 'static>(id: window::Id, at: [i32; 2]) -> Task<T> {
    platform::place(id, at)
}

/// На Windows координаты физические (пиксели экрана): логические зависят от масштаба
/// монитора, и при разных масштабах winit пересчитывает их не тем коэффициентом.
#[cfg(windows)]
mod platform {
    use iced::{Task, window};
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, IsIconic, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };

    fn hwnd(w: &dyn window::Window) -> Option<HWND> {
        match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    fn rect(h: HWND) -> Option<RECT> {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: h — живое окно этого процесса, r — наш буфер.
        (unsafe { GetWindowRect(h, &mut r) } != 0).then_some(r)
    }

    pub fn style(w: &dyn window::Window) {
        let Some(h) = hwnd(w) else { return };
        // Windows 11 рисует вокруг окна светлую рамку в 1 пиксель: на тёмной панели
        // она видна белыми точками в углах. Убираем её (на Windows 10 вызов не сработает).
        let none = DWMWA_COLOR_NONE;
        // SAFETY: h — живое окно, указатель на u32 и его размер.
        unsafe {
            DwmSetWindowAttribute(
                h,
                DWMWA_BORDER_COLOR as u32,
                (&raw const none).cast(),
                size_of::<u32>() as u32,
            );
        }
    }

    pub fn handle(id: window::Id) -> Task<Option<usize>> {
        window::run(id, |w| hwnd(w).map(|h| h as usize))
    }

    pub fn position(id: window::Id) -> Task<Option<[i32; 2]>> {
        window::run(id, |w| {
            let h = hwnd(w)?;
            // У свёрнутого окна координаты (-32000, -32000): такое место не запоминаем.
            // SAFETY: h — живое окно этого процесса.
            if unsafe { IsIconic(h) } != 0 {
                return None;
            }
            rect(h).map(|r| [r.left, r.top])
        })
    }

    pub fn place<T: Send + 'static>(id: window::Id, [x, y]: [i32; 2]) -> Task<T> {
        window::run(id, move |w| {
            let Some(h) = hwnd(w) else { return };
            let Some(r) = rect(h) else { return };
            let target = RECT {
                left: x,
                top: y,
                right: x + (r.right - r.left),
                bottom: y + (r.bottom - r.top),
            };
            // Монитор, на котором окно было, могли отключить: тогда остаёмся вверху по центру.
            // SAFETY: обычные вызовы с нашими структурами и живым окном.
            unsafe {
                if !MonitorFromRect(&target, MONITOR_DEFAULTTONULL).is_null() {
                    SetWindowPos(
                        h,
                        std::ptr::null_mut(),
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        })
        .discard()
    }
}

/// На macOS координаты в точках (они не зависят от масштаба экрана).
#[cfg(not(windows))]
mod platform {
    use iced::{Point, Task, window};

    pub fn style(_: &dyn window::Window) {}

    pub fn handle(_: window::Id) -> Task<Option<usize>> {
        Task::done(None)
    }

    pub fn position(id: window::Id) -> Task<Option<[i32; 2]>> {
        window::position(id).map(|p| p.map(|p| [p.x as i32, p.y as i32]))
    }

    pub fn place<T: Send + 'static>(id: window::Id, [x, y]: [i32; 2]) -> Task<T> {
        window::move_to(id, Point::new(x as f32, y as f32))
    }
}
