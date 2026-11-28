//! Внешний вид: шрифт и цвета. Цвета берутся из обложки текущего трека.

use iced::{Color, Font, font};
use yminip_core::cover::Palette;

/// Onest: гротеск, нарисованный в первую очередь под кириллицу.
pub const FONT: Font = Font::with_name("Onest");
pub const MEDIUM: Font = Font {
    weight: font::Weight::Medium,
    ..FONT
};

#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// Фон панели: тёмный оттенок обложки.
    pub bg: Color,
    /// Подсветка строки или кнопки под курсором.
    pub hover: Color,
    pub text: Color,
    /// Второстепенный текст.
    pub dim: Color,
    /// 1–3 цвета визуализатора, слева направо.
    pub accents: Vec<Color>,
}

impl Default for Look {
    /// До первой обложки: графит и тёплый янтарь.
    fn default() -> Self {
        Self::new(
            Color::from_rgb8(0x18, 0x19, 0x1d),
            vec![
                Color::from_rgb8(0xf2, 0xc1, 0x4e),
                Color::from_rgb8(0xf0, 0x8a, 0x4b),
            ],
        )
    }
}

impl Look {
    fn new(bg: Color, accents: Vec<Color>) -> Self {
        let text = Color::from_rgb8(0xee, 0xed, 0xea);
        Self {
            bg,
            hover: Color::from_rgba(1.0, 1.0, 1.0, 0.07),
            text,
            dim: Color { a: 0.56, ..text },
            accents,
        }
    }

    pub fn from_palette(p: &Palette) -> Self {
        let rgb = |c: &[u8; 3]| Color::from_rgb8(c[0], c[1], c[2]);
        Self::new(rgb(&p.background), p.accents.iter().map(rgb).collect())
    }

    pub fn accent(&self) -> Color {
        self.accents[0]
    }
}
