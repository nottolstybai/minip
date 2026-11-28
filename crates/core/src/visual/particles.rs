//! Искры: полоски, а на ударах баса с их верхушек взлетают искры.

use super::bars::{self, DIM, Grow};
use super::{Analysis, Effect, Scene};

/// Больше искр сразу не бывает: так кадр стоит предсказуемо, сколько ни стучи.
/// При 120 ударах в минуту их живёт не больше двух десятков.
const MAX: usize = 64;
/// Искр за удар: от слабого до сильного.
const BURST: (f32, f32) = (6.0, 14.0);
/// Сколько живёт искра, секунды.
const LIFE: (f32, f32) = (0.5, 0.9);
/// Начальная скорость вверх, в высотах холста за секунду, и вбок — в ширинах.
/// Искра должна сразу выскочить из полоски: внутри неё она того же цвета и не видна.
const SPEED: (f32, f32) = (2.0, 3.5);
const DRIFT: f32 = 0.03;
/// Торможение: скорость падает в e раз за 1/DRAG секунды. На холсте высотой 38
/// искра выстреливает на 15–25 пикселей за пятую долю секунды и зависает, а не
/// улетает за край в первый же кадр.
const DRAG: f32 = 5.0;
/// Заторможенная искра ещё всплывает, как над огнём (высот холста за секунду²).
const LIFT: f32 = 0.4;
/// Радиус искры в пикселях: от точки до ширины полоски.
const RADIUS: (f32, f32) = (1.25, 2.0);
/// С полоски, которая выше этой доли холста, искре некуда лететь.
const ROOM: f32 = 0.3;
/// У верхнего края искра гаснет на этих последних пикселях, а не обрезается.
const EDGE: f32 = 6.0;
/// Градаций прозрачности. Искры одной градации — один слой и один путь: на 64 искры
/// не больше четырёх заливок.
const SHADES: u8 = 4;

/// Искра. Место и скорость — в долях холста (0..1, y сверху вниз): эффект не знает
/// размер холста, пока его не рисуют.
struct Spark {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
    age: f32,
    life: f32,
}

pub(crate) struct Particles {
    sparks: Vec<Spark>,
    rng: Rng,
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            sparks: Vec::with_capacity(MAX),
            rng: Rng::default(),
        }
    }
}

impl Particles {
    /// Выпустить искры с верхушек случайных полосок.
    fn burst(&mut self, levels: &[f32], strength: f32) {
        let n = levels.len();
        let count = (BURST.0 + (BURST.1 - BURST.0) * strength).round() as usize;
        for _ in 0..count.min(MAX.saturating_sub(self.sparks.len())) {
            let cell = self.rng.unit() * n as f32;
            let Some(&level) = levels.get(cell as usize) else {
                continue;
            };
            let top = 1.0 - bars::height(level, 1.0);
            if top < ROOM {
                continue;
            }
            self.sparks.push(Spark {
                x: cell / n as f32,
                y: top,
                vx: DRIFT * (2.0 * self.rng.unit() - 1.0),
                vy: -self.rng.range(SPEED) * (0.7 + 0.3 * strength),
                r: self.rng.range(RADIUS),
                age: 0.0,
                life: self.rng.range(LIFE),
            });
        }
    }
}

impl Effect for Particles {
    fn update(&mut self, a: &Analysis, dt: f32) {
        let drag = (-DRAG * dt).exp();
        self.sparks.retain_mut(|s| {
            s.age += dt;
            s.vx *= drag;
            s.vy = s.vy * drag - LIFT * dt;
            s.x += s.vx * dt;
            s.y += s.vy * dt;
            s.age < s.life && s.y > 0.0 && (0.0..1.0).contains(&s.x)
        });
        if let Some(strength) = a.beat() {
            self.burst(a.bars(), strength);
        }
    }

    fn draw(&self, a: &Analysis, w: f32, h: f32, frozen: bool, out: &mut Scene) {
        bars::draw(a.bars(), Grow::Up, w, h, frozen, out);
        if w < 2.0 * RADIUS.1 || h < 2.0 * RADIUS.1 {
            return;
        }
        let base = if frozen { DIM } else { 1.0 };
        // Где искра на холсте и какой она градации; 0 — уже не видна.
        let place = |s: &Spark| {
            let x = (s.x * w).clamp(s.r, w - s.r);
            let y = (s.y * h).clamp(s.r, h - s.r);
            // Почти всю жизнь искра яркая и гаснет к концу, а не тускнеет с рождения.
            let fade = 1.0 - (s.age / s.life).powi(2);
            let alpha = fade * ((y - s.r) / EDGE).min(1.0);
            (x, y, (alpha * f32::from(SHADES)).ceil() as u8)
        };
        for shade in 1..=SHADES {
            let mut layer = out.fill(base * f32::from(shade) / f32::from(SHADES));
            for s in &self.sparks {
                let (x, y, k) = place(s);
                if k == shade {
                    layer.circle(x, y, s.r);
                }
            }
        }
    }

    fn settled(&self) -> bool {
        self.sparks.is_empty()
    }
}

/// Случайные числа для искр: xorshift32. Нужны быстрые и повторяемые, а не
/// криптостойкие, и без лишней зависимости.
struct Rng(u32);

impl Default for Rng {
    fn default() -> Self {
        // Любое ненулевое начало: из нуля xorshift не выходит.
        Self(0x9e37_79b9)
    }
}

impl Rng {
    /// Число от 0 до 1 (не включая 1).
    fn unit(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        // Старшие 24 бита — ровно столько, сколько помещается в мантиссу f32.
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Число между `lo` и `hi`.
    fn range(&mut self, (lo, hi): (f32, f32)) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visual::testing::{Rig, kicks};

    #[test]
    fn sparks_stay_capped_and_die_out_after_the_music_stops() {
        let mut rig = Rig::new();
        let mut effect = Particles::default();
        // Удар за ударом без пауз: искр просят больше, чем помещается.
        for _ in 0..20 {
            effect.burst(&[0.3; 52], 1.0);
        }
        assert_eq!(effect.sparks.len(), MAX);
        // Дальше бочка: искры рождаются только на ударах, и предел держится.
        let mut born = 0;
        for _ in 0..250 {
            let dt = rig.play(kicks);
            let before = effect.sparks.len();
            effect.update(&rig.analysis, dt);
            let after = effect.sparks.len();
            assert!(after <= MAX);
            if after > before {
                assert!(rig.analysis.beat().is_some(), "искры без удара");
                born += 1;
            }
        }
        assert!(born >= 6, "искры родились на {born} ударах из 8");
        // Музыка кончилась: за секунду гаснут и искры, и полоски, кадры больше не нужны.
        for _ in 0..70 {
            let dt = rig.quiet();
            effect.update(&rig.analysis, dt);
        }
        assert!(effect.settled() && rig.analysis.silent());
    }
}
