//! Силуэт: спектр плавной кривой с заливкой. Позади — та же кривая из прошлых
//! кадров, выше и бледнее, как дальние горы: удар баса уходит вдаль и тает.

use std::iter::once;

use super::{Analysis, Effect, Scene};

/// Точек кривой: соседние полоски спектра усредняются. Так кривая мягче полосок,
/// а её изгибы ещё видны.
const POINTS: usize = 26;
/// На сколько отрезков ломаной делится каждый изгиб кривой.
const BEND: usize = 5;
/// Раз в столько секунд кривая снимается в историю.
const SNAPSHOT: f32 = 0.07;
/// Сколько снимков помнится.
const DEPTH: usize = 6;
/// Слои от дальнего к ближнему: сколько снимков назад (0 — то, что слышно сейчас)
/// и на сколько пикселей кривая поднята.
const LAYERS: [(usize, f32); 3] = [(6, 16.0), (3, 8.0), (0, 0.0)];
/// Выше этой доли своей высоты кривая не поднимается: над ней остаётся небо.
const REACH: f32 = 0.9;
/// Ниже этого кривая не опускается: в тишине видна ровная линия.
const FLOOR: f32 = 1.5;
/// Ближняя кривая и дальние: непрозрачность заливки и линии, толщина линии.
const FRONT: Tone = Tone {
    fill: 0.26,
    line: 1.0,
    width: 2.0,
};
const BACK: Tone = Tone {
    fill: 0.08,
    line: 0.35,
    width: 1.25,
};
/// На паузе всё приглушено вдвое.
const FROZEN: f32 = 0.5;

/// Как нарисован слой.
#[derive(Clone, Copy)]
struct Tone {
    fill: f32,
    line: f32,
    width: f32,
}

pub(crate) struct Silhouette {
    /// Снимки кривой по кругу, `history[newest]` — последний. Память — сразу вся:
    /// снимок перезаписывает самый старый.
    history: [[f32; POINTS]; DEPTH],
    newest: usize,
    /// Сколько снимков уже есть, не больше [`DEPTH`].
    taken: usize,
    /// Сколько прошло с последнего снимка, секунды.
    since: f32,
}

impl Default for Silhouette {
    fn default() -> Self {
        Self {
            history: [[0.0; POINTS]; DEPTH],
            newest: 0,
            taken: 0,
            since: 0.0,
        }
    }
}

impl Silhouette {
    /// Снимок `back` снимков назад: 1 — последний. None — столько ещё не набралось.
    fn snapshot(&self, back: usize) -> Option<&[f32; POINTS]> {
        (1..=self.taken)
            .contains(&back)
            .then(|| &self.history[(self.newest + DEPTH + 1 - back) % DEPTH])
    }
}

/// Полоски спектра — в точки кривой: каждая точка — среднее своих полосок.
fn resample(bars: &[f32]) -> [f32; POINTS] {
    let n = bars.len();
    let mut out = [0.0; POINTS];
    if n == 0 {
        return out;
    }
    for (j, v) in out.iter_mut().enumerate() {
        let from = j * n / POINTS;
        // Полосок меньше, чем точек: точке достаётся хотя бы одна.
        let to = ((j + 1) * n / POINTS).clamp(from + 1, n);
        let part = &bars[from..to];
        *v = part.iter().sum::<f32>() / part.len() as f32;
    }
    out
}

/// Сглаженная кривая через высоты `ys` (в пикселях), от `x0` до `x1`. Как
/// `quadraticCurveTo` по серединам в прототипе: кривая идёт через середины между
/// соседними точками, а сами точки тянут её к себе. Изгиб квадратичный, у нас он
/// ломаная из [`BEND`] отрезков. Кривая не выходит из прямоугольника своих точек.
fn ridge(ys: [f32; POINTS], x0: f32, x1: f32) -> impl Iterator<Item = [f32; 2]> {
    let step = (x1 - x0) / (POINTS - 1) as f32;
    let at = move |j: usize| [x0 + j as f32 * step, ys[j]];
    let mid = move |j: usize| {
        let ([ax, ay], [bx, by]) = (at(j), at(j + 1));
        [(ax + bx) / 2.0, (ay + by) / 2.0]
    };
    let bends = (1..POINTS - 1).flat_map(move |j| {
        let (from, via, to) = (mid(j - 1), at(j), mid(j));
        (1..=BEND).map(move |k| {
            let t = k as f32 / BEND as f32;
            let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
            [
                a * from[0] + b * via[0] + c * to[0],
                a * from[1] + b * via[1] + c * to[1],
            ]
        })
    });
    once(at(0))
        .chain(once(mid(0)))
        .chain(bends)
        .chain(once(at(POINTS - 1)))
}

impl Effect for Silhouette {
    fn update(&mut self, a: &Analysis, dt: f32) {
        self.since += dt;
        if self.since >= SNAPSHOT {
            // Остаток не теряется: на любой частоте кадров снимков в среднем
            // столько же. Больше одного снимка за кадр не бывает.
            self.since = (self.since - SNAPSHOT).min(SNAPSHOT);
            self.newest = (self.newest + 1) % DEPTH;
            self.history[self.newest] = resample(a.bars());
            self.taken = (self.taken + 1).min(DEPTH);
        }
    }

    fn draw(&self, a: &Analysis, w: f32, h: f32, frozen: bool, out: &mut Scene) {
        let now = resample(a.bars());
        let dim = if frozen { FROZEN } else { 1.0 };
        for (back, lift) in LAYERS {
            // Пока история не набралась, дальние горы повторяют ближнюю.
            let (values, tone) = match back {
                0 => (&now, FRONT),
                _ => (self.snapshot(back).unwrap_or(&now), BACK),
            };
            // Линия толще своих точек на полтолщины: точки отступают от краёв.
            let pad = tone.width / 2.0;
            let room = h - lift;
            // Холст слишком мал: кривой этого слоя негде встать.
            if room <= FLOOR + pad || w <= 2.0 * pad {
                continue;
            }
            let ys =
                values.map(|v| (h - lift - (v.clamp(0.0, 1.0) * room * REACH).max(FLOOR)).max(pad));
            let (x0, x1) = (pad, w - pad);
            // Заливка — до самых краёв холста, хотя линия от них отступает.
            out.fill(dim * tone.fill).area(
                once([0.0, ys[0]])
                    .chain(ridge(ys, x0, x1))
                    .chain(once([w, ys[POINTS - 1]])),
            );
            out.stroke(dim * tone.line, tone.width)
                .line(ridge(ys, x0, x1));
        }
    }

    /// Всё легло, когда и в истории одни нули: иначе дальние горы застыли бы
    /// посреди спада.
    fn settled(&self) -> bool {
        self.history.iter().flatten().all(|&v| v == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::heap_calls;
    use crate::visual::testing::{Rig, kicks};
    use crate::visual::{Paint, Shape};

    /// Точки каждой фигуры по слоям.
    fn shapes(scene: &Scene) -> Vec<(Paint, Vec<Vec<[f32; 2]>>)> {
        scene
            .layers()
            .map(|(paint, shapes)| {
                let points = shapes
                    .iter()
                    .map(|s| match s {
                        Shape::Line { points } | Shape::Area { points } => {
                            scene.points(points).to_vec()
                        }
                        Shape::Rect { .. } => panic!("у силуэта нет прямоугольников"),
                    })
                    .collect();
                (paint, points)
            })
            .collect()
    }

    #[test]
    fn three_ridges_from_far_to_near_each_a_fill_under_a_line() {
        let mut rig = Rig::new();
        let mut effect = Silhouette::default();
        let mut scene = Scene::default();
        for _ in 0..60 {
            let dt = rig.play(kicks);
            effect.update(&rig.analysis, dt);
        }
        let paints = |frozen: bool, scene: &mut Scene| {
            scene.clear();
            effect.draw(&rig.analysis, 408.0, 100.0, frozen, scene);
            scene.layers().map(|(p, _)| p).collect::<Vec<_>>()
        };
        let back_fill = Paint::Fill { alpha: 0.08 };
        let back_line = Paint::Stroke {
            alpha: 0.35,
            width: 1.25,
        };
        assert_eq!(
            paints(false, &mut scene),
            [
                back_fill,
                back_line,
                back_fill,
                back_line,
                Paint::Fill { alpha: 0.26 },
                Paint::Stroke {
                    alpha: 1.0,
                    width: 2.0
                },
            ]
        );
        // Пауза приглушает всё вдвое.
        let half = Paint::Fill { alpha: 0.5 * 0.08 };
        let half_line = Paint::Stroke {
            alpha: 0.5 * 0.35,
            width: 1.25,
        };
        assert_eq!(
            paints(true, &mut scene),
            [
                half,
                half_line,
                half,
                half_line,
                Paint::Fill { alpha: 0.5 * 0.26 },
                Paint::Stroke {
                    alpha: 0.5,
                    width: 2.0
                },
            ]
        );

        // Кривая плавная: изгибы поделены на отрезки, и она идёт только вправо.
        for (_, figures) in shapes(&scene) {
            assert_eq!(figures.len(), 1, "в слое одна фигура");
            let line = &figures[0];
            assert!(line.len() >= 2 + (POINTS - 2) * BEND);
            assert!(line.windows(2).all(|p| p[0][0] < p[1][0]));
        }
    }

    #[test]
    fn in_silence_the_ridges_lie_flat_one_above_another() {
        let mut rig = Rig::new();
        let effect = Silhouette::default();
        let mut scene = Scene::default();
        for _ in 0..3 {
            rig.quiet();
        }
        let (w, h) = (408.0, 100.0);
        effect.draw(&rig.analysis, w, h, false, &mut scene);
        let layers = shapes(&scene);
        assert_eq!(layers.len(), 6);
        // Дальняя поднята на 16 пикселей, средняя на 8, ближняя лежит внизу.
        for (pair, lift) in layers.chunks(2).zip([16.0, 8.0, 0.0]) {
            let y = h - lift - FLOOR;
            let (area, line) = (&pair[0].1[0], &pair[1].1[0]);
            assert!(
                line.iter().all(|p| (p[1] - y).abs() < 1e-4),
                "{lift}: {line:?}"
            );
            assert!(area.iter().all(|p| (p[1] - y).abs() < 1e-4));
            // Заливка — во всю ширину, линия отступает на полтолщины.
            assert_eq!(area.first().map(|p| p[0]), Some(0.0));
            assert_eq!(area.last().map(|p| p[0]), Some(w));
            assert!(line[0][0] > 0.0 && line[line.len() - 1][0] < w);
        }
    }

    #[test]
    fn history_takes_a_snapshot_every_70_ms_and_shifts_back() {
        let mut rig = Rig::new();
        let mut effect = Silhouette::default();
        let (mut time, mut snapshots) = (0.0, 0);
        let mut before: Vec<[f32; POINTS]> = Vec::new();
        for _ in 0..125 {
            let dt = rig.play(kicks);
            time += dt;
            let newest = effect.newest;
            effect.update(&rig.analysis, dt);
            if effect.newest != newest {
                snapshots += 1;
                // Свежий снимок — то, что слышно сейчас; прежние сдвинулись на один.
                assert_eq!(effect.snapshot(1), Some(&resample(rig.analysis.bars())));
                for back in 2..=effect.taken {
                    assert_eq!(effect.snapshot(back), Some(&before[back - 2]));
                }
            }
            before = (1..=effect.taken)
                .filter_map(|b| effect.snapshot(b).copied())
                .collect();
        }
        let expected = time / SNAPSHOT;
        assert!(
            (snapshots as f32 - expected).abs() <= 1.0,
            "{snapshots} снимков за {time} с"
        );
        assert_eq!(effect.taken, DEPTH);
        assert_eq!(effect.snapshot(DEPTH + 1), None, "старше шестого не помним");

        // Дальняя кривая — шестой снимок назад, средняя — третий.
        let mut scene = Scene::default();
        let h = 100.0;
        effect.draw(&rig.analysis, 408.0, h, false, &mut scene);
        let layers = shapes(&scene);
        for (layer, back, lift) in [(1, 6, 16.0), (3, 3, 8.0)] {
            let v = effect.snapshot(back).unwrap()[0];
            let y = h - lift - (v * (h - lift) * REACH).max(FLOOR);
            let first = layers[layer].1[0][0];
            assert!(
                (first[1] - y).abs() < 1e-4,
                "слой {layer}: {first:?}, а не {y}"
            );
        }
    }

    #[test]
    fn before_history_fills_far_ridges_repeat_the_near_one() {
        let mut rig = Rig::new();
        let mut effect = Silhouette::default();
        let mut scene = Scene::default();
        for _ in 0..3 {
            let dt = rig.play(kicks);
            effect.update(&rig.analysis, dt);
        }
        assert_eq!(effect.taken, 0, "снимков ещё нет");
        let h = 100.0;
        effect.draw(&rig.analysis, 408.0, h, false, &mut scene);
        let v = resample(rig.analysis.bars())[0];
        let layers = shapes(&scene);
        let y = h - 16.0 - (v * (h - 16.0) * REACH).max(FLOOR);
        assert!((layers[1].1[0][0][1] - y).abs() < 1e-4);
    }

    #[test]
    fn in_silence_the_effect_settles() {
        let mut rig = Rig::new();
        let mut effect = Silhouette::default();
        assert!(effect.settled(), "без звука кадры не нужны");
        for _ in 0..60 {
            let dt = rig.play(kicks);
            effect.update(&rig.analysis, dt);
        }
        assert!(!effect.settled());
        // Звук пропал: полоски опадают, следом из истории уходят дальние горы.
        let mut frames = 0;
        while !(rig.analysis.silent() && effect.settled()) {
            let dt = rig.quiet();
            effect.update(&rig.analysis, dt);
            frames += 1;
            assert!(frames < 200, "за три секунды тишины всё должно лечь");
        }
    }

    #[test]
    fn short_bars_still_make_a_whole_curve() {
        assert_eq!(resample(&[]), [0.0; POINTS]);
        let few = resample(&[1.0, 0.0, 0.5]);
        assert!(few.iter().all(|v| [1.0, 0.0, 0.5].contains(v)));
        let many: Vec<f32> = (0..52).map(|i| (i % 2) as f32).collect();
        assert!(resample(&many).iter().all(|&v| (v - 0.5).abs() < 1e-6));
    }

    #[test]
    fn a_frame_does_not_touch_the_heap() {
        let mut rig = Rig::new();
        let mut effect = Silhouette::default();
        let mut scene = Scene::default();
        // Разгон: буферы сцены вырастают до рабочего размера.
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
