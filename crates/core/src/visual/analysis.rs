//! Разбор звука для визуализатора: раз в кадр, один на все эффекты.

use std::time::Instant;

use super::beat::Beat;
use super::spectrum::Spectrum;
use super::wave::{POINTS, Trigger};
use crate::audio::{Read, SampleRing};

/// Самый длинный шаг по времени: после паузы или скрытого окна анимация продолжается
/// с того же места, а не прыгает на весь пропущенный кусок.
const MAX_DT: f32 = 0.1;
/// Осциллограмма тянется к новой форме за столько секунд: остаётся лёгкий след,
/// как у люминофора, и форма не дёргается, когда звук резко меняется.
const WAVE_LAG: f32 = 0.03;
/// Громкость догоняет громкий звук быстро, а к тихому сползает медленнее: размах
/// осциллограммы не скачет от удара к удару.
const LEVEL_ATTACK: f32 = 0.05;
const LEVEL_RELEASE: f32 = 0.5;
/// Ниже этого значения считаем ровно нулём: иначе экспонента затухает вечно,
/// и виджет не перестанет заказывать кадры.
const EPS: f32 = 1e-4;

/// Что слышно сейчас: полоски спектра, осциллограмма, удары баса и уровень.
/// Считается из [`SampleRing`] раз в кадр; эффекты только читают его.
///
/// FFT считается, только когда пришли новые семплы. Если звук не приходит, всё
/// плавно опадает к нулю. Память выделяется при создании и ещё раз — когда меняется
/// частота дискретизации (разметка полос); на обычном кадре — нет.
pub struct Analysis {
    /// Последние семплы, от старых к новым.
    recent: Box<[f32; SampleRing::LEN]>,
    /// Сколько семплов было записано в кольцо при прошлом чтении.
    seen: u64,
    last: Option<Instant>,
    spectrum: Spectrum,
    beat: Beat,
    trigger: Trigger,
    /// Свежая осциллограмма и та, что на экране (тянется к свежей).
    wave_target: [f32; POINTS],
    wave: [f32; POINTS],
    /// Громкость свежего окна и сглаженная.
    loudness: f32,
    level: f32,
}

impl Analysis {
    /// `bars` — сколько полосок в спектре.
    pub fn new(bars: usize) -> Self {
        Self {
            recent: Box::new([0.0; SampleRing::LEN]),
            seen: 0,
            last: None,
            spectrum: Spectrum::new(bars),
            beat: Beat::default(),
            trigger: Trigger::default(),
            wave_target: [0.0; POINTS],
            wave: [0.0; POINTS],
            loudness: 0.0,
            level: 0.0,
        }
    }

    /// Обновить по последним семплам из `ring`; None — звука нет совсем (устройство
    /// не открылось). Звать раз в кадр: сглаживание считается по времени, поэтому на
    /// любой частоте кадров всё двигается одинаково. Возвращает секунды с прошлого
    /// кадра — на столько же должны сдвинуться эффекты.
    pub fn update(&mut self, ring: Option<&SampleRing>, now: Instant) -> f32 {
        let dt = self
            .last
            .map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32())
            .min(MAX_DT);
        self.last = Some(now);

        let read = ring.map_or(Read::Stale, |r| {
            r.read(&mut self.seen, now, &mut self.recent)
        });
        match read {
            Read::Stale => {
                self.spectrum.silence();
                self.wave_target.fill(0.0);
                self.loudness = 0.0;
            }
            // Звук приходит пачками по 10–40 мс, а кадров бывает больше: на кадре без
            // новых семплов FFT не нужен.
            Read::Same => {}
            Read::Fresh(rate) => {
                self.spectrum.measure(&self.recent, rate);
                self.loudness = self.trigger.capture(&*self.recent, &mut self.wave_target);
            }
        }

        self.spectrum.smooth(dt);
        self.beat.update(self.spectrum.bass(), dt);
        let k = 1.0 - (-dt / WAVE_LAG).exp();
        for (w, &t) in self.wave.iter_mut().zip(&self.wave_target) {
            *w += (t - *w) * k;
            if (t - *w).abs() < EPS {
                *w = t;
            }
        }
        let lag = if self.loudness > self.level {
            LEVEL_ATTACK
        } else {
            LEVEL_RELEASE
        };
        self.level += (self.loudness - self.level) * (1.0 - (-dt / lag).exp());
        if (self.loudness - self.level).abs() < EPS {
            self.level = self.loudness;
        }
        dt
    }

    /// Высоты полосок спектра, 0..1, от низких частот к высоким.
    pub fn bars(&self) -> &[f32] {
        self.spectrum.levels()
    }

    /// Осциллограмма: точки от −1 до 1 слева направо, начиная с восходящего нуля.
    pub fn wave(&self) -> &[f32] {
        &self.wave
    }

    /// Громкость за последние доли секунды (RMS, 0..1): по ней осциллограмма выбирает
    /// размах.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Удар баса на этом кадре: сила от 0 до 1.
    pub fn beat(&self) -> Option<f32> {
        self.beat.onset()
    }

    /// Всё опало: полоски и осциллограмма на нуле, рисовать нечего.
    pub fn silent(&self) -> bool {
        self.bars().iter().all(|&b| b == 0.0) && self.wave.iter().all(|&w| w == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use crate::visual::testing::{RATE, Rig, kicks, noise};

    fn tone(t: usize) -> f32 {
        0.5 * (std::f32::consts::TAU * 200.0 * t as f32 / RATE as f32).sin()
    }

    #[test]
    fn bars_rise_fast_and_fall_when_sound_stops() {
        let mut rig = Rig::new();
        let peak = |rig: &Rig| rig.analysis.bars().iter().copied().fold(0.0, f32::max);
        for _ in 0..3 {
            rig.play(tone);
        }
        assert!(peak(&rig) > 0.5, "за 50 мс полоска должна подняться");
        // Секунда без новых семплов (пауза): всё опало, и рисовать больше нечего.
        for _ in 0..60 {
            rig.quiet();
        }
        assert_eq!(peak(&rig), 0.0);
        assert!(rig.analysis.silent());
    }

    /// Когда (в секундах от начала) найдутся удары за `frames` кадров сигнала и какая
    /// под конец энергия баса.
    fn beats(signal: fn(usize) -> f32, frames: usize) -> (Vec<f32>, f32) {
        let mut rig = Rig::new();
        let mut t = 0.0;
        let found = (0..frames)
            .filter_map(|_| {
                t += rig.play(signal);
                rig.analysis.beat().map(|_| t)
            })
            .collect();
        (found, rig.analysis.spectrum.bass())
    }

    #[test]
    fn beats_follow_the_kick_and_not_steady_noise() {
        // 4 секунды бочки — 8 ударов. Первый только заводит среднее; остальные
        // находятся вскоре после начала своего удара: окно FFT и сглаживание дают
        // задержку около 0,1 с.
        let (found, _) = beats(kicks, 250);
        assert!((7..=8).contains(&found.len()), "удары: {found:?}");
        assert!(
            found.iter().all(|t| t % 0.5 < 0.15),
            "удары не в такт: {found:?}"
        );

        // Шум громкий, бас в нём есть, но ровный: ударов нет.
        let (found, bass) = beats(noise, 250);
        assert!(bass > 1e-3, "в шуме должен быть бас: {bass}");
        assert!(found.is_empty(), "удары в шуме: {found:?}");
    }
}
