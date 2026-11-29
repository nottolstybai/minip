//! Экран входа: код для ya.ru/device и что нажать дальше. Показывается вместо
//! шапки и визуализатора, пока человек не вошёл. Клавиши обрабатывает карточка,
//! здесь только вид.

use gpui_kit::*;
use minip_core::controller::Changes;

use crate::host::{Changed, Host};
use crate::look::{DIM, ERROR, Look, TEXT};
use crate::views::chip;

/// Отступы экрана от краёв карточки: сверху, по бокам, снизу.
const PAD_TOP: f32 = 18.0;
const PAD_X: f32 = 18.0;
const PAD_BOTTOM: f32 = 16.0;
/// Зазоры: между строками, между кодом и подписью, внутри подсказки.
const GAP: f32 = 12.0;
const ROW_GAP: f32 = 14.0;
const HINT_GAP: f32 = 5.0;

pub struct Login {
    host: Entity<Host>,
    _subscriptions: [Subscription; 2],
}

impl Login {
    pub fn new(host: Entity<Host>, cx: &mut Context<Self>) -> Self {
        let changed = cx.subscribe(&host, |_, _, event: &Changed, cx| {
            if event.0.intersects(Changes::AUTH | Changes::LOGIN) {
                cx.notify();
            }
        });
        // Код красится акцентом обложки.
        let look = cx.observe_global::<Look>(|_, cx| cx.notify());
        Self {
            host,
            _subscriptions: [changed, look],
        }
    }
}

impl Render for Login {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = cx.global::<Look>().accent();
        let login = self.host.read(cx).ctl().login();
        let expired = login.expired;

        // Код (или точки, пока его нет), подпись рядом и подсказка про Enter.
        let (code, note, enter): (Option<Div>, Div, Option<SharedString>) = match &login.code {
            Some(c) => (
                Some(code_text(c.user_code.clone()).text_color(accent)),
                note_text("Код уже в буфере обмена").text_color(DIM),
                Some(format!("открыть {}", short_url(&c.verification_url)).into()),
            ),
            None if login.failed => (
                None,
                note_text("Не получилось получить код").text_color(ERROR),
                Some("попробовать снова".into()),
            ),
            None => (
                Some(code_text("· · ·").text_color(DIM)),
                note_text("Получаю код…").text_color(DIM),
                None,
            ),
        };

        let mut hint = div()
            .flex()
            .items_center()
            .gap(px(HINT_GAP))
            .text_size(px(12.5))
            .text_color(DIM);
        if let Some(enter) = enter {
            hint = hint.child(chip::key("Enter")).child(enter).child("·");
        }
        hint = hint.child(chip::key("Esc")).child("спрятать");

        div()
            // Пустое место — за него карточку можно перетащить, как за шапку.
            .window_control_area(WindowControlArea::Drag)
            .size_full()
            .pt(px(PAD_TOP))
            .px(px(PAD_X))
            .pb(px(PAD_BOTTOM))
            .flex()
            .flex_col()
            .gap(px(GAP))
            .children(expired.then(|| {
                div()
                    .text_size(px(12.))
                    .text_color(ERROR)
                    .child("Вход перестал действовать — нужно войти заново")
            }))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(TEXT)
                    .child("Вход в Яндекс Музыку"),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(ROW_GAP))
                    .children(code)
                    .child(note),
            )
            .child(hint)
    }
}

fn code_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(30.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

fn note_text(text: &'static str) -> Div {
    div().text_size(px(13.)).child(text)
}

/// Адрес для подсказки: без схемы и косой черты в конце,
/// `https://ya.ru/device` → `ya.ru/device`.
fn short_url(url: &str) -> &str {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    rest.trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use super::short_url;

    #[test]
    fn short_url_drops_scheme_and_trailing_slash() {
        assert_eq!(short_url("https://ya.ru/device"), "ya.ru/device");
        assert_eq!(short_url("https://ya.ru/device/"), "ya.ru/device");
        assert_eq!(short_url("http://ya.ru/device"), "ya.ru/device");
        assert_eq!(short_url("ya.ru/device"), "ya.ru/device");
    }
}
