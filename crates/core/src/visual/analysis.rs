//! Разбор звука для визуализатора: раз в кадр, один на все эффекты.

use std::time::{Duration, Instant};

use super::beat::Beat;
use super::spectrum::Spectrum;
use super::wave::{POINTS, Trigger};
use crate::audio::{Read, SampleRing};

/// Промежуток длиннее этого — кадры стояли (пауза, скрытое окно): анимация
/// продолжается с того же места, а не прыгает на пропущенный кусок.
const MAX_DT: f32 = 0.1;
/// После такого перерыва звук приходит не сразу: столько времени отсутствие свежих
/// семплов не считаем тишиной, иначе осциллограмма на миг схлопнется.
const RESUME_GRACE: Duration = Duration::from_millis(100);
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
    /// Когда кадры пошли снова после перерыва.
    resumed: Option<Instant>,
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
            resumed: None,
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
        let gap = self
            .last
            .map(|t| now.saturating_duration_since(t).as_secs_f32());
        self.last = Some(now);
        let dt = match gap {
            Some(gap) if gap <= MAX_DT => gap,
            _ => {
                self.resumed = Some(now);
                0.0
            }
        };
        let waking = self
            .resumed
            .is_some_and(|t| now.saturating_duration_since(t) < RESUME_GRACE);

        let read = ring.map_or(Read::Stale, |r| {
            r.read(&mut self.seen, now, &mut self.recent)
        });
        match read {
            Read::Stale if waking => {}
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
        let k = ease(dt, WAVE_LAG);
        for (w, &t) in self.wave.iter_mut().zip(&self.wave_target) {
            approach(w, t, k);
        }
        let lag = if self.loudness > self.level {
            LEVEL_ATTACK
        } else {
            LEVEL_RELEASE
        };
        approach(&mut self.level, self.loudness, ease(dt, lag));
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

/// Какую долю пути к цели проходит за `dt` секунд величина с запаздыванием `lag`.
fn ease(dt: f32, lag: f32) -> f32 {
    1.0 - (-dt / lag).exp()
}

/// Шаг к цели на долю `k`; у самой цели — ровно в неё.
fn approach(value: &mut f32, target: f32, k: f32) {
    *value += (target - *value) * k;
    if (target - *value).abs() < EPS {
        *value = target;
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

    #[test]
    fn after_a_pause_the_picture_resumes_where_it_stopped() {
        let peak = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let mut rig = Rig::new();
        for _ in 0..10 {
            rig.play(tone);
        }
        let (wave, bars) = (peak(rig.analysis.wave()), peak(rig.analysis.bars()));
        // Две секунды кадров не было (пауза), и в первые кадры после неё звук ещё не
        // дошёл: картинка продолжается, а не схлопывается.
        rig.skip(std::time::Duration::from_secs(2));
        for _ in 0..5 {
            rig.quiet();
        }
        assert!(
            peak(rig.analysis.wave()) > 0.9 * wave,
            "осциллограмма схлопнулась"
        );
        assert!(peak(rig.analysis.bars()) > 0.9 * bars, "полоски упали");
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
