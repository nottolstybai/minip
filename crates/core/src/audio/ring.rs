//! Семплы для визуализатора.
//!
//! Звуковой колбэк складывает моно-семплы в [`SampleRing`] в тот момент, когда отдаёт
//! их звуковой карте. Визуализатор ([`crate::visual::Analysis`]) раз в кадр забирает
//! последние из них.

use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

/// Если семплы не приходят дольше этого (пауза, загрузка), звука нет.
const STALE: Duration = Duration::from_millis(80);

struct Ring {
    data: Vec<f32>,
    /// Куда ляжет следующий семпл.
    write: usize,
    /// Сколько семплов записано всего: по нему видно, пришло ли новое.
    written: u64,
    sample_rate: u32,
    /// Когда пришли последние семплы.
    updated: Option<Instant>,
}

/// Последние моно-семплы, которые ушли на звуковую карту.
pub struct SampleRing(Mutex<Ring>);

/// Что нашлось в кольце при чтении.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    /// Семплы давно не приходили: пауза, загрузка, конец трека.
    Stale,
    /// Нового с прошлого чтения нет, или кольцо сейчас занято звуковым потоком.
    Same,
    /// Скопированы свежие семплы с этой частотой дискретизации.
    Fresh(u32),
}

impl Default for SampleRing {
    fn default() -> Self {
        let ring = Mutex::new(Ring {
            data: vec![0.0; Self::LEN],
            write: 0,
            written: 0,
            sample_rate: 44_100,
            updated: None,
        });
        // На macOS мьютекс выделяет память при первом захвате. Захватываем здесь,
        // а не в звуковом колбэке, где память трогать нельзя.
        drop(ring.lock());
        Self(ring)
    }
}

impl SampleRing {
    /// Сколько последних семплов хранит кольцо: окно FFT визуализатора.
    pub const LEN: usize = 4096;

    /// Подержать кольцо занятым, как будто интерфейс читает его.
    #[cfg(test)]
    pub(crate) fn hold(&self) -> std::sync::MutexGuard<'_, impl Sized> {
        self.0.lock().unwrap()
    }

    /// Сколько семплов записано всего.
    #[cfg(test)]
    pub(crate) fn written(&self) -> u64 {
        self.0.lock().unwrap().written
    }

    /// Дописать семплы. Звуковой поток никогда не ждёт интерфейс: если кольцо занято,
    /// возвращает false, и кусок надо попробовать отдать в следующий раз.
    pub(crate) fn push(&self, samples: &[f32], sample_rate: u32) -> bool {
        self.push_at(samples, sample_rate, Instant::now())
    }

    /// То же, что [`Self::push`], но время записи задаёт вызывающий: тестам нужны
    /// подменные часы.
    pub(crate) fn push_at(&self, samples: &[f32], sample_rate: u32, now: Instant) -> bool {
        let Ok(mut r) = self.0.try_lock() else {
            return false;
        };
        r.sample_rate = sample_rate;
        for &s in samples {
            let w = r.write;
            r.data[w] = s;
            r.write = (w + 1) % Self::LEN;
        }
        r.written += samples.len() as u64;
        r.updated = Some(now);
        true
    }

    /// Скопировать в `out` последние семплы, от старых к новым, если после прошлого
    /// чтения (`seen` — сколько семплов было записано тогда) пришло новое. Звуковой
    /// поток не ждём: если он сейчас пишет, на этом кадре обойдёмся старым.
    pub(crate) fn read(&self, seen: &mut u64, now: Instant, out: &mut [f32; Self::LEN]) -> Read {
        let r = match self.0.try_lock() {
            Ok(r) => r,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return Read::Same,
        };
        if r.updated
            .is_none_or(|t| now.saturating_duration_since(t) > STALE)
        {
            return Read::Stale;
        }
        if r.written == *seen {
            return Read::Same;
        }
        *seen = r.written;
        let (a, b) = r.data.split_at(r.write);
        out[..b.len()].copy_from_slice(b);
        out[b.len()..].copy_from_slice(a);
        Read::Fresh(r.sample_rate)
    }
}
