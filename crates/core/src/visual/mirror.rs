//! Зеркало: тот же спектр, симметрично вверх и вниз от средней линии.

use super::bars::{self, Grow};
use super::{Analysis, Effect, Scene};

pub(crate) struct Mirror;

impl Effect for Mirror {
    fn draw(&self, a: &Analysis, w: f32, h: f32, frozen: bool, out: &mut Scene) {
        // Полоска той же высоты, что у обычных, только растёт от середины в обе
        // стороны: силуэт узнаётся, а гребёнка покоя ложится средней линией.
        bars::draw(a.bars(), Grow::Both, w, h, frozen, out);
    }
}
