//! Заглушки для систем, кроме Windows и macOS: крейт на них собирается, но окно
//! не показывается (`raw` — None).

use std::ffi::c_void;

use gpui_kit::Window;

pub fn handle(_: &Window) -> Option<*mut c_void> {
    None
}

pub fn style(_: &Window) {}

pub fn hide(_: &Window) {}

#[derive(Clone, Copy)]
pub struct Raw;

pub fn raw(_: &Window) -> Option<Raw> {
    None
}

impl Raw {
    pub fn show(self, _activate: bool) {}
}

pub fn position(_: &Window) -> Option<[i32; 2]> {
    None
}

pub fn place(_: &Window, _: [i32; 2]) -> bool {
    false
}
