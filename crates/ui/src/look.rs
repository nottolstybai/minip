//! Цвета и размеры карточки. Цвета берутся из обложки текущего трека.

use gpui_kit::{Global, Rgba};
use minip_core::color::mix_hsl;
use minip_core::cover::Palette;

/// Размер карточки: он не меняется.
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

pub const TEXT: Rgba = Rgba {
    r: 0.933,
    g: 0.929,
    b: 0.918,
    a: 1.0,
};
/// Второстепенный текст.
pub const DIM: Rgba = Rgba { a: 0.62, ..TEXT };
/// Тонкая линия-разделитель и пустая обложка.
pub const REST: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.06,
};
/// Текст ошибки.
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
/// Подложка подсказки: плотная, под ней точки визуализатора.
pub const TOAST: Rgba = Rgba {
    r: 0.039,
    g: 0.039,
    b: 0.047,
    a: 0.78,
};

/// Сколько длится смена цветов между треками, секунды.
pub const FADE: f32 = 0.3;

/// Цвета карточки. Текущий вид лежит в глобальном состоянии gpui: части карточки
/// читают его при отрисовке и перерисовываются, когда он меняется.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// Фон карточки: тёмный оттенок обложки.
    pub bg: Rgba,
    /// 1–3 цвета визуализатора, слева направо.
    accents: Vec<Rgba>,
    /// Точки градиента: акценты и переходы между ними по кругу оттенков.
    stops: Vec<(f32, Rgba)>,
}

impl Global for Look {}

impl Default for Look {
    /// До первой обложки: графит и тёплый янтарь.
    fn default() -> Self {
        Self::new(
            rgb8([0x18, 0x19, 0x1d]),
            vec![rgb8([0xf2, 0xc1, 0x4e]), rgb8([0xf0, 0x8a, 0x4b])],
        )
    }
}

impl Look {
    fn new(bg: Rgba, accents: Vec<Rgba>) -> Self {
        let stops = stops(&accents);
        Self { bg, accents, stops }
    }

    pub fn from_palette(p: &Palette) -> Self {
        if p.accents.is_empty() {
            return Self::default();
        }
        Self::new(
            rgb8(p.background),
            p.accents.iter().copied().map(rgb8).collect(),
        )
    }

    /// Главный акцент: значки, код входа, то, что играет.
    pub fn accent(&self) -> Rgba {
        self.accents[0]
    }

    /// Цвет градиента акцентов в точке `t` (0 — левый край, 1 — правый)
    /// с непрозрачностью `alpha`. Всё, что рисует визуализатор, красится им: точка
    /// в x получает цвет в x.
    pub fn at(&self, t: f32, alpha: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        let mut left = self.stops[0];
        for &right in &self.stops[1..] {
            if t <= right.0 {
                let k = (t - left.0) / (right.0 - left.0).max(f32::EPSILON);
                return Rgba {
                    a: alpha,
                    ..lerp(left.1, right.1, k)
                };
            }
            left = right;
        }
        Rgba { a: alpha, ..left.1 }
    }

    /// Градиент от левого края до `upto` по отрезкам между его точками: начало и конец
    /// отрезка (0..1) и цвета на них. Так шкала трека повторяет градиент точно,
    /// а не одним переходом от первого цвета к последнему.
    pub fn segments(
        &self,
        upto: f32,
        alpha: f32,
    ) -> impl Iterator<Item = (f32, f32, Rgba, Rgba)> + '_ {
        let upto = upto.clamp(0.0, 1.0);
        // Один акцент — один сплошной отрезок.
        let solid = (self.stops.len() == 1).then(|| {
            let c = self.at(0.0, alpha);
            (0.0, upto, c, c)
        });
        let parts = self
            .stops
            .windows(2)
            .filter(move |w| w[0].0 < upto)
            .map(move |w| {
                let end = w[1].0.min(upto);
                (w[0].0, end, self.at(w[0].0, alpha), self.at(end, alpha))
            });
        solid.into_iter().chain(parts)
    }

    /// Промежуточный вид между `self` и `to` (t от 0 до 1): смена цветов между треками.
    pub fn mix(&self, to: &Look, t: f32) -> Look {
        let n = self.accents.len().max(to.accents.len());
        let at = |v: &[Rgba], i: usize| v[i.min(v.len() - 1)];
        let accents = (0..n)
            .map(|i| lerp(at(&self.accents, i), at(&to.accents, i), t))
            .collect();
        Self::new(lerp(self.bg, to.bg, t), accents)
    }
}

fn rgb8(c: [u8; 3]) -> Rgba {
    Rgba {
        r: f32::from(c[0]) / 255.0,
        g: f32::from(c[1]) / 255.0,
        b: f32::from(c[2]) / 255.0,
        a: 1.0,
    }
}

fn lerp(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Между соседними акцентами — две точки, смешанные в HSL: иначе градиент между
/// дополнительными цветами (жёлтый → синий) проходит через серый.
fn stops(accents: &[Rgba]) -> Vec<(f32, Rgba)> {
    let n = accents.len();
    if n == 1 {
        return vec![(0.0, accents[0])];
    }
    let rgb = |c: Rgba| [c.r, c.g, c.b];
    let mut out = Vec::with_capacity(3 * n - 2);
    for (i, pair) in accents.windows(2).enumerate() {
        let (p0, p1) = (i as f32 / (n - 1) as f32, (i + 1) as f32 / (n - 1) as f32);
        out.push((p0, pair[0]));
        for k in 1..3 {
            let t = k as f32 / 3.0;
            let [r, g, b] = mix_hsl(rgb(pair[0]), rgb(pair[1]), t);
            out.push((p0 + (p1 - p0) * t, Rgba { r, g, b, a: 1.0 }));
        }
    }
    out.push((1.0, accents[n - 1]));
    out
}

/// Плавный ход от 0 до 1: смена цветов разгоняется и тормозит.
pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    // Не `use super::*`: вместе с gpui оттуда пришёл бы его макрос `test`.
    use super::{Look, lerp, rgb8, smoothstep};
    use minip_core::cover::Palette;

    fn close(a: gpui_kit::Rgba, b: gpui_kit::Rgba) -> bool {
        (a.r - b.r).abs() < 1e-3 && (a.g - b.g).abs() < 1e-3 && (a.b - b.b).abs() < 1e-3
    }

    #[test]
    fn the_gradient_starts_and_ends_at_the_accents() {
        let look = Look::from_palette(&Palette {
            accents: vec![[255, 0, 0], [0, 255, 0], [0, 0, 255]],
            background: [10, 10, 10],
        });
        assert!(close(look.at(0.0, 1.0), rgb8([255, 0, 0])));
        assert!(close(look.at(0.5, 1.0), rgb8([0, 255, 0])));
        assert!(close(look.at(1.0, 1.0), rgb8([0, 0, 255])));
        assert!(
            close(look.at(7.0, 1.0), rgb8([0, 0, 255])),
            "за краем — крайний цвет"
        );
        assert_eq!(look.at(0.3, 0.25).a, 0.25);
    }

    #[test]
    fn one_accent_colours_everything_the_same() {
        let look = Look::from_palette(&Palette {
            accents: vec![[200, 100, 50]],
            background: [0, 0, 0],
        });
        assert!(close(look.at(0.0, 1.0), look.at(1.0, 1.0)));
        assert!(close(look.accent(), rgb8([200, 100, 50])));
    }

    #[test]
    fn a_cover_without_accents_keeps_the_default_look() {
        let look = Look::from_palette(&Palette {
            accents: vec![],
            background: [1, 2, 3],
        });
        assert_eq!(look, Look::default());
    }

    #[test]
    fn mixing_goes_from_one_look_to_the_other() {
        let a = Look::default();
        let b = Look::from_palette(&Palette {
            accents: vec![[0, 0, 255]],
            background: [50, 0, 0],
        });
        assert_eq!(a.mix(&b, 0.0), a);
        let end = a.mix(&b, 1.0);
        assert!(close(end.bg, b.bg) && close(end.at(0.0, 1.0), b.accent()));
        let half = a.mix(&b, 0.5);
        assert!(close(half.bg, lerp(a.bg, b.bg, 0.5)));
    }

    #[test]
    fn the_fade_eases_in_and_out() {
        assert_eq!(smoothstep(0.0), 0.0);
        assert_eq!(smoothstep(1.0), 1.0);
        assert_eq!(smoothstep(0.5), 0.5);
        assert!(smoothstep(0.1) < 0.1 && smoothstep(0.9) > 0.9);
        assert_eq!(smoothstep(3.0), 1.0);
    }
}
