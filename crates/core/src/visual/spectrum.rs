//! Спектр: FFT последних семплов, разложенный по полоскам в логарифмическом масштабе.

use std::ops::Range;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use crate::audio::SampleRing;

/// Размер окна FFT — всё кольцо: 4096 семплов ≈ 93 мс при 44.1 кГц, шаг ~11 Гц.
const FFT_SIZE: usize = SampleRing::LEN;
/// Диапазон частот на экране. Выше 15 кГц у mp3 почти всегда ровная полка
/// от кодировщика, полоска там просто стоит на месте.
const F_MIN: f32 = 40.0;
const F_MAX: f32 = 15_000.0;
/// Шкала частот — логарифм с «коленом»: `ln(1 + f/KNEE)`. Выше колена она почти
/// логарифмическая, ниже — почти линейная, поэтому басовые полосы не уже двух бинов
/// FFT и один басовый тон не зажигает пачку соседних полосок.
const KNEE: f32 = 200.0;
/// Громкость в дБ, которая соответствует пустой и полной полоске.
const DB_FLOOR: f32 = -64.0;
const DB_CEIL: f32 = -14.0;
/// Где искать удары: бочка и бас. Полоса шире самой бочки (50–100 Гц): в узкой
/// полосе мало бинов, и у ровного шума энергия скачет так же, как от ударов. Выше
/// начинаются малый барабан и вокал, они «стучат» не в такт.
const BASS_MAX: f32 = 250.0;

/// Полоска: бины FFT `lo..hi` и наклон в дБ.
#[derive(Clone, Copy)]
struct Band {
    lo: usize,
    hi: usize,
    tilt: f32,
}

/// Считает высоты полосок (0..1) из последних семплов. Живёт в потоке интерфейса.
pub(crate) struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// Разметка полос и басовые бины для текущей частоты дискретизации.
    bands: Vec<Band>,
    bass_bins: Range<usize>,
    bands_rate: u32,
    targets: Vec<f32>,
    levels: Vec<f32>,
    /// Мощность баса в последнем окне; полная синусоида там дала бы ~1.
    bass: f32,
}

impl Spectrum {
    pub(crate) fn new(bars: usize) -> Self {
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
            bass_bins: 0..0,
            bands_rate: 0,
            targets: vec![0.0; bars],
            levels: vec![0.0; bars],
            bass: 0.0,
        }
    }

    /// Текущие высоты полосок.
    pub(crate) fn levels(&self) -> &[f32] {
        &self.levels
    }

    /// Мощность баса в последнем окне.
    pub(crate) fn bass(&self) -> f32 {
        self.bass
    }

    /// Посчитать, куда тянуться полоскам, по свежим семплам (от старых к новым).
    pub(crate) fn measure(&mut self, samples: &[f32; FFT_SIZE], rate: u32) {
        for ((x, &s), &w) in self.input.iter_mut().zip(samples).zip(&self.window) {
            *x = s * w;
        }
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .is_err()
        {
            return;
        }
        if self.bands_rate != rate || self.bands.len() != self.targets.len() {
            self.bands = layout(self.targets.len(), rate as f32, self.output.len());
            let bin_hz = rate as f32 / FFT_SIZE as f32;
            let bin = |hz: f32| ((hz / bin_hz).round() as usize).min(self.output.len());
            self.bass_bins = bin(F_MIN)..bin(BASS_MAX).max(bin(F_MIN) + 1);
            self.bands_rate = rate;
        }
        // Полная синусоида с окном Ханна даёт амплитуду FFT_SIZE/4; сравниваем квадраты,
        // чтобы не брать корень на каждом бине.
        let norm_sq = (4.0 / FFT_SIZE as f32).powi(2);
        for (slot, b) in self.targets.iter_mut().zip(&self.bands) {
            let power = self.output[b.lo..b.hi]
                .iter()
                .map(|c| c.norm_sqr())
                .fold(0.0f32, f32::max);
            let db = 10.0 * (power * norm_sq).max(1e-18).log10() + b.tilt;
            *slot = ((db - DB_FLOOR) / (DB_CEIL - DB_FLOOR)).clamp(0.0, 1.0);
        }
        // Для ударов нужна вся энергия баса, а не самый громкий бин: бочка размазана
        // по нескольким бинам и сдвигается по высоте, пока звучит.
        self.bass = self
            .output
            .get(self.bass_bins.clone())
            .map_or(0.0, |bins| bins.iter().map(|c| c.norm_sqr()).sum::<f32>())
            * norm_sq;
    }

    /// Звука нет: полоски опадают, баса нет.
    pub(crate) fn silence(&mut self) {
        self.targets.fill(0.0);
        self.bass = 0.0;
    }

    /// Сдвинуть полоски к целям за `dt` секунд. Сглаживание считается по времени,
    /// поэтому на любой частоте кадров полоски двигаются одинаково.
    pub(crate) fn smooth(&mut self, dt: f32) {
        // Вверх быстро, вниз плавно.
        for (level, &target) in self.levels.iter_mut().zip(&self.targets) {
            if target > *level {
                *level += (target - *level) * (dt * 30.0).min(1.0);
            } else {
                *level = (*level - dt * 1.6).max(target);
            }
        }
    }
}

/// Границы полос по шкале с коленом. Соседние полосы не делят бины между собой.
fn layout(bars: usize, rate: f32, bins: usize) -> Vec<Band> {
    let f_max = F_MAX.min(rate / 2.0);
    let bin_hz = rate / FFT_SIZE as f32;
    let (s0, s1) = ((F_MIN / KNEE).ln_1p(), (f_max / KNEE).ln_1p());
    let hz = |i: usize| KNEE * (s0 + (s1 - s0) * i as f32 / bars as f32).exp_m1();
    let mut lo = (hz(0) / bin_hz).round() as usize;
    (0..bars)
        .map(|i| {
            let hi = ((hz(i + 1) / bin_hz).round() as usize).clamp(lo + 1, bins);
            // Наклон +3 дБ на октаву: в музыке высоких частот меньше, без него справа пусто.
            let center = (hz(i) * hz(i + 1)).sqrt();
            let band = Band {
                lo: lo.min(bins - 1),
                hi,
                tilt: 3.0 * (center / 1000.0).log2(),
            };
            lo = hi;
            band
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, rate: u32) -> [f32; FFT_SIZE] {
        std::array::from_fn(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin())
    }

    #[test]
    fn a_tone_lights_one_small_group_of_bars() {
        // Тон зажигает 1–3 соседние полоски там, где ему место по шкале, и больше нигде:
        // и в басу (где бины FFT шире полосок на логарифмической шкале), и в середине.
        for (hz, near) in [(70.0, 1), (1000.0, 20)] {
            let mut s = Spectrum::new(52);
            s.measure(&sine(hz, 44_100), 44_100);
            let lit: Vec<usize> = (0..52).filter(|&i| s.targets[i] > 0.5).collect();
            assert!((1..=3).contains(&lit.len()), "{hz} Гц: {lit:?}");
            assert!(
                lit.iter().all(|&i| i.abs_diff(near) <= 2),
                "{hz} Гц: {lit:?}"
            );
        }
    }
}
