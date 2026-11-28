//! Звук: скачивание потока, воспроизведение и семплы для визуализатора.

mod download;
mod player;
mod ring;

pub use player::{Loaded, Player, Start};
pub(crate) use ring::Read;
pub use ring::SampleRing;
