//! Глобальные горячие клавиши: работают, даже когда окно скрыто.

use std::sync::{Mutex, Once, PoisonError};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::{Error, Result};

/// Показать / скрыть плеер: Win+Y на Windows, ⌘Y на macOS.
pub const DEFAULT: &str = "super+KeyY";

/// Что делает сочетание.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ToggleWindow,
    PlayPause,
    Next,
    Previous,
    Like,
    Dislike,
    VolumeUp,
    VolumeDown,
}

impl Action {
    pub const COUNT: usize = 8;
    pub const ALL: [Action; Action::COUNT] = [
        Action::ToggleWindow,
        Action::PlayPause,
        Action::Next,
        Action::Previous,
        Action::Like,
        Action::Dislike,
        Action::VolumeUp,
        Action::VolumeDown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::ToggleWindow => "Показать / скрыть",
            Action::PlayPause => "Пауза / продолжить",
            Action::Next => "Следующий трек",
            Action::Previous => "Предыдущий трек",
            Action::Like => "Лайк",
            Action::Dislike => "Дизлайк",
            Action::VolumeUp => "Громче",
            Action::VolumeDown => "Тише",
        }
    }

    /// Место в `ALL`: для массивов по действиям.
    pub fn index(self) -> usize {
        self as usize
    }
}

// Обработчик и сочетания — общие на процесс: global-hotkey ставит свой обработчик
// один раз за жизнь процесса (OnceCell), а нажатие, пришедшее раньше него, навсегда
// закрепляет «обработчика нет».
type Handler = Box<dyn Fn(Action) + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);
/// id зарегистрированного сочетания каждого действия, по [`Action::index`].
static IDS: Mutex<[Option<u32>; Action::COUNT]> = Mutex::new([None; Action::COUNT]);
static INSTALL: Once = Once::new();

/// Поставить обработчик global-hotkey, один раз и до первого сочетания.
fn install() {
    INSTALL.call_once(|| {
        GlobalHotKeyEvent::set_event_handler(Some(|e: GlobalHotKeyEvent| {
            if e.state() != HotKeyState::Pressed {
                return;
            }
            let ids = *IDS.lock().unwrap_or_else(PoisonError::into_inner);
            let action = Action::ALL
                .into_iter()
                .find(|a| ids[a.index()] == Some(e.id()));
            if let Some(action) = action
                && let Some(f) = &*HANDLER.lock().unwrap_or_else(PoisonError::into_inner)
            {
                f(action);
            }
        }));
    });
}

/// Глобальные сочетания, по одному на действие.
pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    keys: [Option<HotKey>; Action::COUNT],
}

impl Hotkeys {
    /// Звать из главного потока, где идёт цикл событий окна: на Windows и macOS
    /// система шлёт нажатия туда.
    pub fn new() -> Result<Self> {
        install();
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| Error::other(format!("Горячие клавиши недоступны: {e}")))?;
        Ok(Self {
            manager,
            keys: [None; Action::COUNT],
        })
    }

    /// Назначить действию сочетание вида `super+KeyY` или убрать его (`None`).
    /// Если новое не регистрируется, старое остаётся.
    pub fn set(&mut self, action: Action, spec: Option<&str>) -> Result<()> {
        let key = spec.map(parse).transpose()?;
        let i = action.index();
        if key == self.keys[i] {
            return Ok(());
        }
        if let Some(new) = key {
            self.manager.register(new).map_err(|e| {
                let shown = display(spec.unwrap_or_default());
                Error::other(match e {
                    global_hotkey::Error::AlreadyRegistered(_) => {
                        format!("Сочетание {shown} занято другой программой")
                    }
                    _ => format!("Сочетание {shown} назначить нельзя"),
                })
            })?;
        }
        if let Some(old) = self.keys[i].take() {
            let _ = self.manager.unregister(old);
        }
        self.keys[i] = key;
        IDS.lock().unwrap_or_else(PoisonError::into_inner)[i] = key.map(|k| k.id());
        Ok(())
    }

    pub fn is_set(&self, action: Action) -> bool {
        self.keys[action.index()].is_some()
    }

    /// Что делать по нажатию. Зовётся из потока событий системы: только отправить сообщение.
    pub fn on_press(&self, f: impl Fn(Action) + Send + 'static) {
        *HANDLER.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(f));
    }
}

fn parse(spec: &str) -> Result<HotKey> {
    spec.parse()
        .map_err(|_| Error::other(format!("Не понял сочетание «{spec}»")))
}

/// Одинаковы ли два сочетания (порядок и регистр в записи не важны).
pub fn same(a: &str, b: &str) -> bool {
    matches!((parse(a), parse(b)), (Ok(a), Ok(b)) if a == b)
}

/// Модификаторы нажатия, из которого записывается сочетание.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

/// Сами модификаторы основной клавишей не бывают.
const MODIFIER_KEYS: [&str; 11] = [
    "AltLeft",
    "AltRight",
    "ControlLeft",
    "ControlRight",
    "ShiftLeft",
    "ShiftRight",
    "SuperLeft",
    "SuperRight",
    "MetaLeft",
    "MetaRight",
    "CapsLock",
];

/// Сочетание из нажатия: `code` — физическая клавиша по W3C (`KeyY`, `Space`,
/// `ArrowRight`, `F13`…). None — такое сочетание отняло бы у всех программ обычный ввод.
pub fn from_press(mods: Mods, code: &str) -> Option<String> {
    from_press_on(mods, code, cfg!(target_os = "macos"))
}

fn from_press_on(mods: Mods, code: &str, mac: bool) -> Option<String> {
    if MODIFIER_KEYS.contains(&code) {
        return None;
    }
    // Нужен «настоящий» модификатор: Shift с буквой — это заглавная буква, а на Mac
    // ⌥ с буквой печатает символ (⌥P — π). Без модификатора годятся только F13–F24.
    let main = mods.ctrl || mods.logo || (mods.alt && !mac);
    let free_key = code
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| n >= 13);
    if !main && !free_key {
        return None;
    }
    let mut parts = Vec::with_capacity(5);
    for (on, name) in [
        (mods.ctrl, "control"),
        (mods.alt, "alt"),
        (mods.shift, "shift"),
        (mods.logo, "super"),
    ] {
        if on {
            parts.push(name);
        }
    }
    parts.push(code);
    let spec = parts.join("+");
    parse(&spec).is_ok().then_some(spec)
}

/// Подписи модификаторов Ctrl, Alt, Shift и Win в том порядке, в каком их пишут
/// (на Mac — ⌃⌥⇧⌘).
pub const MODIFIERS: [&str; 4] = modifiers_on(cfg!(target_os = "macos"));

const fn modifiers_on(mac: bool) -> [&'static str; 4] {
    if mac {
        ["⌃", "⌥", "⇧", "⌘"]
    } else {
        ["Ctrl", "Alt", "Shift", "Win"]
    }
}

/// Чего не хватает нажатию, из которого [`from_press`] не сделал сочетание.
pub const NEEDS_MODIFIER: &str = if cfg!(target_os = "macos") {
    "Нужна клавиша вместе с ⌘ или ⌃"
} else {
    "Нужна клавиша вместе с Ctrl, Alt или Win"
};

/// Сочетание по-человечески: `super+KeyY` → «Win+Y» (на Mac «⌘Y»).
pub fn display(spec: &str) -> String {
    display_on(spec, cfg!(target_os = "macos"))
}

/// Клавиши сочетания по-человечески: `super+KeyY` → ["Win", "Y"] (на Mac ["⌘", "Y"]).
pub fn keys(spec: &str) -> Vec<String> {
    keys_on(spec, cfg!(target_os = "macos"))
}

fn display_on(spec: &str, mac: bool) -> String {
    keys_on(spec, mac).join(if mac { "" } else { "+" })
}

fn keys_on(spec: &str, mac: bool) -> Vec<String> {
    let [ctrl, alt, shift, logo] = modifiers_on(mac);
    spec.split('+')
        .map(|p| {
            let p = p.trim();
            match p.to_ascii_lowercase().as_str() {
                "super" | "cmd" | "command" | "meta" => logo.into(),
                "control" | "ctrl" => ctrl.into(),
                "alt" | "option" => alt.into(),
                "shift" => shift.into(),
                "arrowleft" => "←".into(),
                "arrowright" => "→".into(),
                "arrowup" => "↑".into(),
                "arrowdown" => "↓".into(),
                _ => p
                    .trim_start_matches("Key")
                    .trim_start_matches("Digit")
                    .to_string(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL_ALT: Mods = Mods {
        ctrl: true,
        alt: true,
        shift: false,
        logo: false,
    };
    const SHIFT: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: true,
        logo: false,
    };
    const ALT: Mods = Mods {
        ctrl: false,
        alt: true,
        shift: false,
        logo: false,
    };

    #[test]
    fn a_recorded_press_round_trips() {
        let spec = from_press_on(CTRL_ALT, "ArrowRight", false).unwrap();
        assert!(same(&spec, "alt+control+ArrowRight"), "{spec}");
        assert!(!same(&spec, "control+ArrowRight"));
        assert!(from_press_on(Mods::default(), "F13", false).is_some());
    }

    #[test]
    fn presses_that_would_steal_typing_are_refused() {
        // Без модификатора, Shift+буква (заглавная), сам модификатор, AltGr.
        assert_eq!(from_press_on(Mods::default(), "KeyY", false), None);
        assert_eq!(from_press_on(SHIFT, "KeyA", false), None);
        assert_eq!(from_press_on(CTRL_ALT, "AltRight", false), None);
        assert_eq!(from_press_on(SHIFT, "CapsLock", false), None);
        // На Mac ⌥ с буквой печатает символ, на Windows Alt — нормальный модификатор.
        assert_eq!(from_press_on(ALT, "KeyP", true), None);
        assert!(from_press_on(ALT, "KeyP", false).is_some());
    }

    #[test]
    fn display_is_readable_on_both_systems() {
        assert_eq!(
            display_on("control+alt+shift+KeyP", false),
            "Ctrl+Alt+Shift+P"
        );
        assert_eq!(display_on("control+alt+shift+KeyP", true), "⌃⌥⇧P");
        assert_eq!(display_on("super+KeyY", false), "Win+Y");
        assert_eq!(display_on("super+KeyY", true), "⌘Y");
        assert_eq!(display_on("control+ArrowRight", false), "Ctrl+→");
        // Чипы — по клавишам, а не по строке: на Mac в ней нет «+».
        assert_eq!(keys_on("super+KeyY", true), ["⌘", "Y"]);
    }
}
