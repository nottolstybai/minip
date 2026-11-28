//! Полоски спектра снизу вверх и гребёнка покоя под ними.

use super::{Analysis, Effect, Scene};

/// Зазор между полосками.
const GAP: f32 = 4.0;
/// Высота «точки покоя»: гребёнка видна, даже когда звука нет.
pub(crate) const REST: f32 = 2.0;
/// Непрозрачность гребёнки покоя и всего, что застыло на паузе.
pub(crate) const DIM: f32 = 0.35;

pub(crate) struct Bars;

impl Effect for Bars {
    fn draw(&self, a: &Analysis, w: f32, h: f32, frozen: bool, out: &mut Scene) {
        draw(a.bars(), Grow::Up, w, h, frozen, out);
    }
}

/// Откуда растут полоски.
#[derive(Clone, Copy)]
pub(crate) enum Grow {
    /// От нижнего края вверх.
    Up,
    /// От средней линии вверх и вниз поровну.
    Both,
}

/// Где стоят полоски. Шаг — целое число пикселей, а вся гребёнка по центру: края
/// полосок чёткие.
struct Comb {
    x0: f32,
    pitch: f32,
    bar_w: f32,
    radius: f32,
}

impl Comb {
    /// None — холст слишком узкий, полоски не помещаются.
    fn new(w: f32, bars: usize) -> Option<Self> {
        let n = bars as f32;
        let pitch = ((w + GAP) / n).floor();
        let bar_w = pitch - GAP;
        (bar_w >= 1.0).then(|| Self {
            x0: ((w - (n * pitch - GAP)) / 2.0).round(),
            pitch,
            bar_w,
            radius: (bar_w / 2.0).min(2.0),
        })
    }

    /// Левый край полоски `i`.
    fn x(&self, i: usize) -> f32 {
        self.x0 + i as f32 * self.pitch
    }
}

/// Высота полоски в пикселях. Степень делает силуэт контрастнее: тихое ниже,
/// громкое выше.
pub(crate) fn height(level: f32, h: f32) -> f32 {
    level.powf(1.3) * h
}

/// Гребёнка покоя, а поверх — живые полоски высотой до `h`. Каждый слой — один путь
/// и одна заливка.
pub(crate) fn draw(levels: &[f32], grow: Grow, w: f32, h: f32, frozen: bool, out: &mut Scene) {
    let Some(comb) = Comb::new(w, levels.len()) else {
        return;
    };
    let top = |height: f32| match grow {
        Grow::Up => h - height,
        Grow::Both => (h - height) / 2.0,
    };
    let mut rest = out.fill(DIM);
    for i in 0..levels.len() {
        rest.rect(comb.x(i), top(REST), comb.bar_w, REST, comb.radius);
    }
    let mut live = out.fill(if frozen { DIM } else { 1.0 });
    for (i, &v) in levels.iter().enumerate() {
        let height = height(v, h);
        if height > REST + 0.5 {
            live.rect(comb.x(i), top(height), comb.bar_w, height, comb.radius);
        }
    }
}
