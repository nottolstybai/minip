//! То, чего нет в iced и что делается вызовами системы.

use iced::{Task, window};

/// Донастроить окно после открытия. Панель рисуется прямоугольной: углы скругляет
/// система (Windows 11) или слой окна (macOS).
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

/// Окно спрятали: вернуть фокус той программе, что была до плеера. Windows делает
/// это сама, macOS — нет.
pub fn release_focus<T: Send + 'static>(id: window::Id) -> Task<T> {
    platform::release_focus(id)
}

/// Перед показом окна: сделать плеер активной программой (на macOS — вернуть
/// спрятанную программу, иначе окно не появится).
pub fn take_focus<T: Send + 'static>(id: window::Id) -> Task<T> {
    platform::take_focus(id)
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

    pub fn release_focus<T: Send + 'static>(_: window::Id) -> Task<T> {
        Task::none()
    }

    pub fn take_focus<T: Send + 'static>(_: window::Id) -> Task<T> {
        Task::none()
    }
}

/// На macOS координаты в точках (они не зависят от масштаба экрана).
#[cfg(target_os = "macos")]
mod platform {
    use iced::{Point, Task, window};
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, Message as _};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSScreen, NSView, NSWindowCollectionBehavior,
    };
    use raw_window_handle::RawWindowHandle;

    /// Радиус углов окна.
    const RADIUS: f64 = 12.0;

    /// Вид окна. Задачи `window::run` выполняются в главном потоке, там же живёт AppKit.
    fn view(w: &dyn window::Window) -> Option<Retained<NSView>> {
        let RawWindowHandle::AppKit(h) = w.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: winit отдаёт живой NSView своего окна; он жив, пока живо окно.
        Some(unsafe { h.ns_view.cast::<NSView>().as_ref() }.retain())
    }

    pub fn style(w: &dyn window::Window) {
        let (Some(mtm), Some(view)) = (MainThreadMarker::new(), view(w)) else {
            return;
        };
        // Как skip_taskbar на Windows: ни значка в Dock, ни места в ⌘Tab — плеер живёт
        // в строке меню. Из .app с LSUIElement это уже так, а голый бинарь winit
        // делает обычной программой.
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        // Скругляет углы слой окна, а не мы. tiny-skia на macOS выводит картинку
        // без альфы (softbuffer), и прозрачные углы панели вышли бы чёрными.
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setCornerRadius(RADIUS);
            layer.setMasksToBounds(true);
        }
        if let Some(window) = view.window() {
            // Окно показывается на том рабочем столе, где сейчас человек, и поверх
            // программ во весь экран, а не перебрасывает его туда, где открылось.
            window.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            // Тень — по скруглённым краям, а не по прямоугольнику.
            window.invalidateShadow();
        }
    }

    pub fn handle(_: window::Id) -> Task<Option<usize>> {
        Task::done(None)
    }

    pub fn position(id: window::Id) -> Task<Option<[i32; 2]>> {
        window::position(id).map(|p| p.map(|p| [p.x as i32, p.y as i32]))
    }

    pub fn place<T: Send + 'static>(id: window::Id, [x, y]: [i32; 2]) -> Task<T> {
        // Монитор, на котором окно было, могли отключить: тогда остаёмся вверху по центру.
        window::run(id, move |_| on_screen(x, y)).then(move |visible| {
            if visible {
                window::move_to(id, Point::new(x as f32, y as f32))
            } else {
                Task::none()
            }
        })
    }

    /// Окажется ли на каком-нибудь экране верх окна с левым верхним углом в (x, y).
    /// Координаты winit — от левого верхнего угла главного экрана, ось y вниз;
    /// у AppKit — от левого нижнего, ось y вверх.
    fn on_screen(x: i32, y: i32) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return true;
        };
        let screens = NSScreen::screens(mtm);
        // Первый экран — с меню, от него и отсчитывают координаты.
        let Some(main) = screens.firstObject() else {
            return true;
        };
        let top = main.frame().size.height;
        // Середина верхней кромки: за неё окно и вытаскивают обратно.
        let (px, py) = (
            f64::from(x) + f64::from(crate::app::WIDTH) / 2.0,
            f64::from(y) + 16.0,
        );
        screens.iter().any(|s| {
            let f = s.frame();
            let (left, bottom) = (f.origin.x, top - f.origin.y);
            (left..left + f.size.width).contains(&px)
                && (bottom - f.size.height..bottom).contains(&py)
        })
    }

    /// Окно уже спрятано: вернуть фокус программе, из которой плеер вызвали. Без этого
    /// активной остаётся программа без окон, и нажатия клавиш уходят в никуда. Если
    /// окно спряталось оттого, что человек сам ушёл в другую программу, отдавать нечего.
    pub fn release_focus<T: Send + 'static>(id: window::Id) -> Task<T> {
        window::run(id, |_| {
            if let Some(mtm) = MainThreadMarker::new() {
                let app = NSApplication::sharedApplication(mtm);
                if app.isActive() {
                    app.hide(None);
                }
            }
        })
        .discard()
    }

    /// Перед показом: спрятанную программу надо вернуть и сделать активной, иначе
    /// её окно не появится.
    pub fn take_focus<T: Send + 'static>(id: window::Id) -> Task<T> {
        window::run(id, |w| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let app = NSApplication::sharedApplication(mtm);
            app.unhideWithoutActivation();
            // Замена из macOS 14 (activate) не выводит программу вперёд, если человек
            // сейчас работает в другой, — а сюда приходят как раз по его сочетанию.
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            if let Some(window) = view(w).and_then(|v| v.window()) {
                window.invalidateShadow();
            }
        })
        .discard()
    }
}
