//! Спектр для визуализатора.
//!
//! Звуковой колбэк складывает моно-семплы в [`SampleRing`] в тот момент, когда отдаёт
//! их звуковой карте. [`Spectrum`] раз в кадр берёт последние семплы, делает FFT
//! и раскладывает частоты по полоскам в логарифмическом масштабе.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

/// Размер окна FFT: 4096 семплов ≈ 93 мс при 44.1 кГц, шаг ~11 Гц.
const FFT_SIZE: usize = 4096;
/// Диапазон частот на экране. Выше 15 кГц у mp3 почти всегда ровная полка
/// от кодировщика, полоска там просто стоит на месте.
const F_MIN: f32 = 40.0;
const F_MAX: f32 = 15_000.0;
/// Громкость в дБ, которая соответствует пустой и полной полоске.
const DB_FLOOR: f32 = -64.0;
const DB_CEIL: f32 = -14.0;
/// Если семплы не приходят дольше этого (пауза, загрузка), полоски опадают.
const STALE: Duration = Duration::from_millis(80);

struct Ring {
    data: Vec<f32>,
    write: usize,
    /// Сколько семплов записано всего: по нему видно, пришло ли новое.
    written: u64,
    sample_rate: u32,
    updated: Option<Instant>,
}

/// Последние моно-семплы, которые ушли на звуковую карту.
pub struct SampleRing(Mutex<Ring>);

impl Default for SampleRing {
    fn default() -> Self {
        Self(Mutex::new(Ring {
            data: vec![0.0; FFT_SIZE],
            write: 0,
            written: 0,
            sample_rate: 44_100,
            updated: None,
        }))
    }
}

impl SampleRing {
    /// Дописать семплы. Звуковой поток никогда не ждёт интерфейс: если кольцо занято,
    /// возвращает false, и кусок надо попробовать отдать в следующий раз.
    pub(crate) fn push(&self, samples: &[f32], sample_rate: u32) -> bool {
        let Ok(mut r) = self.0.try_lock() else {
            return false;
        };
        r.sample_rate = sample_rate;
        for &s in samples {
            let w = r.write;
            r.data[w] = s;
            r.write = (w + 1) % FFT_SIZE;
        }
        r.written += samples.len() as u64;
        r.updated = Some(Instant::now());
        true
    }
}

/// Полоска: какие частоты FFT в неё попадают и наклон в дБ.
#[derive(Clone, Copy)]
enum Band {
    /// Полоса шире одного бина: максимум по бинам `lo..hi`.
    Bins { lo: usize, hi: usize, tilt: f32 },
    /// Полоса уже бина (низкие частоты): значение между двумя соседними бинами,
    /// чтобы один басовый бин не зажигал сразу несколько полосок.
    Between { bin: usize, frac: f32, tilt: f32 },
}

/// Считает высоты полосок (0..1) из последних семплов. Живёт в потоке интерфейса.
pub struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// Разметка полос для текущей частоты дискретизации.
    bands: Vec<Band>,
    bands_rate: u32,
    targets: Vec<f32>,
    levels: Vec<f32>,
    seen: u64,
    last: Option<Instant>,
}

impl Spectrum {
    pub fn new(bars: usize) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        // Окно Ханна: убирает «звон» на краях куска.
        let window = (0..FFT_SIZE)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT_SIZE as f32).cos())
            .collect();
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            window,
            bands: Vec::new(),
            bands_rate: 0,
            targets: vec![0.0; bars],
            levels: vec![0.0; bars],
            seen: 0,
            last: None,
        }
    }

    /// Текущие высоты полосок. Звать раз в кадр: сглаживание считается по времени,
    /// поэтому на любой частоте кадров полоски двигаются одинаково.
    pub fn update(&mut self, ring: &SampleRing) -> &[f32] {
        self.update_at(ring, Instant::now())
    }

    fn update_at(&mut self, ring: &SampleRing, now: Instant) -> &[f32] {
        let dt = self.last.map_or(0.0, |t| (now - t).as_secs_f32()).min(0.1);
        self.last = Some(now);

        // FFT только когда пришли новые семплы: звук приходит пачками по 10–40 мс,
        // а кадров бывает больше.
        let fresh = {
            let r = ring.0.lock().unwrap_or_else(PoisonError::into_inner);
            if r.updated
                .is_none_or(|t| now.saturating_duration_since(t) > STALE)
            {
                None
            } else if r.written == self.seen {
                Some(None)
            } else {
                self.seen = r.written;
                let (a, b) = r.data.split_at(r.write);
                self.input[..b.len()].copy_from_slice(b);
                self.input[b.len()..].copy_from_slice(a);
                Some(Some(r.sample_rate))
            }
        };
        match fresh {
            None => self.targets.fill(0.0),
            Some(None) => {}
            Some(Some(rate)) => {
                for (x, w) in self.input.iter_mut().zip(&self.window) {
                    *x *= w;
                }
                if self
                    .fft
                    .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
                    .is_ok()
                {
                    self.measure(rate);
                }
            }
        }

        // Вверх быстро, вниз плавно.
        for (level, &target) in self.levels.iter_mut().zip(&self.targets) {
            if target > *level {
                *level += (target - *level) * (dt * 30.0).min(1.0);
            } else {
                *level = (*level - dt * 1.6).max(target);
            }
        }
        &self.levels
    }

    /// Разложить спектр по полоскам.
    fn measure(&mut self, rate: u32) {
        if self.bands_rate != rate || self.bands.len() != self.targets.len() {
            self.bands = layout(self.targets.len(), rate as f32, self.output.len());
            self.bands_rate = rate;
        }
        // Полная синусоида с окном Ханна даёт амплитуду FFT_SIZE/4; сравниваем квадраты,
        // чтобы не брать корень на каждом бине.
        let norm_sq = (4.0 / FFT_SIZE as f32).powi(2);
        for (slot, band) in self.targets.iter_mut().zip(&self.bands) {
            let (power, tilt) = match *band {
                Band::Bins { lo, hi, tilt } => (
                    self.output[lo..hi]
                        .iter()
                        .map(|c| c.norm_sqr())
                        .fold(0.0f32, f32::max),
                    tilt,
                ),
                Band::Between { bin, frac, tilt } => {
                    let a = self.output[bin].norm();
                    let b = self.output[bin + 1].norm();
                    ((a + (b - a) * frac).powi(2), tilt)
                }
            };
            let db = 10.0 * (power * norm_sq).max(1e-18).log10() + tilt;
            *slot = ((db - DB_FLOOR) / (DB_CEIL - DB_FLOOR)).clamp(0.0, 1.0);
        }
    }
}

/// Границы полос по логарифму частоты. Соседние полосы не делят бины между собой.
fn layout(bars: usize, rate: f32, bins: usize) -> Vec<Band> {
    let f_max = F_MAX.min(rate / 2.0);
    let bin_hz = rate / FFT_SIZE as f32;
    let edge = |i: usize| F_MIN * (f_max / F_MIN).powf(i as f32 / bars as f32) / bin_hz;
    (0..bars)
        .map(|i| {
            let (b0, b1) = (edge(i), edge(i + 1));
            let center = (b0 * b1).sqrt();
            // Наклон +3 дБ на октаву: в музыке высоких частот меньше, без него справа пусто.
            let tilt = 3.0 * (center * bin_hz / 1000.0).log2();
            let (lo, hi) = (b0.round() as usize, (b1.round() as usize).min(bins));
            if hi > lo {
                Band::Bins { lo, hi, tilt }
            } else {
                let bin = (center.floor() as usize).min(bins - 2);
                Band::Between {
                    bin,
                    frac: center - bin as f32,
                    tilt,
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, rate: u32) -> Vec<f32> {
        (0..FFT_SIZE)
            .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin())
            .collect()
    }

    /// Прогнать `frames` кадров по 16 мс с подменными часами, начиная с момента записи
    /// в кольцо. Возвращает уровни после каждого кадра.
    fn run(s: &mut Spectrum, ring: &SampleRing, frames: usize) -> Vec<Vec<f32>> {
        let mut now = ring.0.lock().unwrap().updated.unwrap();
        (0..frames)
            .map(|_| {
                now += Duration::from_millis(16);
                s.update_at(ring, now).to_vec()
            })
            .collect()
    }

    #[test]
    fn sine_lights_up_only_its_band() {
        let ring = SampleRing::default();
        assert!(ring.push(&sine(1000.0, 44_100), 44_100));
        let mut s = Spectrum::new(32);
        let levels = run(&mut s, &ring, 4).pop().unwrap();
        let peak = levels
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        // 1 кГц на шкале 40 Гц..15 кГц из 32 полос: log(1000/40)/log(375)*32 ≈ 17.4.
        assert_eq!(peak, 17, "{levels:?}");
        assert!(levels[peak] > 0.5, "{levels:?}");
        assert!(
            levels[..10].iter().all(|&v| v < 0.05),
            "бас должен молчать: {levels:?}"
        );
    }

    #[test]
    fn bars_rise_fast_and_fall_when_sound_stops() {
        let ring = SampleRing::default();
        ring.push(&sine(200.0, 44_100), 44_100);
        let mut s = Spectrum::new(16);
        // Секунда кадров: первые ~80 мс звук свежий, дальше его больше нет (пауза).
        let frames = run(&mut s, &ring, 60);
        let peak = |l: &Vec<f32>| l.iter().copied().fold(0.0, f32::max);
        assert!(
            peak(&frames[2]) > 0.5,
            "за 50 мс полоска должна подняться: {:?}",
            frames[2]
        );
        assert_eq!(
            peak(&frames[59]),
            0.0,
            "через секунду тишины всё опало: {:?}",
            frames[59]
        );
    }

    #[test]
    fn low_bands_do_not_share_bins() {
        let bands = layout(56, 44_100.0, FFT_SIZE / 2 + 1);
        let mut prev_hi = 0;
        for b in &bands {
            if let Band::Bins { lo, hi, .. } = *b {
                assert!(lo >= prev_hi && hi > lo);
                prev_hi = hi;
            }
        }
    }
}
