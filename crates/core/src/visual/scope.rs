//! Осциллограф: сама звуковая волна, линией в цветах обложки.

use super::{Analysis, Effect, Scene};

/// Толщина оси — ровной линии посередине: она видна и в тишине, а под живой волной
/// остаётся осью.
const AXIS: f32 = 2.0;
/// Непрозрачность оси; на паузе с ней же рисуется застывшая волна.
const DIM: f32 = 0.35;
/// Толщина линии волны: как у оси.
const WIDTH: f32 = 2.0;
/// Размах в громкостях (RMS): у синусоиды линия доходит до 80% высоты, у музыки
/// обычно до двух третей. Пики громче поджимаются к краю плавно (tanh), а не
/// обрезаются по нему.
const GAIN: f32 = 0.8;
/// Тише этой громкости волна не растягивается: тихое вступление и выглядит тихим,
/// а не раздутым шумом.
const QUIET: f32 = 0.05;
/// На последних пикселях размаха линия растворяется в оси: затихшая волна
/// не гаснет рывком из яркой в тусклую.
const FADE_PX: f32 = 2.0;

pub(crate) struct Scope;

impl Effect for Scope {
    fn draw(&self, a: &Analysis, w: f32, h: f32, frozen: bool, out: &mut Scene) {
        let mid = h / 2.0;
        out.fill(DIM)
            .rect(0.0, mid - AXIS / 2.0, w, AXIS, AXIS / 2.0);

        let wave = a.wave();
        // Размах по громкости: волна заполняет высоту, но за край не выходит —
        // tanh меньше единицы, а линия отступает от края на полтолщины.
        let reach = mid - WIDTH / 2.0;
        let gain = GAIN / a.level().max(QUIET);
        let y = |v: f32| mid - reach * (v * gain).tanh();
        let swing = reach * (wave.iter().fold(0.0f32, |m, v| m.max(v.abs())) * gain).tanh();
        let alpha = (if frozen { DIM } else { 1.0 }) * (swing / FADE_PX).min(1.0);
        if wave.len() < 2 || alpha <= 0.0 {
            return;
        }
        // Концы линии скруглены: отступаем на полтолщины, чтобы не вылезти за холст.
        let (x0, x1) = (WIDTH / 2.0, w - WIDTH / 2.0);
        let step = (x1 - x0) / (wave.len() - 1) as f32;
        out.stroke(alpha, WIDTH).line(
            wave.iter()
                .enumerate()
                .map(|(i, &v)| [x0 + i as f32 * step, y(v)]),
        );
    }
}
