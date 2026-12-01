//! macOS: всё через NSWindow окна gpui. Окно `PopUp` у gpui — панель, которая
//! не делает плеер активной программой: клавиатура у карточки, а меню остаётся
//! у программы, в которой работали.

use std::ffi::c_void;

use gpui_kit::Window;
use objc2::MainThreadOnly as _;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSScreen, NSView, NSWindow};
use objc2_foundation::{NSArray, NSPoint, NSRect};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Насколько ниже верхней кромки окна должен быть экран: за кромку окно тащат.
const GRIP: f64 = 16.0;

fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    // У Window есть и свой window_handle() — дескриптор gpui; нужен системный.
    let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    // SAFETY: gpui отдаёт живой NSView своего окна.
    unsafe { h.ns_view.cast::<NSView>().as_ref() }.window()
}

/// Медиапанели macOS окно не нужно.
pub fn handle(_: &Window) -> Option<*mut c_void> {
    None
}

/// Окно без заголовка у gpui — всё же панель с заголовком, прозрачным: без этого
/// в углу видны серые кнопки окна.
pub fn style(window: &Window) {
    window.set_native_titlebar_visibility(false);
}

/// Спрятать, не закрывая: окно и видеокарта остаются, показ мгновенный.
pub fn hide(window: &Window) {
    let Some(w) = ns_window(window) else { return };
    w.orderOut(None);
    // Плеер бывает и активной программой (второй запуск из Finder): тогда фокус
    // вернётся прежней, только если спрятать программу. Иначе нажатия уходят
    // в программу без окон.
    let app = NSApplication::sharedApplication(w.mtm());
    if app.isActive() {
        app.hide(None);
    }
}

/// Окно, которое показывают из отдельной задачи, как и на Windows (`Card::reveal`).
pub struct Raw(Retained<NSWindow>);

pub fn raw(window: &Window) -> Option<Raw> {
    ns_window(window).map(Raw)
}

impl Raw {
    /// Показать; `activate: false` — не отдавая окну фокус.
    pub fn show(self, activate: bool) {
        // После `hide` программа могла остаться спрятанной: вернуть, не делая активной.
        NSApplication::sharedApplication(self.0.mtm()).unhideWithoutActivation();
        if activate {
            self.0.makeKeyAndOrderFront(None);
        } else {
            self.0.orderFrontRegardless();
        }
    }
}

/// Левый верхний угол окна в точках от левого верхнего угла главного экрана, ось y
/// вниз. У AppKit начало — левый нижний угол, ось y вверх.
pub fn position(window: &Window) -> Option<[i32; 2]> {
    let w = ns_window(window)?;
    let height = main_height(&NSScreen::screens(w.mtm()))?;
    let f = w.frame();
    let top = height - f.origin.y - f.size.height;
    Some([f.origin.x.round() as i32, top.round() as i32])
}

/// Поставить окно левым верхним углом в `at`. Если там больше нет экрана
/// (отключили), окно остаётся, где было; тогда возвращает false.
pub fn place(window: &Window, at: [i32; 2]) -> bool {
    let Some(w) = ns_window(window) else {
        return false;
    };
    let screens = NSScreen::screens(w.mtm());
    let Some(height) = main_height(&screens) else {
        return false;
    };
    let corner = NSPoint::new(f64::from(at[0]), height - f64::from(at[1]));
    let grip = NSPoint::new(corner.x + w.frame().size.width / 2.0, corner.y - GRIP);
    let reachable = screens.iter().any(|s| contains(s.frame(), grip));
    if reachable {
        w.setFrameTopLeftPoint(corner);
    }
    reachable
}

/// Высота главного экрана (того, что с меню): от его верха отсчитывается место окна.
fn main_height(screens: &NSArray<NSScreen>) -> Option<f64> {
    screens.firstObject().map(|s| s.frame().size.height)
}

fn contains(r: NSRect, p: NSPoint) -> bool {
    (r.origin.x..r.origin.x + r.size.width).contains(&p.x)
        && (r.origin.y..r.origin.y + r.size.height).contains(&p.y)
}
