//! Свечение фона карточки цветами обложки: тёплое пятно слева сверху и второе —
//! справа снизу, как в прототипе. Радиальных градиентов в gpui нет, поэтому пятно —
//! размытая тень от крошечного невидимого квадрата.
//!
//! Перерисовывается, только когда сменились цвета.

use gpui_kit::*;

use crate::look::{HEIGHT, Look, WIDTH};

/// Пятно: где центр (доли ширины и высоты карточки), какого оно размера
/// и насколько яркое.
struct Spot {
    x: f32,
    y: f32,
    spread: f32,
    blur: f32,
    alpha: f32,
    /// Цвет — из градиента акцентов в этой точке (0 — первый акцент, 1 — последний).
    at: f32,
}

const SPOTS: [Spot; 2] = [
    Spot {
        x: 0.12,
        y: 0.10,
        spread: 150.0,
        blur: 220.0,
        alpha: 0.32,
        at: 0.0,
    },
    Spot {
        x: 0.95,
        y: 0.85,
        spread: 130.0,
        blur: 200.0,
        alpha: 0.24,
        at: 1.0,
    },
];

pub struct Glow {
    _look: Subscription,
}

impl Glow {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            _look: cx.observe_global::<Look>(|_, cx| cx.notify()),
        }
    }
}

impl Render for Glow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<Look>();
        div().size_full().relative().children(SPOTS.iter().map(|s| {
            div()
                .absolute()
                .left(px(WIDTH * s.x))
                .top(px(HEIGHT * s.y))
                .size(px(1.))
                .shadow(vec![BoxShadow {
                    color: look.at(s.at, s.alpha).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(s.blur),
                    spread_radius: px(s.spread),
                    inset: false,
                }])
        }))
    }
}
