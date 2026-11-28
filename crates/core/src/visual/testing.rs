//! Звук для тестов визуализатора: кадры с подменными часами, синтетические сигналы
//! и счётчик выделений памяти.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use super::Analysis;
use crate::audio::SampleRing;

pub(crate) const RATE: u32 = 44_100;
const FRAME: Duration = Duration::from_millis(16);
/// Семплов за кадр: столько звуковая карта успевает отыграть за 16 мс.
const PER_FRAME: usize = RATE as usize * 16 / 1000;

/// Кольцо и разбор звука, по кадру за шаг. Перед кадром со звуком в кольцо приходят
/// его семплы — как от звуковой карты, только время подменное.
pub(crate) struct Rig {
    ring: SampleRing,
    pub(crate) analysis: Analysis,
    now: Instant,
    /// Сколько семплов уже отыграно: номер следующего.
    t: usize,
    /// Семплы кадра: буфер общий, чтобы сам стенд не выделял память на кадре.
    chunk: Vec<f32>,
}

impl Rig {
    pub(crate) fn new() -> Self {
        Self {
            ring: SampleRing::default(),
            analysis: Analysis::new(52),
            now: Instant::now(),
            t: 0,
            chunk: Vec::with_capacity(PER_FRAME),
        }
    }

    /// Кадр звука `signal(t)`, где t — номер семпла от начала. Возвращает шаг кадра
    /// в секундах.
    pub(crate) fn play(&mut self, signal: impl Fn(usize) -> f32) -> f32 {
        self.chunk.clear();
        self.chunk.extend((self.t..self.t + PER_FRAME).map(signal));
        self.t += PER_FRAME;
        self.now += FRAME;
        assert!(self.ring.push_at(&self.chunk, RATE, self.now));
        self.analysis.update(Some(&self.ring), self.now)
    }

    /// Кадр без новых семплов: пауза, загрузка, конец трека.
    pub(crate) fn quiet(&mut self) -> f32 {
        self.now += FRAME;
        self.analysis.update(Some(&self.ring), self.now)
    }
}

/// Бочка каждые полсекунды (120 ударов в минуту).
pub(crate) fn kicks(t: usize) -> f32 {
    kick(t, 0.5)
}

/// Бочка каждые `period` секунд: тон, который за 0,1 с падает со 110 до 50 Гц
/// и затухает. Поверх — тихая «тарелка», чтобы в остальном спектре тоже что-то было.
pub(crate) fn kick(t: usize, period: f32) -> f32 {
    let s = (t as f32 / RATE as f32) % period;
    let phase = TAU * (50.0 * s + 60.0 * 0.1 * (1.0 - (-s / 0.1).exp()));
    0.8 * (-s / 0.08).exp() * phase.sin() + 0.05 * noise(t)
}

/// Белый шум от −1 до 1: хеш номера семпла, поэтому он одинаков при каждом запуске.
pub(crate) fn noise(t: usize) -> f32 {
    let mut x = (t as u64)
        .wrapping_add(1)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

/// Распределитель для тестов: считает выделения памяти в своём потоке. Тесты идут
/// параллельно, и чужие выделения в счёт не попадают.
struct Counting;

// SAFETY: всё выделяет и освобождает System, здесь только счёт.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        // SAFETY: те же условия, что у вызывающего.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: память выделена System с тем же layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Сколько раз этот поток выделял память.
pub(crate) fn allocations() -> usize {
    ALLOCATIONS.with(Cell::get)
}
