//! Внешний вид: шрифт, размеры текста и цвета. Цвета берутся из обложки текущего трека.

use iced::{Color, Font, font};
use yminip_core::color::mix_hsl;
use yminip_core::cover::Palette;

/// Onest: гротеск, нарисованный в первую очередь под кириллицу.
pub const FONT: Font = Font::with_name("Onest");
pub const MEDIUM: Font = Font {
    weight: font::Weight::Medium,
    ..FONT
};

/// Три размера текста и один крупный — для кода входа.
pub mod size {
    /// Название трека, заголовок, поле поиска.
    pub const TITLE: f32 = 15.0;
    /// Исполнитель, строки списка, подсказки, кнопки.
    pub const BODY: f32 = 13.0;
    /// Время, длительность, ошибки.
    pub const SMALL: f32 = 12.0;
    pub const CODE: f32 = 30.0;
}

/// Подложки поверх фона панели: кнопка в покое, под курсором, выбранная строка.
pub const REST: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.06);
pub const HOVER: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.07);
pub const SELECTED: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.10);
pub const ERROR: Color = Color::from_rgb(1.0, 0.54, 0.48);
const TEXT: Color = Color::from_rgb(0.933, 0.929, 0.918);

#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// Фон панели: тёмный оттенок обложки.
    pub bg: Color,
    pub text: Color,
    /// Второстепенный текст.
    pub dim: Color,
    /// 1–3 цвета визуализатора, слева направо.
    pub accents: Vec<Color>,
    /// Точки градиента визуализатора: акценты и переходы между ними по кругу оттенков.
    pub stops: Vec<(f32, Color)>,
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
        let stops = stops(&accents);
        Self {
            bg,
            text: TEXT,
            dim: Color { a: 0.62, ..TEXT },
            accents,
            stops,
        }
    }

    pub fn from_palette(p: &Palette) -> Self {
        let rgb = |c: &[u8; 3]| Color::from_rgb8(c[0], c[1], c[2]);
        Self::new(rgb(&p.background), p.accents.iter().map(rgb).collect())
    }

    pub fn accent(&self) -> Color {
        self.accents[0]
    }

    /// Промежуточный вид между `self` и `to` (t от 0 до 1): смена цветов между треками.
    pub fn mix(&self, to: &Look, t: f32) -> Look {
        let n = self.accents.len().max(to.accents.len());
        let at = |v: &[Color], i: usize| v[i.min(v.len() - 1)];
        let accents = (0..n)
            .map(|i| lerp(at(&self.accents, i), at(&to.accents, i), t))
            .collect();
        Self::new(lerp(self.bg, to.bg, t), accents)
    }
}

fn lerp(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Между соседними акцентами — две точки, смешанные в HSL: иначе градиент между
/// дополнительными цветами (жёлтый → синий) проходит через серый. Не больше 7 точек
/// (у iced предел 8).
fn stops(accents: &[Color]) -> Vec<(f32, Color)> {
    let n = accents.len();
    if n == 1 {
        return vec![(0.0, accents[0])];
    }
    let rgb = |c: Color| [c.r, c.g, c.b];
    let mut out = Vec::with_capacity(3 * n - 2);
    for (i, pair) in accents.windows(2).enumerate() {
        let (p0, p1) = (i as f32 / (n - 1) as f32, (i + 1) as f32 / (n - 1) as f32);
        out.push((p0, pair[0]));
        for k in 1..3 {
            let t = k as f32 / 3.0;
            let [r, g, b] = mix_hsl(rgb(pair[0]), rgb(pair[1]), t);
            out.push((p0 + (p1 - p0) * t, Color::from_rgb(r, g, b)));
        }
    }
    out.push((1.0, accents[n - 1]));
    out
}
