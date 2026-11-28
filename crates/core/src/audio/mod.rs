//! Звук: скачивание потока, воспроизведение и спектр для визуализатора.

mod download;
mod player;
mod spectrum;

pub use player::{Loaded, Player, Start};
pub use spectrum::{SampleRing, Spectrum};
