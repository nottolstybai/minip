//! Цвета и размеры карточки.

use gpui_kit::Rgba;

pub const WIDTH: f32 = 440.0;
pub const HEIGHT: f32 = 300.0;
/// Высота строки ввода внизу карточки.
pub const LINE: f32 = 48.0;

pub const FONT: &str = "Onest";

/// Фон, пока нет обложки: графит.
pub const BG: Rgba = Rgba {
    r: 0.094,
    g: 0.098,
    b: 0.114,
    a: 1.0,
};
pub const TEXT: Rgba = Rgba {
    r: 0.933,
    g: 0.929,
    b: 0.918,
    a: 1.0,
};
/// Второстепенный текст.
pub const DIM: Rgba = Rgba { a: 0.62, ..TEXT };
/// Тонкая линия-разделитель.
pub const REST: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.06,
};
pub const ERROR: Rgba = Rgba {
    r: 1.0,
    g: 0.54,
    b: 0.48,
    a: 1.0,
};
