//! Эквалайзер: светодиодная матрица. Столбики из точек, над каждым — точка пика,
//! которая медленно опадает. Читается даже в полосе из двух рядов.

use super::{Analysis, Effect, Scene};

/// Шаг сетки и радиус точки, пиксели. Точка — ровно 4 пикселя: интерфейс выравнивает
/// края фигур по пикселям экрана, и точка дробного размера выходит то уже, то шире
/// соседней. Четыре остаются целым числом и при масштабе экрана 125, 150 и 175 %.
const PITCH: f32 = 8.0;
const RADIUS: f32 = 2.0;
/// С какой скоростью опадает пик: долей высоты в секунду.
const PEAK_FALL: f32 = 0.35;
/// Пик ниже этого не рисуется: он уже лёг на нижний ряд.
const PEAK_MIN: f32 = 0.03;
/// Сколько полосок спектра идёт в один столбик.
const PER_COLUMN: usize = 2;
/// Непрозрачность негорящих точек, столбиков и пиков; на паузе горящее приглушено.
const UNLIT: f32 = 0.1;
const LIT: f32 = 1.0;
const LIT_FROZEN: f32 = 0.5;
const PEAK: f32 = 0.9;
const PEAK_FROZEN: f32 = 0.45;

#[derive(Default)]
pub(crate) struct Equalizer {
    /// Удержанный пик каждого столбика, 0..1.
    peaks: Vec<f32>,
}

impl Effect for Equalizer {
    fn update(&mut self, a: &Analysis, dt: f32) {
        let bars = a.bars();
        // Память выделяется один раз: число полосок у разбора звука не меняется.
        self.peaks.resize(columns(bars), 0.0);
        for (c, peak) in self.peaks.iter_mut().enumerate() {
            let v = level(bars, c);
            *peak = if v > *peak {
                v
            } else {
                (*peak - dt * PEAK_FALL).max(v)
            };
        }
    }

    fn draw(&self, a: &Analysis, w: f32, h: f32, frozen: bool, out: &mut Scene) {
        let bars = a.bars();
        let cols = columns(bars);
        let rows = (h / PITCH) as usize;
        if cols == 0 || rows == 0 {
            return;
        }
        let col_w = w / cols as f32;
        // Холст слишком узкий: точки налезли бы друг на друга и на края.
        if col_w < 2.0 * RADIUS {
            return;
        }
        let x = |c: usize| (c as f32 + 0.5) * col_w;
        // Ряды считаются снизу.
        let y = |row: usize| h - PITCH / 2.0 - row as f32 * PITCH;
        let lit = |c: usize| ((level(bars, c) * rows as f32).round() as usize).min(rows);

        let mut dots = out.fill(UNLIT);
        for c in 0..cols {
            for row in lit(c)..rows {
                dots.circle(x(c), y(row), RADIUS);
            }
        }
        let mut dots = out.fill(if frozen { LIT_FROZEN } else { LIT });
        for c in 0..cols {
            for row in 0..lit(c) {
                dots.circle(x(c), y(row), RADIUS);
            }
        }
        let mut dots = out.fill(if frozen { PEAK_FROZEN } else { PEAK });
        for (c, &peak) in self.peaks.iter().enumerate().take(cols) {
            if peak > PEAK_MIN {
                let row = ((peak * rows as f32).round() as usize).min(rows - 1);
                dots.circle(x(c), y(row), RADIUS);
            }
        }
    }

    fn settled(&self) -> bool {
        self.peaks.iter().all(|&p| p <= PEAK_MIN)
    }
}

/// Сколько столбиков из `bars` полосок.
fn columns(bars: &[f32]) -> usize {
    bars.len().div_ceil(PER_COLUMN)
}

/// Уровень столбика `c`: самая громкая из его полосок.
fn level(bars: &[f32], c: usize) -> f32 {
    bars.iter()
        .skip(c * PER_COLUMN)
        .take(PER_COLUMN)
        .copied()
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::heap_calls;
    use crate::visual::testing::{Rig, kicks};
    use crate::visual::{Paint, Shape};

    /// Сколько точек в каждом слое: негорящие, столбики, пики.
    fn counts(scene: &Scene) -> Vec<usize> {
        scene.layers().map(|(_, shapes)| shapes.len()).collect()
    }

    #[test]
    fn the_grid_is_full_and_columns_grow_from_the_bottom() {
        let mut rig = Rig::new();
        let mut effect = Equalizer::default();
        let mut scene = Scene::default();
        for _ in 0..60 {
            let dt = rig.play(kicks);
            effect.update(&rig.analysis, dt);
        }
        // Как в карточке: 26 столбиков на 12 рядов.
        effect.draw(&rig.analysis, 408.0, 100.0, false, &mut scene);
        let n = counts(&scene);
        assert_eq!(n.len(), 3, "негорящие, столбики и пики: {n:?}");
        assert_eq!(n[0] + n[1], 26 * 12, "каждое место сетки занято ровно раз");
        assert!(n[1] > 0, "бочка зажигает столбики");
        assert!((1..=26).contains(&n[2]), "пиков не больше, чем столбиков");

        // Столбик растёт снизу без дыр: его точки — нижние ряды подряд.
        let (_, lit) = scene.layers().nth(1).unwrap();
        let Shape::Rect { x, .. } = lit[0] else {
            panic!("точка — это круг")
        };
        let mut column: Vec<f32> = lit
            .iter()
            .filter_map(|s| match s {
                Shape::Rect { x: sx, y, .. } if *sx == x => Some(*y),
                _ => None,
            })
            .collect();
        column.sort_by(|a, b| b.total_cmp(a));
        for (row, y) in column.iter().enumerate() {
            let expected = 100.0 - PITCH / 2.0 - row as f32 * PITCH - RADIUS;
            assert!(
                (y - expected).abs() < 1e-3,
                "ряд {row}: {y} вместо {expected}"
            );
        }
    }

    #[test]
    fn a_peak_holds_above_its_column_then_falls_and_the_effect_settles() {
        let mut rig = Rig::new();
        let mut effect = Equalizer::default();
        assert!(effect.settled(), "без звука кадры не нужны");
        for _ in 0..60 {
            let dt = rig.play(kicks);
            effect.update(&rig.analysis, dt);
            for (c, &peak) in effect.peaks.iter().enumerate() {
                assert!(
                    peak >= level(rig.analysis.bars(), c),
                    "пик не ниже столбика"
                );
            }
        }
        assert!(!effect.settled());
        // Тишина: пик опадает не быстрее своей скорости и не подскакивает.
        let mut last = effect.peaks[0];
        assert!(last > 0.3, "бочка поднимает басовый столбик: {last}");
        for _ in 0..400 {
            let dt = rig.quiet();
            effect.update(&rig.analysis, dt);
            let peak = effect.peaks[0];
            assert!(peak <= last && last - peak <= dt * PEAK_FALL + 1e-6);
            last = peak;
        }
        assert!(effect.settled(), "через несколько секунд тишины всё легло");
        assert!(rig.analysis.silent());
    }

    #[test]
    fn a_pause_dims_what_is_lit() {
        let mut rig = Rig::new();
        let mut effect = Equalizer::default();
        let mut scene = Scene::default();
        for _ in 0..30 {
            let dt = rig.play(kicks);
            effect.update(&rig.analysis, dt);
        }
        effect.draw(&rig.analysis, 408.0, 100.0, true, &mut scene);
        let alphas: Vec<f32> = scene
            .layers()
            .map(|(paint, _)| match paint {
                Paint::Fill { alpha } => alpha,
                Paint::Stroke { alpha, .. } => alpha,
            })
            .collect();
        assert_eq!(alphas, [UNLIT, LIT_FROZEN, PEAK_FROZEN]);
    }

    #[test]
    fn a_frame_does_not_touch_the_heap() {
        let mut rig = Rig::new();
        let mut effect = Equalizer::default();
        let mut scene = Scene::default();
        // Разгон: буферы сцены и пиков вырастают до рабочего размера.
        for _ in 0..30 {
            let dt = rig.play(kicks);
            effect.update(&rig.analysis, dt);
            scene.clear();
            effect.draw(&rig.analysis, 408.0, 100.0, false, &mut scene);
        }
        let mut calls = 0;
        for _ in 0..200 {
            let dt = rig.play(kicks);
            let before = heap_calls();
            effect.update(&rig.analysis, dt);
            scene.clear();
            effect.draw(&rig.analysis, 408.0, 100.0, false, &mut scene);
            calls += heap_calls() - before;
        }
        assert_eq!(calls, 0);
    }
}
