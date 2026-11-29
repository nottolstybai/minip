//! Цвета карточки от обложки: между треками они плавно сменяются за `look::FADE`.
//! Части, которые красятся этими цветами, следят за глобальным `Look` сами.

use std::time::Instant;

use gpui_kit::*;

use super::Card;
use crate::look::{self, Look};

/// Смена цветов: от прежнего вида к новому.
pub(super) struct Fade {
    from: Look,
    to: Look,
    since: Instant,
}

impl Card {
    /// Обложка сменилась: плавно перейти к её цветам.
    pub(super) fn recolor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to = match self.host.read(cx).ctl().cover() {
            Some(cover) => Look::from_palette(&cover.palette),
            None => Look::default(),
        };
        let now = cx.global::<Look>();
        if self.fade.as_ref().map_or(now, |f| &f.to) == &to {
            return;
        }
        // У спрятанного окна кадров нет: цвета меняются сразу.
        if !self.visible {
            self.fade = None;
            cx.set_global(to);
            cx.notify();
            return;
        }
        let running = self.fade.is_some();
        self.fade = Some(Fade {
            from: now.clone(),
            to,
            since: Instant::now(),
        });
        if !running {
            cx.on_next_frame(window, Self::fade_step);
        }
    }

    /// Кадр смены цветов: кадры идут, только пока она длится.
    fn fade_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fade) = &self.fade else { return };
        let t = fade.since.elapsed().as_secs_f32() / look::FADE;
        let look = if t >= 1.0 {
            fade.to.clone()
        } else {
            fade.from.mix(&fade.to, look::smoothstep(t))
        };
        cx.set_global(look);
        cx.notify();
        if t >= 1.0 {
            self.fade = None;
        } else {
            cx.on_next_frame(window, Self::fade_step);
        }
    }
}
