//! Короткая подсказка поверх карточки: что сейчас изменилось. Показывается пару
//! секунд и пропадает сама.

use std::time::Duration;

use gpui_kit::*;

use crate::look::{Look, TEXT, TOAST, TRACK};

/// Сколько подсказка видна.
const SHOWN: Duration = Duration::from_millis(1400);
/// Полоска громкости.
const BAR_W: f32 = 70.0;
const BAR_H: f32 = 4.0;

enum What {
    Text(&'static str),
    /// Громкость от 0 до 1: подпись и полоска.
    Volume(f32),
}

pub struct Toast {
    what: Option<What>,
    /// Таймер, который уберёт подсказку. Новая подсказка заменяет его: прежняя
    /// задача при этом отменяется.
    hide: Option<Task<()>>,
    _look: Subscription,
}

impl Toast {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            what: None,
            hide: None,
            // Полоска громкости красится акцентом обложки.
            _look: cx.observe_global::<Look>(|toast, cx| {
                if toast.what.is_some() {
                    cx.notify();
                }
            }),
        }
    }

    pub fn say(&mut self, text: &'static str, cx: &mut Context<Self>) {
        self.show(What::Text(text), cx);
    }

    pub fn volume(&mut self, level: f32, cx: &mut Context<Self>) {
        self.show(What::Volume(level), cx);
    }

    fn show(&mut self, what: What, cx: &mut Context<Self>) {
        self.what = Some(what);
        cx.notify();
        self.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN).await;
            let _ = this.update(cx, |toast, cx| {
                toast.what = None;
                cx.notify();
            });
        }));
    }
}

impl Render for Toast {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pill = self.what.as_ref().map(|what| {
            let pill = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(6.))
                .rounded_full()
                .bg(TOAST)
                .text_size(px(12.5))
                .text_color(TEXT);
            match *what {
                What::Text(text) => pill.child(text),
                What::Volume(level) => pill
                    .child(format!("Громкость {:.0}%", level * 100.0))
                    .child(
                        div()
                            .w(px(BAR_W))
                            .h(px(BAR_H))
                            .rounded(px(BAR_H / 2.0))
                            .bg(TRACK)
                            .child(
                                div()
                                    .h_full()
                                    .w(px(BAR_W * level.clamp(0.0, 1.0)))
                                    .rounded(px(BAR_H / 2.0))
                                    .bg(cx.global::<Look>().accent()),
                            ),
                    ),
            }
        });
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .children(pill)
    }
}
