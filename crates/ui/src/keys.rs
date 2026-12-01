//! Клавиши, на которых держится сама карточка: палитра, Esc, стрелки по списку,
//! Tab по эффектам визуализатора. Сочетания команд (Ctrl+L, Alt+→…) переназначаются
//! в палитре и живут в `bindings.rs`.
//!
//! Привязки ставятся один раз при запуске: каждая новая привязка заставляет gpui
//! перерисовать все окна целиком.

use gpui_kit::{App, KeyBinding, actions};

actions!(
    card,
    [
        Back,
        SelectNext,
        SelectPrev,
        OpenPalette,
        OpenHotkeys,
        NextEffect,
        PrevEffect
    ]
);

/// Контекст карточки: его ставит строка ввода, фокус всегда в ней.
pub const CARD: &str = "Card";
/// Поле ввода внутри карточки. Клавиши, которые поле берёт себе (Esc, Tab, стрелки),
/// перекрываются привязкой на этой глубине: в gpui выигрывает более глубокий
/// контекст, а при равной глубине — привязка, добавленная позже.
const INPUT: &str = "Card > Input";

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        // secondary — Ctrl, на Mac ⌘.
        KeyBinding::new("secondary-k", OpenPalette, Some(CARD)),
        KeyBinding::new("secondary-,", OpenHotkeys, Some(CARD)),
        KeyBinding::new("escape", Back, Some(INPUT)),
        // Стрелки ходят по списку, а не по строке ввода: она однострочная.
        KeyBinding::new("down", SelectNext, Some(INPUT)),
        KeyBinding::new("up", SelectPrev, Some(INPUT)),
        // Tab перебирает эффекты визуализатора, а не ставит отступ в строку.
        KeyBinding::new("tab", NextEffect, Some(INPUT)),
        KeyBinding::new("shift-tab", PrevEffect, Some(INPUT)),
    ]);
}
