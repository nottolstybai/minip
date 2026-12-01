//! Сочетания клавиш карточки: какое нажатие какую команду запускает.
//!
//! По умолчанию — раскладка из брифа, на Mac — своя (`MAC`). Любое можно
//! переназначить в палитре (Ctrl+K, Enter на строке команды); свои хранятся
//! в настройках (`Settings::keys`). Работают они, только пока карточка в фокусе, —
//! в отличие от глобальных сочетаний (`hotkeys.rs`), которые ловит система.

use std::collections::BTreeMap;

use gpui_kit::Keystroke;
use minip_core::hotkey;
use minip_core::visual::EffectKind;

use crate::commands::{self, Cmd};

/// Нажатие: модификаторы и клавиша, как её называет gpui («l», «right», «space», «f5»).
/// Буквы gpui отдаёт латинскими при любой раскладке, поэтому Ctrl+L работает и в русской.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Win, на Mac — ⌘.
    pub win: bool,
    pub key: String,
}

/// Как Win (⌘) записан в настройках.
const WIN: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "win"
};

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
                "win" | "cmd" => combo.win = true,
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
            words.push(WIN);
        }
        words.push(&self.key);
        words.join(" ")
    }

    /// Клавиши для чипов в палитре: ["Ctrl", "Alt", "L"], на Mac ["⌃", "⌥", "L"].
    pub fn chips(&self) -> Vec<String> {
        let [ctrl, alt, shift, win] = hotkey::MODIFIERS;
        let mut chips = Vec::with_capacity(5);
        for (on, name) in [
            (self.ctrl, ctrl),
            (self.alt, alt),
            (self.shift, shift),
            (self.win, win),
        ] {
            if on {
                chips.push(name.to_string());
            }
        }
        chips.push(key_label(&self.key));
        chips
    }

    /// Есть Ctrl, Alt или Win (⌃, ⌥ или ⌘).
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.win
    }

    /// F1–F24: их можно назначить и без модификатора.
    fn is_function_key(&self) -> bool {
        self.key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n))
    }
}

/// Как клавиша подписана на чипе.
fn key_label(key: &str) -> String {
    let label = match key {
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
        _ => return key.to_uppercase(),
    };
    label.to_string()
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
        Cmd::Lyrics => "lyrics",
        Cmd::Pin => "pin",
        Cmd::Hide => "hide",
        Cmd::Quit => "quit",
        Cmd::NextEffect => "next_effect",
        Cmd::PrevEffect => "prev_effect",
        Cmd::Effect(kind) => match kind {
            EffectKind::Equalizer => "effect_equalizer",
            EffectKind::Silhouette => "effect_silhouette",
            EffectKind::Scope => "effect_scope",
        },
        Cmd::Logout => "logout",
    }
}

/// Сочетания по умолчанию и занятые строкой ввода — у каждой системы свои.
#[derive(Debug)]
struct Layout {
    defaults: &'static [(Cmd, &'static str)],
    /// Заняты палитрой и правкой текста в строке ввода.
    reserved: &'static [&'static str],
    /// ⌥ с буквой или знаком печатает символ (macOS): такое нажатие — ввод, а не сочетание.
    alt_types: bool,
}

/// Раскладка из брифа.
const WINDOWS: Layout = Layout {
    defaults: &[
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
        (Cmd::Lyrics, "ctrl t"),
    ],
    reserved: &[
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
    ],
    alt_types: false,
};

/// ⌘ вместо Ctrl; треки, громкость и перемотка — как в Музыке, а ⌥ со стрелками
/// остаётся строке ввода: по словам. ⌘Q — выход: меню у плеера нет.
const MAC: Layout = Layout {
    defaults: &[
        (Cmd::Toggle, "space"),
        (Cmd::Next, "cmd right"),
        (Cmd::Prev, "cmd left"),
        (Cmd::SeekForward, "cmd shift right"),
        (Cmd::SeekBack, "cmd shift left"),
        (Cmd::Shuffle, "cmd s"),
        (Cmd::VolumeUp, "cmd up"),
        (Cmd::VolumeDown, "cmd down"),
        (Cmd::Like, "cmd l"),
        (Cmd::Dislike, "cmd d"),
        (Cmd::Pin, "cmd p"),
        (Cmd::Lyrics, "cmd t"),
        (Cmd::Quit, "cmd q"),
    ],
    reserved: &[
        "cmd k",
        "cmd ,",
        "cmd a",
        "cmd c",
        "cmd v",
        "cmd x",
        "cmd z",
        "cmd shift z",
        "alt left",
        "alt right",
        "alt backspace",
        "alt delete",
        "cmd backspace",
        "cmd delete",
        "ctrl a",
        "ctrl e",
    ],
    alt_types: true,
};

const LAYOUT: &Layout = if cfg!(target_os = "macos") {
    &MAC
} else {
    &WINDOWS
};

impl Layout {
    /// Нажатие не печатает в строку ввода.
    fn modifies(&self, combo: &Combo) -> bool {
        let typed = self.alt_types
            && combo.alt
            && !combo.ctrl
            && !combo.win
            && combo.key.chars().count() == 1;
        combo.has_modifier() && !typed
    }

    fn reserves(&self, combo: &Combo) -> bool {
        self.reserved
            .iter()
            .any(|text| Combo::parse(text).as_ref() == Some(combo))
    }
}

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

/// Почему сочетание не назначить.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Клавиша самой карточки (↓, Esc, Tab).
    Fixed,
    /// Без модификатора клавиша печатала бы в строку ввода.
    NeedsModifier,
    /// Занято палитрой или правкой текста.
    Reserved,
    /// Уже у другой команды.
    Taken(Cmd),
}

impl Problem {
    /// Почему не вышло — для строки палитры.
    pub fn text(&self) -> String {
        match self {
            Problem::Fixed => "Эту клавишу не переназначить".into(),
            Problem::NeedsModifier => hotkey::NEEDS_MODIFIER.into(),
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
    /// Без неизменяемых (`fixed`): у них свои привязки gpui.
    map: Vec<(Cmd, Combo)>,
    layout: &'static Layout,
}

impl Bindings {
    /// `saved` — `Settings::keys`: id команды → сочетание; пустая строка — убрано,
    /// испорченное — по умолчанию.
    pub fn load(saved: &BTreeMap<String, String>) -> Self {
        Self::load_for(saved, LAYOUT)
    }

    fn load_for(saved: &BTreeMap<String, String>, layout: &'static Layout) -> Self {
        let map = layout
            .defaults
            .iter()
            .filter_map(|&(cmd, text)| Some((cmd, Combo::parse(text)?)))
            .collect();
        let mut bindings = Self { map, layout };
        for entry in commands::entries(&commands::State::default()) {
            let cmd = entry.cmd;
            if fixed(cmd).is_some() {
                continue;
            }
            let Some(text) = saved.get(id(cmd)) else {
                continue;
            };
            if text.trim().is_empty() {
                bindings.set(cmd, None);
            } else if let Some(combo) = Combo::parse(text) {
                bindings.set(cmd, Some(combo));
            }
        }
        bindings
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
        if !self.layout.modifies(combo) && !combo.is_function_key() && !space {
            return Err(Problem::NeedsModifier);
        }
        if self.layout.reserves(combo) {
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

    use minip_core::hotkey::MODIFIERS;
    use minip_core::visual::EffectKind;

    use super::{Bindings, Combo, MAC, Problem, WINDOWS, id};
    use crate::commands::{self, Cmd};

    fn combo(text: &str) -> Combo {
        Combo::parse(text).unwrap()
    }

    fn windows(saved: &BTreeMap<String, String>) -> Bindings {
        Bindings::load_for(saved, &WINDOWS)
    }

    #[test]
    fn combos_round_trip_and_show_as_chips() {
        let [ctrl, alt, shift, _] = MODIFIERS;
        let c = combo("ctrl shift l");
        assert!(c.ctrl && c.shift && !c.alt && !c.win);
        assert_eq!(c.text(), "ctrl shift l");
        assert_eq!(c.chips(), [ctrl, shift, "L"]);
        assert_eq!(combo("alt right").chips(), [alt, "→"]);
        assert_eq!(combo("space").chips(), ["Space"]);
        assert_eq!(combo("cmd l"), combo("win l"));
        assert_eq!(Combo::parse("hyper l"), None);
        assert_eq!(Combo::parse(""), None);
    }

    #[test]
    fn defaults_follow_the_brief() {
        let b = windows(&BTreeMap::new());
        assert_eq!(b.find(&combo("ctrl l")), Some(Cmd::Like));
        assert_eq!(b.find(&combo("alt right")), Some(Cmd::Next));
        assert_eq!(b.find(&combo("space")), Some(Cmd::Toggle));
        assert_eq!(b.get(Cmd::Own), Some(combo("down")));
        assert_eq!(b.find(&combo("down")), None, "↓ работает своей привязкой");
        assert_eq!(b.get(Cmd::Wave), None);
    }

    #[test]
    fn mac_takes_cmd_and_leaves_option_to_typing() {
        let b = Bindings::load_for(&BTreeMap::new(), &MAC);
        assert_eq!(b.find(&combo("cmd l")), Some(Cmd::Like));
        assert_eq!(b.find(&combo("cmd right")), Some(Cmd::Next));
        assert_eq!(b.find(&combo("cmd q")), Some(Cmd::Quit));
        assert_eq!(b.find(&combo("alt right")), None);
        // ⌥ с буквой печатает символ, ⌥ со стрелкой — нет; ⌥← — по словам в строке.
        assert_eq!(
            b.check(Cmd::Wave, &combo("alt w")),
            Err(Problem::NeedsModifier)
        );
        assert_eq!(b.check(Cmd::Wave, &combo("alt up")), Ok(()));
        assert_eq!(
            b.check(Cmd::Wave, &combo("alt left")),
            Err(Problem::Reserved)
        );
        assert_eq!(b.check(Cmd::Wave, &combo("cmd c")), Err(Problem::Reserved));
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
        let b = windows(&saved);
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
        let b = windows(&BTreeMap::new());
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
        assert_eq!(
            b.get(Cmd::PrevEffect).unwrap().chips(),
            [MODIFIERS[2], "Tab"]
        );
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
        let mut b = windows(&BTreeMap::new());
        b.set(Cmd::Like, Some(combo("ctrl h")));
        assert_eq!(b.find(&combo("ctrl h")), Some(Cmd::Like));
        assert_eq!(b.find(&combo("ctrl l")), None);
        b.set(Cmd::Like, None);
        assert_eq!(b.get(Cmd::Like), None);
    }
}
