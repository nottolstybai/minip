//! Осциллограмма: короткое окно последних семплов, которое начинается с восходящего
//! нуля. Так у повторяющейся волны каждый кадр одна и та же фаза, и форма стоит
//! на месте, а не ползёт по экрану.

/// Точек в осциллограмме: на холсте карточки (около 400 пикселей) шаг — около
/// 3 пикселей, ломаная выглядит гладкой, а путь короткий.
pub(crate) const POINTS: usize = 128;
/// Семплов на точку. Среднее по ним заодно срезает частоты выше ~5 кГц: на шаге
/// в 3 пикселя их всё равно не разглядеть, а без среднего они бы мерцали.
const STEP: usize = 8;
/// Насколько далеко в прошлое (в точках) искать восходящий ноль: 1024 семпла ≈ 23 мс,
/// это период баса в 43 Гц.
const SEARCH: usize = 128;
/// Сколько точек считается: сама осциллограмма и запас на поиск нуля.
const BUCKETS: usize = SEARCH + POINTS;
/// Ноль считается, только если перед ним волна опускалась ниже этой доли от пика:
/// иначе мелкая рябь у нуля перебрасывала бы начало с места на место.
const HYSTERESIS: f32 = 0.1;

/// Ищет, откуда начать осциллограмму.
pub(crate) struct Trigger {
    /// Средние по [`STEP`] семплов. Буфер живёт между кадрами.
    buckets: [f32; BUCKETS],
}

impl Default for Trigger {
    fn default() -> Self {
        Self {
            buckets: [0.0; BUCKETS],
        }
    }
}

impl Trigger {
    /// Положить в `out` осциллограмму из последних семплов (от старых к новым) и вернуть
    /// их громкость (RMS). Начало — последний восходящий ноль, после которого помещаются
    /// все точки; его место уточняется между точками, поэтому фаза не прыгает на шаг
    /// сетки. Нуля нет (тишина, сдвиг постоянной составляющей) — просто последние точки.
    pub(crate) fn capture(&mut self, samples: &[f32], out: &mut [f32; POINTS]) -> f32 {
        let tail = &samples[samples.len().saturating_sub(BUCKETS * STEP)..];
        let (mut peak, mut power) = (0.0f32, 0.0f32);
        for (b, chunk) in self.buckets.iter_mut().zip(tail.as_chunks::<STEP>().0) {
            *b = chunk.iter().sum::<f32>() / STEP as f32;
            peak = peak.max(b.abs());
            power += *b * *b;
        }
        let y = &self.buckets;
        let low = -peak * HYSTERESIS;
        let mut armed = false;
        let mut start = None;
        for (j, w) in y[..=SEARCH].windows(2).enumerate() {
            armed |= w[0] < low;
            if armed && w[0] < 0.0 && w[1] >= 0.0 {
                // Ноль между точками j и j+1: доля пути от j.
                start = Some((j, -w[0] / (w[1] - w[0])));
                armed = false;
            }
        }
        match start {
            Some((j, f)) => {
                for (o, w) in out.iter_mut().zip(y[j..].windows(2)) {
                    *o = w[0] + (w[1] - w[0]) * f;
                }
            }
            None => out.copy_from_slice(&y[BUCKETS - POINTS..]),
        }
        (power / BUCKETS as f32).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::SampleRing;

    /// 4096 семплов волны с основным тоном 220 Гц и обертонами, сдвинутой на `shift`
    /// семплов. Период — 200,45 семпла: он не делится на шаг сетки, поэтому без
    /// уточнения нуля между точками форма дрожала бы.
    fn tone(shift: usize) -> Vec<f32> {
        (0..SampleRing::LEN)
            .map(|i| {
                let t = std::f32::consts::TAU * 220.0 * (i + shift) as f32 / 44_100.0;
                0.5 * t.sin() + 0.2 * (2.0 * t).sin() + 0.1 * (3.0 * t + 1.0).sin()
            })
            .collect()
    }

    #[test]
    fn a_shifted_wave_is_drawn_in_the_same_phase() {
        let mut trigger = Trigger::default();
        let mut first = [0.0; POINTS];
        trigger.capture(&tone(0), &mut first);
        assert!(
            first[0].abs() < 0.01 && first[1] > first[0],
            "{:?}",
            &first[..4]
        );
        // Сдвиги на долю периода и на несколько периодов: волна в кольце другая,
        // а на экране — та же.
        for shift in [37, 101, 1000, 1733] {
            let mut out = [0.0; POINTS];
            trigger.capture(&tone(shift), &mut out);
            let err = first
                .iter()
                .zip(&out)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(err < 0.02, "сдвиг {shift}: расхождение {err}");
        }
    }
}
