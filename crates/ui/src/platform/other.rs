//! Заглушки: до macOS новый интерфейс ещё не дошёл, но собираться должен везде.

use std::ffi::c_void;

use gpui_kit::Window;

pub fn handle(_: &Window) -> Option<*mut c_void> {
    None
}

pub fn style(_: &Window) {}

pub fn hide(_: &Window) {}

pub fn show(_: &Window) {}

pub fn show_inactive(_: &Window) {}

pub fn position(_: &Window) -> Option<[i32; 2]> {
    None
}

pub fn place(_: &Window, _: [i32; 2]) -> bool {
    false
}
