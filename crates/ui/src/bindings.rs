//! Сочетания клавиш карточки: какое нажатие какую команду запускает.
//!
//! По умолчанию — раскладка из брифа. Любое можно переназначить в палитре (Ctrl+K,
//! Enter на строке команды); свои хранятся в настройках (`Settings::keys`). Работают
//! они, только пока карточка в фокусе, — в отличие от глобальных сочетаний
//! (`hotkeys.rs`), которые ловит система.

use std::collections::BTreeMap;

use gpui_kit::Keystroke;
use minip_core::visual::EffectKind;

use crate::commands::{self, Cmd};

/// Нажатие: модификаторы и клавиша, как её называет gpui («l», «right», «space», «f5»).
/// Буквы gpui отдаёт латинскими при любой раскладке, поэтому Ctrl+L работает и в русской.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: String,
}

impl Combo {
    pub fn from_keystroke(k: &Keystroke) -> Self {
        Self {
            ctrl: k.modifiers.control,
            alt: k.modifiers.alt,
            shift: k.modifiers.shift,
            win: k.modifiers.platform,
            key: k.key.to_lowercase(),
        }
    }

    /// Из настроек: слова через пробел, последнее — клавиша: «ctrl shift l».
    pub fn parse(text: &str) -> Option<Self> {
        let mut words: Vec<&str> = text.split_whitespace().collect();
        let key = words.pop()?.to_lowercase();
        let mut combo = Self {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            key,
        };
        for word in words {
            match word {
                "ctrl" => combo.ctrl = true,
                "alt" => combo.alt = true,
                "shift" => combo.shift = true,
                "win" => combo.win = true,
                _ => return None,
            }
        }
        Some(combo)
    }

    /// Для настроек: обратное к [`Combo::parse`].
    pub fn text(&self) -> String {
        let mut words: Vec<&str> = Vec::with_capacity(5);
        if self.ctrl {
            words.push("ctrl");
        }
        if self.alt {
            words.push("alt");
        }
        if self.shift {
            words.push("shift");
        }
        if self.win {
            words.push("win");
        }
        words.push(&self.key);
        words.join(" ")
    }

    /// Клавиши для чипов в палитре: ["Ctrl", "Alt", "L"].
    pub fn chips(&self) -> Vec<String> {
        let mut chips = Vec::with_capacity(5);
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ] {
            if on {
                chips.push(name.to_string());
            }
        }
        chips.push(key_label(&self.key));
        chips
    }

    /// Есть Ctrl, Alt или Win: такое нажатие не печатает в строку ввода.
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.win
    }

    fn is_function_key(&self) -> bool {
        self.key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n))
    }
}

/// Как клавиша подписана на чипе.
fn key_label(key: &str) -> String {
    let named = match key {
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "space" => "Space",
        "escape" => "Esc",
        "enter" => "Enter",
        "backspace" => "Backspace",
        "delete" => "Del",
        "insert" => "Ins",
        "tab" => "Tab",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    key.to_uppercase()
}

/// Имя команды в настройках: не меняется, даже если поменяется название.
pub fn id(cmd: Cmd) -> &'static str {
    match cmd {
        Cmd::Toggle => "toggle",
        Cmd::Next => "next",
        Cmd::Prev => "prev",
        Cmd::SeekForward => "seek_forward",
        Cmd::SeekBack => "seek_back",
        Cmd::Shuffle => "shuffle",
        Cmd::VolumeUp => "volume_up",
        Cmd::VolumeDown => "volume_down",
        Cmd::Like => "like",
        Cmd::Dislike => "dislike",
        Cmd::Own => "own",
        Cmd::Wave => "wave",
        Cmd::Liked => "liked",
        Cmd::Pin => "pin",
        Cmd::Hide => "hide",
        Cmd::Quit => "quit",
        Cmd::NextEffect => "next_effect",
        Cmd::PrevEffect => "prev_effect",
        Cmd::Effect(kind) => match kind {
            EffectKind::Equalizer => "effect_equalizer",
            EffectKind::Silhouette => "effect_silhouette",
            EffectKind::Scope => "effect_scope",
            // Этих в карточке нет, но имя у команды должно быть своё у каждой.
            EffectKind::Bars => "effect_bars",
            EffectKind::Mirror => "effect_mirror",
            EffectKind::Particles => "effect_particles",
        },
        Cmd::Logout => "logout",
    }
}

/// Раскладка по умолчанию — из брифа.
const DEFAULTS: [(Cmd, &str); 11] = [
    (Cmd::Toggle, "space"),
    (Cmd::Next, "alt right"),
    (Cmd::Prev, "alt left"),
    (Cmd::SeekForward, "alt shift right"),
    (Cmd::SeekBack, "alt shift left"),
    (Cmd::Shuffle, "ctrl s"),
    (Cmd::VolumeUp, "alt up"),
    (Cmd::VolumeDown, "alt down"),
    (Cmd::Like, "ctrl l"),
    (Cmd::Dislike, "ctrl d"),
    (Cmd::Pin, "ctrl p"),
];

/// Клавиши, на которых держится сама карточка: их не переназначить. Срабатывают они
/// не через эту таблицу, а привязками в `keys.rs`.
pub fn fixed(cmd: Cmd) -> Option<&'static str> {
    match cmd {
        Cmd::Own => Some("down"),
        Cmd::Hide => Some("escape"),
        Cmd::NextEffect => Some("tab"),
        Cmd::PrevEffect => Some("shift tab"),
        _ => None,
    }
}

/// Заняты палитрой и правкой текста в строке ввода.
const RESERVED: [&str; 14] = [
    "ctrl k",
    "ctrl ,",
    "ctrl a",
    "ctrl c",
    "ctrl v",
    "ctrl x",
    "ctrl z",
    "ctrl y",
    "ctrl left",
    "ctrl right",
    "ctrl backspace",
    "ctrl delete",
    "ctrl home",
    "ctrl end",
];

/// Почему сочетание не назначить.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Клавиша самой карточки (↓, Esc, Tab).
    Fixed,
    /// Без Ctrl, Alt или Win клавиша печатала бы в строку ввода.
    NeedsModifier,
    /// Занято палитрой или правкой текста.
    Reserved,
    /// Уже у другой команды.
    Taken(Cmd),
}

impl Problem {
    pub fn text(&self) -> String {
        match self {
            Problem::Fixed => "Эту клавишу не переназначить".into(),
            Problem::NeedsModifier => "Нужна клавиша вместе с Ctrl, Alt или Win".into(),
            Problem::Reserved => "Это сочетание занято палитрой или строкой ввода".into(),
            Problem::Taken(cmd) => format!("Уже назначено: {}", name(*cmd)),
        }
    }
}

/// Название команды для сообщений — то, что в палитре.
fn name(cmd: Cmd) -> &'static str {
    commands::entries(&commands::State::default())
        .into_iter()
        .find(|e| e.cmd == cmd)
        .map_or("другой команде", |e| e.name)
}

/// Сочетания карточки: по умолчанию и свои из настроек.
#[derive(Debug, Clone)]
pub struct Bindings {
    map: Vec<(Cmd, Combo)>,
}

impl Bindings {
    /// `saved` — `Settings::keys`: id команды → сочетание; пустая строка — убрано.
    pub fn load(saved: &BTreeMap<String, String>) -> Self {
        let mut map: Vec<(Cmd, Combo)> = DEFAULTS
            .iter()
            .filter_map(|&(cmd, text)| Some((cmd, Combo::parse(text)?)))
            .collect();
        for entry in commands::entries(&commands::State::default()) {
            let cmd = entry.cmd;
            let Some(text) = saved.get(id(cmd)) else {
                continue;
            };
            if fixed(cmd).is_some() {
                continue;
            }
            if text.trim().is_empty() {
                map.retain(|(c, _)| *c != cmd);
            } else if let Some(combo) = Combo::parse(text) {
                map.retain(|(c, _)| *c != cmd);
                map.push((cmd, combo));
            }
        }
        Self { map }
    }

    /// Сочетание команды, включая неизменяемые; None — не назначено.
    pub fn get(&self, cmd: Cmd) -> Option<Combo> {
        if let Some(text) = fixed(cmd) {
            return Combo::parse(text);
        }
        self.map
            .iter()
            .find(|(c, _)| *c == cmd)
            .map(|(_, combo)| combo.clone())
    }

    /// Какая команда на этом нажатии. Неизменяемые сюда не входят.
    pub fn find(&self, combo: &Combo) -> Option<Cmd> {
        self.map
            .iter()
            .find(|(_, c)| c == combo)
            .map(|(cmd, _)| *cmd)
    }

    /// Можно ли дать команде `cmd` это сочетание.
    pub fn check(&self, cmd: Cmd, combo: &Combo) -> Result<(), Problem> {
        if fixed(cmd).is_some() {
            return Err(Problem::Fixed);
        }
        let space = combo.key == "space" && !combo.has_modifier();
        if !combo.has_modifier() && !combo.is_function_key() && !space {
            return Err(Problem::NeedsModifier);
        }
        if RESERVED.contains(&combo.text().as_str()) {
            return Err(Problem::Reserved);
        }
        match self.find(combo) {
            Some(other) if other != cmd => Err(Problem::Taken(other)),
            _ => Ok(()),
        }
    }

    /// Назначить (None — убрать). Проверка — заранее, в [`Bindings::check`].
    pub fn set(&mut self, cmd: Cmd, combo: Option<Combo>) {
        self.map.retain(|(c, _)| *c != cmd);
        if let Some(combo) = combo {
            self.map.push((cmd, combo));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use minip_core::visual::EffectKind;

    use super::{Bindings, Combo, Problem, id};
    use crate::commands::{self, Cmd};

    fn combo(text: &str) -> Combo {
        Combo::parse(text).unwrap()
    }

    #[test]
    fn combos_round_trip_and_show_as_chips() {
        let c = combo("ctrl shift l");
        assert!(c.ctrl && c.shift && !c.alt && !c.win);
        assert_eq!(c.text(), "ctrl shift l");
        assert_eq!(c.chips(), ["Ctrl", "Shift", "L"]);
        assert_eq!(combo("alt right").chips(), ["Alt", "→"]);
        assert_eq!(combo("space").chips(), ["Space"]);
        assert_eq!(Combo::parse("hyper l"), None);
        assert_eq!(Combo::parse(""), None);
    }

    #[test]
    fn defaults_follow_the_brief() {
        let b = Bindings::load(&BTreeMap::new());
        assert_eq!(b.find(&combo("ctrl l")), Some(Cmd::Like));
        assert_eq!(b.find(&combo("alt right")), Some(Cmd::Next));
        assert_eq!(b.find(&combo("space")), Some(Cmd::Toggle));
        assert_eq!(b.get(Cmd::Own), Some(combo("down")));
        assert_eq!(b.find(&combo("down")), None, "↓ работает своей привязкой");
        assert_eq!(b.get(Cmd::Wave), None);
    }

    #[test]
    fn saved_keys_override_remove_or_are_ignored() {
        let saved = BTreeMap::from([
            (id(Cmd::Like).to_string(), "ctrl h".to_string()),
            (id(Cmd::Dislike).to_string(), String::new()),
            (id(Cmd::Wave).to_string(), "alt w".to_string()),
            (id(Cmd::Pin).to_string(), "nonsense key here".to_string()),
            (id(Cmd::Hide).to_string(), "ctrl q".to_string()),
        ]);
        let b = Bindings::load(&saved);
        assert_eq!(b.get(Cmd::Like), Some(combo("ctrl h")));
        assert_eq!(b.find(&combo("ctrl l")), None);
        assert_eq!(b.get(Cmd::Dislike), None, "пустая строка — убрано");
        assert_eq!(b.get(Cmd::Wave), Some(combo("alt w")));
        assert_eq!(
            b.get(Cmd::Pin),
            Some(combo("ctrl p")),
            "испорчено — по умолчанию"
        );
        assert_eq!(
            b.get(Cmd::Hide),
            Some(combo("escape")),
            "Esc не переназначить"
        );
    }

    #[test]
    fn checks_explain_what_is_wrong() {
        let b = Bindings::load(&BTreeMap::new());
        assert_eq!(b.check(Cmd::Like, &combo("ctrl h")), Ok(()));
        assert_eq!(
            b.check(Cmd::Like, &combo("ctrl l")),
            Ok(()),
            "своё же — можно"
        );
        assert_eq!(b.check(Cmd::Like, &combo("f5")), Ok(()));
        assert_eq!(b.check(Cmd::Toggle, &combo("space")), Ok(()));
        assert_eq!(b.check(Cmd::Like, &combo("h")), Err(Problem::NeedsModifier));
        assert_eq!(
            b.check(Cmd::Like, &combo("shift h")),
            Err(Problem::NeedsModifier)
        );
        assert_eq!(b.check(Cmd::Like, &combo("ctrl k")), Err(Problem::Reserved));
        assert_eq!(b.check(Cmd::Like, &combo("ctrl c")), Err(Problem::Reserved));
        assert_eq!(
            b.check(Cmd::Like, &combo("ctrl s")),
            Err(Problem::Taken(Cmd::Shuffle))
        );
        assert_eq!(b.check(Cmd::Own, &combo("ctrl o")), Err(Problem::Fixed));
        assert!(
            Problem::Taken(Cmd::Shuffle)
                .text()
                .starts_with("Уже назначено: ")
        );
    }

    #[test]
    fn tab_switches_effects_and_cannot_be_rebound() {
        let saved = BTreeMap::from([(id(Cmd::NextEffect).to_string(), "ctrl e".to_string())]);
        let b = Bindings::load(&saved);
        assert_eq!(b.get(Cmd::NextEffect), Some(combo("tab")));
        assert_eq!(b.get(Cmd::PrevEffect), Some(combo("shift tab")));
        assert_eq!(b.get(Cmd::PrevEffect).unwrap().chips(), ["Shift", "Tab"]);
        assert_eq!(b.find(&combo("tab")), None, "Tab работает своей привязкой");
        assert_eq!(b.find(&combo("ctrl e")), None);
        assert_eq!(
            b.check(Cmd::NextEffect, &combo("ctrl e")),
            Err(Problem::Fixed)
        );
    }

    #[test]
    fn an_effect_gets_a_shortcut_only_when_asked() {
        let silhouette = Cmd::Effect(EffectKind::Silhouette);
        assert_eq!(Bindings::load(&BTreeMap::new()).get(silhouette), None);
        let saved = BTreeMap::from([(id(silhouette).to_string(), "alt 2".to_string())]);
        let b = Bindings::load(&saved);
        assert_eq!(b.find(&combo("alt 2")), Some(silhouette));
        assert_eq!(id(silhouette), "effect_silhouette");
    }

    #[test]
    fn every_command_has_its_own_id() {
        let ids: Vec<&str> = commands::entries(&commands::State::default())
            .into_iter()
            .map(|e| id(e.cmd))
            .collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "{ids:?}");
    }

    #[test]
    fn set_moves_and_clears() {
        let mut b = Bindings::load(&BTreeMap::new());
        b.set(Cmd::Like, Some(combo("ctrl h")));
        assert_eq!(b.find(&combo("ctrl h")), Some(Cmd::Like));
        assert_eq!(b.find(&combo("ctrl l")), None);
        b.set(Cmd::Like, None);
        assert_eq!(b.get(Cmd::Like), None);
    }
}
