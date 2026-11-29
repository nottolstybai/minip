//! Значки карточки: SVG из прототипа (`docs/prototypes`). Рисуются одним цветом —
//! цветом текста элемента.
//!
//! ```ignore
//! icons::icon(icons::PIN, 14.0).text_color(accent)
//! ```

use gpui_kit::{Styled as _, Svg, px, svg};

/// Булавка: окно закреплено.
pub const PIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9 3h6l-1 6 3 3v2H7v-2l3-3z" fill="currentColor"/><path d="M12 14v7" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"#;
/// Лупа: поиск.
pub const SEARCH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="10.5" cy="10.5" r="6" fill="none" stroke="currentColor" stroke-width="2"/><path d="M15 15l5 5" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"#;
/// Круги по воде: «Моя волна».
pub const WAVE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="1.6" opacity=".35"/><circle cx="12" cy="12" r="6.3" fill="none" stroke="currentColor" stroke-width="1.8" opacity=".7"/><circle cx="12" cy="12" r="2.8" fill="currentColor"/></svg>"#;
/// Перекрещённые стрелки: очередь перемешана.
pub const SHUFFLE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7h3.5c2 0 3.2 1 4.3 2.8l2.4 4.4c1.1 1.8 2.3 2.8 4.3 2.8H21"/><path d="M3 17h3.5c1.4 0 2.4-.5 3.3-1.4"/><path d="M14.2 8.4c.9-.9 1.9-1.4 3.3-1.4H21"/><path d="M18 4l3 3-3 3"/><path d="M18 14l3 3-3 3"/></g></svg>"#;
/// Список с нотой: плейлист.
pub const PLAYLIST: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 7h11M4 12h11M4 17h7" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><circle cx="17.5" cy="17" r="2.5" fill="currentColor"/><path d="M20 17V8" stroke="currentColor" stroke-width="2"/></svg>"#;
/// Сердце закрашенное: трек в «Мне нравится».
pub const HEART: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 20.5s-7.2-4.4-9.3-8.7C1.2 8.6 3.1 5 6.6 5c2.2 0 3.6 1.2 5.4 3.1C13.8 6.2 15.2 5 17.4 5c3.5 0 5.4 3.6 3.9 6.8-2.1 4.3-9.3 8.7-9.3 8.7z" fill="currentColor"/></svg>"#;
/// Сердце контуром: трека в «Мне нравится» нет.
pub const HEART_OUTLINE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 20.5s-7.2-4.4-9.3-8.7C1.2 8.6 3.1 5 6.6 5c2.2 0 3.6 1.2 5.4 3.1C13.8 6.2 15.2 5 17.4 5c3.5 0 5.4 3.6 3.9 6.8-2.1 4.3-9.3 8.7-9.3 8.7z" fill="none" stroke="currentColor" stroke-width="1.8"/></svg>"#;

/// Значок со стороной `size` пикселей. Цвет задаётся через `.text_color(..)`.
pub fn icon(data: &'static [u8], size: f32) -> Svg {
    svg().data(data).size(px(size)).flex_none()
}
