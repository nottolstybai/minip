//! Клавиши карточки: раскладка из брифа.
//!
//! Привязки ставятся один раз при запуске: каждая новая привязка заставляет gpui
//! перерисовать все окна целиком.

use gpui_kit::{App, KeyBinding, actions};

actions!(
    card,
    [
        PlayPause,
        NextTrack,
        PrevTrack,
        VolumeUp,
        VolumeDown,
        SeekForward,
        SeekBack,
        ToggleShuffle,
        TogglePin,
        Back,
        SelectNext,
        SelectPrev,
        OpenPalette,
        OpenHotkeys,
        Like,
        Dislike,
        Nothing,
    ]
);

/// Контекст карточки: его ставит строка ввода, фокус всегда в ней.
pub const CARD: &str = "Card";
/// Поле ввода внутри карточки. Клавиши, которые поле берёт себе (Esc, Tab, пробел,
/// Alt+Shift+стрелки), перекрываются привязкой на этой глубине: в gpui выигрывает
/// более глубокий контекст, а при равной глубине — привязка, добавленная позже.
const INPUT: &str = "Card > Input";

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-p", TogglePin, Some(CARD)),
        KeyBinding::new("ctrl-s", ToggleShuffle, Some(CARD)),
        KeyBinding::new("ctrl-l", Like, Some(CARD)),
        KeyBinding::new("ctrl-d", Dislike, Some(CARD)),
        KeyBinding::new("ctrl-k", OpenPalette, Some(CARD)),
        KeyBinding::new("ctrl-,", OpenHotkeys, Some(CARD)),
        KeyBinding::new("alt-right", NextTrack, Some(CARD)),
        KeyBinding::new("alt-left", PrevTrack, Some(CARD)),
        KeyBinding::new("alt-up", VolumeUp, Some(CARD)),
        KeyBinding::new("alt-down", VolumeDown, Some(CARD)),
        KeyBinding::new("alt-shift-right", SeekForward, Some(INPUT)),
        KeyBinding::new("alt-shift-left", SeekBack, Some(INPUT)),
        KeyBinding::new("space", PlayPause, Some(INPUT)),
        KeyBinding::new("escape", Back, Some(INPUT)),
        // Стрелки ходят по списку, а не по строке ввода: она однострочная.
        KeyBinding::new("down", SelectNext, Some(INPUT)),
        KeyBinding::new("up", SelectPrev, Some(INPUT)),
        // Эффект пока один: Tab ничего не делает, но и отступ в строку не ставит.
        KeyBinding::new("tab", Nothing, Some(INPUT)),
        KeyBinding::new("shift-tab", Nothing, Some(INPUT)),
    ]);
}
