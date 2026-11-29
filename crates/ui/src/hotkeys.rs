//! Запись глобального сочетания: нажатие gpui → строка для ядра (`control+shift+KeyY`).
//!
//! Глобальные сочетания ядро регистрирует по физическим клавишам (коды W3C), а gpui
//! отдаёт символ клавиши. Здесь символ переводится обратно в физическую клавишу.

use gpui_kit::Keystroke;
use minip_core::config::Settings;
use minip_core::hotkey::{self, Action, Mods};

/// Именованные клавиши: как их зовёт gpui на Windows (`parse_immutable`) → код W3C.
const NAMED: [(&str, &str); 18] = [
    ("space", "Space"),
    ("enter", "Enter"),
    ("tab", "Tab"),
    ("escape", "Escape"),
    ("backspace", "Backspace"),
    ("delete", "Delete"),
    ("insert", "Insert"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "PageUp"),
    ("pagedown", "PageDown"),
    ("left", "ArrowLeft"),
    ("right", "ArrowRight"),
    ("up", "ArrowUp"),
    ("down", "ArrowDown"),
    ("menu", "ContextMenu"),
    ("back", "BrowserBack"),
    ("forward", "BrowserForward"),
];

/// Знаки: символ → код W3C и нажат ли с ним Shift. Сдвинутые символы нужны потому,
/// что gpui для цифр и знаков с Shift кладёт в `key` уже сдвинутый символ и сбрасывает
/// `shift` (Shift+1 приходит как «!»). Сдвинутые — по американской раскладке.
const SYMBOLS: [(&str, &str, bool); 40] = [
    ("-", "Minus", false),
    ("=", "Equal", false),
    ("[", "BracketLeft", false),
    ("]", "BracketRight", false),
    ("\\", "Backslash", false),
    (";", "Semicolon", false),
    ("'", "Quote", false),
    (",", "Comma", false),
    (".", "Period", false),
    ("/", "Slash", false),
    ("`", "Backquote", false),
    ("!", "Digit1", true),
    ("@", "Digit2", true),
    ("#", "Digit3", true),
    ("$", "Digit4", true),
    ("%", "Digit5", true),
    ("^", "Digit6", true),
    ("&", "Digit7", true),
    ("*", "Digit8", true),
    ("(", "Digit9", true),
    (")", "Digit0", true),
    ("_", "Minus", true),
    ("+", "Equal", true),
    ("{", "BracketLeft", true),
    ("}", "BracketRight", true),
    ("|", "Backslash", true),
    (":", "Semicolon", true),
    ("\"", "Quote", true),
    ("<", "Comma", true),
    (">", "Period", true),
    ("?", "Slash", true),
    ("~", "Backquote", true),
    // Русская раскладка: буквы на клавишах знаков gpui отдаёт как есть (с Shift —
    // заглавной, её приводим к строчной ниже). Здесь только те, что не совпадают
    // ни с одним символом американской раскладки.
    ("х", "BracketLeft", false),
    ("ъ", "BracketRight", false),
    ("ж", "Semicolon", false),
    ("э", "Quote", false),
    ("б", "Comma", false),
    ("ю", "Period", false),
    ("ё", "Backquote", false),
    ("№", "Digit3", true),
];

/// Нажата одна клавиша: без Ctrl, Alt, Shift и Win.
pub fn plain(keystroke: &Keystroke) -> bool {
    let m = &keystroke.modifiers;
    !(m.control || m.alt || m.shift || m.platform)
}

/// Модификаторы и код клавиши W3C для нажатия gpui. None — клавиша, которую
/// сочетанием не назначить (неизвестная).
fn press(keystroke: &Keystroke) -> Option<(Mods, String)> {
    let m = &keystroke.modifiers;
    let mut mods = Mods {
        ctrl: m.control,
        alt: m.alt,
        shift: m.shift,
        logo: m.platform,
    };
    let key = keystroke.key.as_str();
    let (code, shifted) = code(key)?;
    mods.shift |= shifted;
    Some((mods, code))
}

/// Код W3C для `key` из gpui и был ли символ сдвинутым.
fn code(key: &str) -> Option<(String, bool)> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_lowercase() {
            return Some((format!("Key{}", c.to_ascii_uppercase()), false));
        }
        if c.is_ascii_digit() {
            return Some((format!("Digit{c}"), false));
        }
        // Заглавная русская буква — та же клавиша с Shift.
        let lower: String = c.to_lowercase().collect();
        let shifted = lower != key;
        return SYMBOLS
            .iter()
            .find(|(s, _, _)| *s == lower)
            .map(|&(_, code, sym_shift)| (code.to_string(), sym_shift || shifted));
    }
    if let Some((_, code)) = NAMED.iter().find(|(name, _)| *name == key) {
        return Some((code.to_string(), false));
    }
    key.strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| (1..=24).contains(n))
        .map(|n| (format!("F{n}"), false))
}

/// Чем кончилось нажатие во время записи сочетания для `action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// Назначить это сочетание (строка для `Hotkeys::set` и настроек).
    Set(String),
    /// Убрать сочетание (Backspace или Delete).
    Clear,
    /// Отменить запись (Esc).
    Cancel,
    /// Backspace или Delete на «показать / скрыть окно»: его убрать нельзя.
    CannotClear,
    /// Клавиша без Ctrl, Alt, Shift или Win.
    NeedsModifier,
    /// Сочетание уже занято другим действием плеера.
    Taken(Action),
}

/// Нажатие во время записи сочетания для `action`. `settings` — чтобы узнать, не
/// занято ли сочетание другим действием.
pub fn record(action: Action, keystroke: &Keystroke, settings: &Settings) -> Recorded {
    let bare = plain(keystroke);
    match keystroke.key.as_str() {
        "escape" if bare => return Recorded::Cancel,
        "backspace" | "delete" if bare => {
            // Без «показать / скрыть» окно было бы не открыть.
            return if action == Action::ToggleWindow {
                Recorded::CannotClear
            } else {
                Recorded::Clear
            };
        }
        _ => {}
    }
    let Some(spec) = press(keystroke).and_then(|(mods, code)| hotkey::from_press(mods, &code))
    else {
        return Recorded::NeedsModifier;
    };
    match settings.conflict(action, &spec) {
        Some(other) => Recorded::Taken(other),
        None => Recorded::Set(spec),
    }
}

/// Текст ошибки для человека; None — ошибки нет.
pub fn problem(recorded: &Recorded) -> Option<String> {
    match recorded {
        Recorded::CannotClear => Some("Это сочетание нельзя убрать".into()),
        Recorded::NeedsModifier => Some("Нужна клавиша вместе с Ctrl, Alt, Shift или Win".into()),
        Recorded::Taken(a) => Some(format!("Уже назначено: {}", a.label())),
        Recorded::Set(_) | Recorded::Clear | Recorded::Cancel => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{NAMED, Recorded, SYMBOLS, press, problem, record};
    use gpui_kit::{Keystroke, Modifiers};
    use minip_core::config::Settings;
    use minip_core::hotkey::{self, Action, Mods};

    fn stroke(key: &str, control: bool, alt: bool, shift: bool, platform: bool) -> Keystroke {
        Keystroke {
            modifiers: Modifiers {
                control,
                alt,
                shift,
                platform,
                function: false,
            },
            key: key.into(),
            key_char: None,
        }
    }

    fn bare(key: &str) -> Keystroke {
        stroke(key, false, false, false, false)
    }

    /// Чего ждать от сочетания с одним Alt. На macOS это Option, а Option с клавишей
    /// печатает символ: ядро там требует ещё ⌘ или ⌃ (`hotkey::from_press`).
    fn alt_only(spec: &str) -> Recorded {
        if cfg!(target_os = "macos") {
            Recorded::NeedsModifier
        } else {
            Recorded::Set(spec.into())
        }
    }

    fn set(action: Action, k: &Keystroke) -> Recorded {
        record(action, k, &Settings::default())
    }

    const CTRL: Mods = Mods {
        ctrl: true,
        alt: false,
        shift: false,
        logo: false,
    };

    #[test]
    fn every_known_key_is_accepted_by_core() {
        let mut keys: Vec<String> = NAMED.iter().map(|(k, _)| k.to_string()).collect();
        keys.extend(SYMBOLS.iter().map(|(s, _, _)| s.to_string()));
        keys.extend(('a'..='z').map(String::from));
        keys.extend(('0'..='9').map(String::from));
        keys.extend((1..=24).map(|n| format!("f{n}")));
        for key in keys {
            let (_, code) = press(&bare(&key)).unwrap_or_else(|| panic!("{key}"));
            let spec = hotkey::from_press(CTRL, &code).unwrap_or_else(|| panic!("{key}: {code}"));
            // `same` разбирает обе строки так же, как `Hotkeys::set`.
            assert!(hotkey::same(&spec, &spec), "{key}: {spec}");
        }
    }

    #[test]
    fn presses_become_specs() {
        let cases = [
            (stroke("y", true, false, true, false), "control+shift+KeyY"),
            (stroke("f5", true, false, false, false), "control+F5"),
            (
                stroke("right", true, true, false, false),
                "control+alt+ArrowRight",
            ),
            (stroke("space", false, false, false, true), "super+Space"),
        ];
        for (k, spec) in cases {
            assert_eq!(
                set(Action::PlayPause, &k),
                Recorded::Set(spec.into()),
                "{k:?}"
            );
        }
        let k = stroke("1", false, true, false, false);
        assert_eq!(set(Action::PlayPause, &k), alt_only("alt+Digit1"));
    }

    #[test]
    fn shifted_digit_is_the_same_key_with_shift() {
        // Так gpui отдаёт Ctrl+Shift+1: символ уже сдвинут, Shift сброшен.
        let k = stroke("!", true, false, false, false);
        assert_eq!(
            set(Action::PlayPause, &k),
            Recorded::Set("control+shift+Digit1".into())
        );
        let k = stroke("?", false, true, false, false);
        assert_eq!(set(Action::PlayPause, &k), alt_only("alt+shift+Slash"));
        // Русская заглавная на клавише знака.
        let k = stroke("Х", true, false, false, false);
        assert_eq!(
            set(Action::PlayPause, &k),
            Recorded::Set("control+shift+BracketLeft".into())
        );
    }

    #[test]
    fn plain_keys_need_a_modifier() {
        assert_eq!(set(Action::Next, &bare("y")), Recorded::NeedsModifier);
        assert_eq!(
            set(Action::Next, &stroke("y", false, false, true, false)),
            Recorded::NeedsModifier
        );
        // Неизвестная клавиша.
        assert_eq!(
            set(Action::Next, &stroke("§", true, false, false, false)),
            Recorded::NeedsModifier
        );
        // F13–F24 ни у кого не отнимают ввод: ядро берёт их без модификатора.
        assert_eq!(set(Action::Next, &bare("f13")), Recorded::Set("F13".into()));
        assert_eq!(set(Action::Next, &bare("f12")), Recorded::NeedsModifier);
    }

    #[test]
    fn escape_and_clearing() {
        assert_eq!(set(Action::Next, &bare("escape")), Recorded::Cancel);
        assert_eq!(set(Action::Next, &bare("backspace")), Recorded::Clear);
        assert_eq!(set(Action::Previous, &bare("delete")), Recorded::Clear);
        assert_eq!(
            set(Action::ToggleWindow, &bare("backspace")),
            Recorded::CannotClear
        );
        // С модификатором это обычное сочетание.
        assert_eq!(
            set(Action::Next, &stroke("escape", true, false, false, false)),
            Recorded::Set("control+Escape".into())
        );
    }

    #[test]
    fn taken_by_another_action() {
        let mut settings = Settings::default();
        settings.set_hotkey(Action::Next, Some("alt+control+ArrowRight".into()));
        let k = stroke("right", true, true, false, false);
        assert_eq!(
            record(Action::PlayPause, &k, &settings),
            Recorded::Taken(Action::Next)
        );
        // Своё же сочетание — не конфликт.
        assert_eq!(
            record(Action::Next, &k, &settings),
            Recorded::Set("control+alt+ArrowRight".into())
        );
        // У «показать / скрыть» сочетание есть всегда: Win+Y.
        let k = stroke("y", false, false, false, true);
        assert_eq!(
            record(Action::Next, &k, &settings),
            Recorded::Taken(Action::ToggleWindow)
        );
    }

    #[test]
    fn problems_are_explained() {
        assert_eq!(problem(&Recorded::Set("control+KeyY".into())), None);
        assert_eq!(problem(&Recorded::Clear), None);
        assert_eq!(problem(&Recorded::Cancel), None);
        assert_eq!(
            problem(&Recorded::CannotClear).as_deref(),
            Some("Это сочетание нельзя убрать")
        );
        assert_eq!(
            problem(&Recorded::NeedsModifier).as_deref(),
            Some("Нужна клавиша вместе с Ctrl, Alt, Shift или Win")
        );
        assert_eq!(
            problem(&Recorded::Taken(Action::Next)).as_deref(),
            Some("Уже назначено: Следующий трек")
        );
    }
}
