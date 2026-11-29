//! Клавиша-«чип»: так карточка показывает клавиши и сочетания — в палитре, на экране
//! входа и на стартовом экране.

use gpui_kit::*;

use crate::look::{REST, TEXT};

const BORDER: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.09,
};

/// Чип с одной клавишей: `key("Ctrl")`, `key("K")`. Сочетание — несколько чипов подряд
/// (см. [`keys`]).
pub fn key(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .py(px(3.))
        .rounded(px(5.))
        .bg(REST)
        .border_1()
        .border_color(BORDER)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(TEXT)
        .child(text.into())
}

/// Сочетание: чипы клавиш в ряд. `keys(["Alt", "→"])`.
pub fn keys<T: Into<SharedString>>(parts: impl IntoIterator<Item = T>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .children(parts.into_iter().map(key))
}
