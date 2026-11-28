//! Удары баса: энергия низких частот против её скользящего среднего.

/// Во сколько раз энергия баса должна превысить среднее, чтобы это был удар.
/// Бочка поднимает её в 3–5 раз, а ровный шум даже за минуту не доходит до двух.
const THRESHOLD: f32 = 2.2;
/// Ниже этого отношения детектор снова взводится. Окно FFT длиннее кадра, поэтому
/// удар держит энергию высокой несколько кадров подряд, а сработать должен один раз.
const RELEASE: f32 = 1.3;
/// Энергия сглаживается за столько секунд. У шума она скачет от окна к окну, у бочки
/// держится десятки миллисекунд: сглаживание гасит первое и почти не трогает второе.
const HOLD: f32 = 0.04;
/// За сколько секунд среднее забывает прошлое: около такта при 120 ударах в минуту.
const MEMORY: f32 = 0.5;
/// Чаще ударов не бывает: 1/0.18 с — это 330 в минуту.
const REFRACTORY: f32 = 0.18;
/// Тише этого удар не считается (мощность; полная синусоида в басу — около 1).
const FLOOR: f32 = 1e-4;

/// Детектор ударов. Звать раз в кадр с последней энергией баса.
#[derive(Default)]
pub(crate) struct Beat {
    /// Сглаженная энергия баса и её скользящее среднее.
    energy: f32,
    avg: f32,
    /// Готов сработать: с прошлого удара энергия опускалась к среднему.
    armed: bool,
    /// Порог пройден, энергия ещё растёт: самое большое отношение к среднему.
    /// Удар объявляется на вершине, и сила берётся с неё, а не с кадра, на который
    /// пришлось пересечение порога: иначе одинаковые удары выходили бы то слабыми,
    /// то сильными. Заодно искры вылетают, когда полоски в самом верху.
    rising: Option<f32>,
    /// Секунды с прошлого удара.
    since: f32,
    onset: Option<f32>,
}

impl Beat {
    /// Удар на этом кадре: сила от 0 до 1.
    pub(crate) fn onset(&self) -> Option<f32> {
        self.onset
    }

    pub(crate) fn update(&mut self, energy: f32, dt: f32) {
        // Всё — по времени, а не по кадрам: на любой частоте кадров одинаково.
        let ease = |tau: f32| 1.0 - (-dt / tau).exp();
        self.since += dt;
        self.onset = None;
        self.energy += (energy - self.energy) * ease(HOLD);
        if self.avg < FLOOR {
            // После тишины среднее только заводится: иначе старт трека или показ окна
            // посреди песни выглядели бы как удар.
            self.avg = self.energy;
            self.armed = false;
            return;
        }
        let ratio = self.energy / self.avg;
        match self.rising {
            Some(top) if ratio >= top => self.rising = Some(ratio),
            Some(top) => {
                // Вдвое выше порога — уже полная сила.
                self.onset = Some(((top - THRESHOLD) / THRESHOLD).min(1.0));
                self.rising = None;
                self.since = 0.0;
            }
            None if self.armed
                && ratio > THRESHOLD
                && self.energy > FLOOR
                && self.since > REFRACTORY =>
            {
                self.rising = Some(ratio);
                self.armed = false;
            }
            None if ratio < RELEASE => self.armed = true,
            None => {}
        }
        self.avg += (self.energy - self.avg) * ease(MEMORY);
    }
}
