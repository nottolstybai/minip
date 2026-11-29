//! Цвета и размеры карточки.

use gpui_kit::Rgba;

pub const WIDTH: f32 = 440.0;
pub const HEIGHT: f32 = 300.0;
/// Высота строки ввода внизу карточки.
pub const LINE: f32 = 48.0;
/// Визуализатор: отступ от краёв карточки, зазор до строки ввода и высота.
pub const VIZ_INSET: f32 = 16.0;
pub const VIZ_GAP: f32 = 6.0;
pub const VIZ_HEIGHT: f32 = 112.0;
/// Нижняя полоса визуализатора — шкала трека: клик по ней перематывает.
pub const SEEK_ZONE: f32 = 12.0;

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
/// Дорожка шкалы трека под заполненной частью.
pub const TRACK: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.12,
};

/// Акценты, пока нет обложки: янтарь слева, оранжевый справа.
pub const ACCENT_A: Rgba = Rgba {
    r: 0.949,
    g: 0.757,
    b: 0.306,
    a: 1.0,
};
pub const ACCENT_B: Rgba = Rgba {
    r: 0.941,
    g: 0.541,
    b: 0.294,
    a: 1.0,
};

/// Цвет градиента акцентов в точке `t` (0 — левый край, 1 — правый) с непрозрачностью
/// `alpha`. Всё, что рисует визуализатор, красится им: точка в x получает цвет в x.
pub fn accent(t: f32, alpha: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let mix = |a: f32, b: f32| a + (b - a) * t;
    Rgba {
        r: mix(ACCENT_A.r, ACCENT_B.r),
        g: mix(ACCENT_A.g, ACCENT_B.g),
        b: mix(ACCENT_A.b, ACCENT_B.b),
        a: alpha,
    }
}
