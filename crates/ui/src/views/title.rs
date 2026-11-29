//! Название трека. Длинное не обрезается, а движется: стоит, уезжает влево до конца,
//! стоит, возвращается.
//!
//! Своих кадров у названия нет: оно сдвигается на кадрах визуализатора, то есть
//! только пока трек играет. На паузе и в спрятанном окне стоит на месте. Отдельная
//! часть карточки — чтобы на каждом сдвиге не пересобиралась шапка с обложкой.

use std::time::Instant;

use gpui_kit::*;
use minip_core::controller::Changes;

use crate::host::{Changed, Host};
use crate::look::{FONT, Look, TEXT};
use crate::views::hero::headline;
use crate::views::viz::{Frame, Viz};

/// Размер шрифта названия.
const SIZE: f32 = 19.0;
/// Скорость движения, пикселей в секунду: ровно пиксель за два кадра из шестидесяти.
const SPEED: f32 = 30.0;
/// Сколько название стоит в начале и в конце, секунды.
const REST: f32 = 2.0;
/// Ширина растворения у края, за которым название продолжается.
const EDGE: f32 = 18.0;
/// Перерыв в кадрах дольше этого — кадры стояли (пауза, спрятанное окно): движение
/// продолжается с того же места, а не прыгает.
const MAX_STEP: f32 = 0.1;

pub struct Title {
    host: Entity<Host>,
    text: SharedString,
    /// Название, разложенное на глифы; None — текст сменился, разложить заново.
    line: Option<ShapedLine>,
    /// Ширина места под название.
    room: f32,
    /// Сколько секунд название уже движется.
    moving: f32,
    last: Option<Instant>,
    /// На сколько пикселей название сейчас сдвинуто влево.
    offset: f32,
    _subscriptions: [Subscription; 3],
}

impl Title {
    pub fn new(host: Entity<Host>, viz: &Entity<Viz>, room: f32, cx: &mut Context<Self>) -> Self {
        let mine = Changes::AUTH | Changes::LOGIN | Changes::QUEUE | Changes::WAVE;
        let changed = cx.subscribe(&host, move |this, _, event: &Changed, cx| {
            if event.0.intersects(mine) {
                this.refresh(cx);
            }
        });
        let frame = cx.subscribe(viz, |this, _, _: &Frame, cx| this.step(cx));
        // Края названия растворяются в фоне карточки.
        let look = cx.observe_global::<Look>(|_, cx| cx.notify());
        let (text, _) = headline(host.read(cx).ctl());
        Self {
            host,
            text,
            line: None,
            room,
            moving: 0.0,
            last: None,
            offset: 0.0,
            _subscriptions: [changed, frame, look],
        }
    }

    /// Места под название стало больше или меньше (появилась булавка).
    pub fn set_room(&mut self, room: f32, cx: &mut Context<Self>) {
        if self.room != room {
            self.room = room;
            self.rewind();
            cx.notify();
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (text, _) = headline(self.host.read(cx).ctl());
        if text != self.text {
            self.text = text;
            self.line = None;
            self.rewind();
            cx.notify();
        }
    }

    fn rewind(&mut self) {
        self.moving = 0.0;
        self.last = None;
        self.offset = 0.0;
    }

    /// Насколько название шире своего места.
    fn extra(&self) -> f32 {
        self.line
            .as_ref()
            .map_or(0.0, |line| f32::from(line.width()) - self.room)
    }

    /// Кадр визуализатора: сдвинуть название, если оно не помещается.
    fn step(&mut self, cx: &mut Context<Self>) {
        let extra = self.extra();
        if extra <= 0.0 {
            return;
        }
        let now = Instant::now();
        let dt = self
            .last
            .map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
        self.last = Some(now);
        if dt > MAX_STEP {
            return;
        }
        self.moving += dt;
        // По целым пикселям: текст остаётся чётким, а перерисовка нужна через кадр.
        let offset = shift(self.moving, extra).round();
        if offset != self.offset {
            self.offset = offset;
            cx.notify();
        }
    }
}

/// На сколько название сдвинуто через `t` секунд движения, если оно шире места
/// на `extra` пикселей: стоит, едет до конца, стоит, едет обратно — и снова.
fn shift(t: f32, extra: f32) -> f32 {
    let travel = extra / SPEED;
    let p = t % (2.0 * (REST + travel));
    if p < REST {
        0.0
    } else if p < REST + travel {
        (p - REST) * SPEED
    } else if p < 2.0 * REST + travel {
        extra
    } else {
        extra - (p - 2.0 * REST - travel) * SPEED
    }
}

impl Render for Title {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.line.is_none() {
            // Вне отрисовки у окна нет унаследованного стиля: шрифт задаём сами.
            let mut style = window.text_style();
            style.font_family = FONT.into();
            style.font_weight = FontWeight::SEMIBOLD;
            style.color = TEXT.into();
            let run = style.to_run(self.text.len());
            let line = window
                .text_system()
                .shape_line(self.text.clone(), px(SIZE), &[run], None);
            self.line = Some(line);
        }
        let line = self.line.clone();
        let (offset, extra) = (self.offset, self.extra());
        let bg = cx.global::<Look>().bg;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let Some(line) = line else { return };
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    let origin = point(bounds.origin.x - px(offset), bounds.origin.y);
                    let height = bounds.size.height;
                    let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
                });
                // Там, где название продолжается за краем, оно растворяется в фоне.
                let clear = Rgba { a: 0.0, ..bg };
                let edge = |x: Pixels, from: Rgba, to: Rgba, window: &mut Window| {
                    let area = Bounds::new(
                        point(x, bounds.origin.y),
                        size(px(EDGE), bounds.size.height),
                    );
                    let fade = linear_gradient(
                        90.,
                        linear_color_stop(from, 0.),
                        linear_color_stop(to, 1.),
                    );
                    window.paint_quad(fill(area, fade));
                };
                if offset > 0.0 {
                    edge(bounds.left(), bg, clear, window);
                }
                if offset < extra {
                    edge(bounds.right() - px(EDGE), clear, bg, window);
                }
            },
        )
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    // Не `use super::*`: вместе с gpui оттуда пришёл бы его макрос `test`.
    use super::{REST, SPEED, shift};

    #[test]
    fn a_long_title_rests_travels_rests_and_comes_back() {
        // Название шире места на 60 пикселей: дорога в одну сторону — две секунды.
        let extra = 60.0;
        let travel = extra / SPEED;
        assert_eq!(shift(0.0, extra), 0.0);
        assert_eq!(shift(REST - 0.01, extra), 0.0, "сначала стоит");
        assert!((shift(REST + travel / 2.0, extra) - extra / 2.0).abs() < 1e-3);
        assert_eq!(shift(REST + travel + 0.01, extra), extra, "в конце стоит");
        assert_eq!(shift(2.0 * REST + travel - 0.01, extra), extra);
        let back = shift(2.0 * REST + 1.5 * travel, extra);
        assert!((back - extra / 2.0).abs() < 1e-3, "возвращается: {back}");
        let again = shift(2.0 * (REST + travel) + 0.01, extra);
        assert_eq!(again, 0.0, "и снова с начала");
    }

    #[test]
    fn the_shift_never_leaves_its_range() {
        for extra in [1.0, 37.5, 400.0] {
            for i in 0..2000 {
                let s = shift(i as f32 * 0.037, extra);
                assert!((0.0..=extra).contains(&s), "{extra}: {s}");
            }
        }
    }
}
