//! Визуализатор: разбор звука и эффекты, которые его рисуют.
//!
//! Раз в кадр [`Analysis`] берёт последние семплы из [`crate::audio::SampleRing`]:
//! спектр по полоскам, осциллограмму, удары баса и уровень. Текущий [`Effect`]
//! сдвигает по ним свою анимацию и складывает фигуры в [`Scene`], а интерфейс
//! рисует их своими средствами. Сюда нельзя тянуть типы GUI: эффекты не должны
//! зависеть от того, на чём нарисовано окно.

mod analysis;
mod bars;
mod beat;
mod equalizer;
mod mirror;
mod particles;
mod scene;
mod scope;
mod silhouette;
mod spectrum;
#[cfg(test)]
mod testing;
mod wave;

pub use analysis::Analysis;
pub use scene::{Fills, Paint, Scene, Shape, Strokes};

/// Высота «точки покоя»: гребёнка видна, даже когда звука нет.
const REST: f32 = 2.0;
/// Непрозрачность гребёнки покоя и всего, что застыло на паузе.
const DIM: f32 = 0.35;

/// Эффект визуализатора.
pub trait Effect {
    /// Сдвинуть анимацию на `dt` секунд по свежему разбору звука. Эффекту без своего
    /// состояния хватает того, что есть в [`Analysis`], и делать тут нечего.
    fn update(&mut self, _analysis: &Analysis, _dt: f32) {}

    /// Сложить в `out` фигуры кадра размером `w`×`h` пикселей; все они должны лежать
    /// внутри. `frozen` — пауза: картинка застыла и приглушена.
    fn draw(&self, analysis: &Analysis, w: f32, h: f32, frozen: bool, out: &mut Scene);

    /// Своя анимация (кроме того, что в [`Analysis`]) закончилась: кадры больше не нужны.
    fn settled(&self) -> bool {
        true
    }
}

/// Какие эффекты есть.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EffectKind {
    /// Полоски спектра снизу вверх.
    #[default]
    Bars,
    /// Те же полоски, симметрично вверх и вниз от средней линии.
    Mirror,
    /// Осциллограмма: сама звуковая волна.
    Scope,
    /// Полоски и искры, которые взлетают на ударах баса.
    Particles,
    /// Столбики из точек с пиком, который медленно опадает: эффект карточки.
    Equalizer,
    /// Спектр плавной кривой с заливкой, позади — та же кривая из прошлых кадров,
    /// выше и бледнее, как дальние горы: эффект карточки.
    Silhouette,
}

impl EffectKind {
    pub const ALL: [Self; 6] = [
        Self::Bars,
        Self::Mirror,
        Self::Scope,
        Self::Particles,
        Self::Equalizer,
        Self::Silhouette,
    ];

    /// Название для людей.
    pub fn label(self) -> &'static str {
        match self {
            Self::Bars => "Полоски",
            Self::Mirror => "Зеркало",
            Self::Scope => "Осциллограф",
            Self::Particles => "Искры",
            Self::Equalizer => "Эквалайзер",
            Self::Silhouette => "Силуэт",
        }
    }

    /// Имя в настройках: не меняется, даже если поменяется название.
    pub fn id(self) -> &'static str {
        match self {
            Self::Bars => "bars",
            Self::Mirror => "mirror",
            Self::Scope => "scope",
            Self::Particles => "particles",
            Self::Equalizer => "equalizer",
            Self::Silhouette => "silhouette",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Следующий по кругу: так их перебирает клик по визуализатору и Tab.
    pub fn next(self) -> Self {
        self.step(1)
    }

    /// Предыдущий по кругу: Shift+Tab.
    pub fn previous(self) -> Self {
        self.step(Self::ALL.len() - 1)
    }

    fn step(self, by: usize) -> Self {
        let i = Self::ALL.iter().position(|&k| k == self).unwrap_or(0);
        Self::ALL[(i + by) % Self::ALL.len()]
    }

    /// Новый эффект этого вида, с чистой анимацией.
    pub fn build(self) -> Box<dyn Effect> {
        match self {
            Self::Bars => Box::new(bars::Bars),
            Self::Mirror => Box::new(mirror::Mirror),
            Self::Scope => Box::new(scope::Scope),
            Self::Particles => Box::new(particles::Particles::default()),
            Self::Equalizer => Box::new(equalizer::Equalizer::default()),
            Self::Silhouette => Box::new(silhouette::Silhouette::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::testing::{RATE, Rig, kicks, noise};
    use super::*;

    /// Громче полной шкалы: бочка, тон и шум вместе. Всё, что может вытолкнуть фигуру
    /// за край, здесь есть.
    fn loud(t: usize) -> f32 {
        kicks(t) + 0.4 * (TAU * 330.0 * t as f32 / RATE as f32).sin() + 0.3 * noise(t)
    }

    /// Фигуры, которые не помещаются в холст `w`×`h`.
    fn outside(scene: &Scene, w: f32, h: f32) -> Vec<Shape> {
        let mut bad = Vec::new();
        for (paint, shapes) in scene.layers() {
            // Линия толще своих точек на полтолщины во все стороны.
            let pad = match paint {
                Paint::Fill { .. } => 0.0,
                Paint::Stroke { width, .. } => width / 2.0,
            };
            for shape in shapes {
                let (x0, y0, x1, y1) = match shape {
                    Shape::Rect { x, y, w, h, .. } => (*x, *y, x + w, y + h),
                    // Область замкнута по нижнему краю холста: она внутри, если внутри её кривая.
                    Shape::Line { points } | Shape::Area { points } => {
                        scene.points(points).iter().fold(
                            (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
                            |(x0, y0, x1, y1), &[x, y]| {
                                (x0.min(x), y0.min(y), x1.max(x), y1.max(y))
                            },
                        )
                    }
                };
                let eps = 1e-3;
                if x0 - pad < -eps || y0 - pad < -eps || x1 + pad > w + eps || y1 + pad > h + eps {
                    bad.push(shape.clone());
                }
            }
        }
        bad
    }

    #[test]
    fn every_effect_stays_inside_its_canvas() {
        let mut rig = Rig::new();
        let mut effects = EffectKind::ALL.map(|k| (k, k.build()));
        let mut scene = Scene::default();
        // Две секунды громкого звука, две — одной бочки (искры летят и с пустых
        // полосок), потом секунда тишины, пока всё опадает. Размеры — как в окне,
        // уже и выше.
        for frame in 0..310 {
            let dt = match frame {
                0..125 => rig.play(loud),
                125..250 => rig.play(kicks),
                _ => rig.quiet(),
            };
            for (kind, effect) in &mut effects {
                effect.update(&rig.analysis, dt);
                for (w, h) in [(412.0, 38.0), (300.0, 24.0), (640.0, 90.0)] {
                    scene.clear();
                    effect.draw(&rig.analysis, w, h, false, &mut scene);
                    let bad = outside(&scene, w, h);
                    assert!(bad.is_empty(), "{kind:?} {w}×{h}, кадр {frame}: {bad:?}");
                }
            }
        }
    }
}
