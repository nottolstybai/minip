//! Глобальная горячая клавиша: работает, даже когда окно скрыто.

use std::sync::{Arc, Mutex, PoisonError};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::{Error, Result};

/// Показать / скрыть плеер: Win+Y на Windows, ⌘Y на macOS.
pub const DEFAULT: &str = "super+KeyY";

type Handler = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

pub struct Hotkey {
    // Держит регистрацию сочетания в системе, пока жив.
    _manager: GlobalHotKeyManager,
    handler: Handler,
}

impl Hotkey {
    /// Зарегистрировать сочетание вида `super+KeyY`. Звать из главного потока, где идёт
    /// цикл событий окна: на Windows и macOS система шлёт нажатия туда.
    pub fn register(spec: &str) -> Result<Self> {
        let key: HotKey = spec
            .parse()
            .map_err(|_| Error::other(format!("Не понял сочетание «{spec}» из настроек")))?;
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| Error::other(format!("Горячие клавиши недоступны: {e}")))?;
        manager.register(key).map_err(|_| {
            Error::other(format!(
                "Сочетание {} занято другой программой",
                display(spec)
            ))
        })?;
        // Обработчик в global-hotkey ставится один раз за жизнь процесса: нажатие, пришедшее
        // раньше него, навсегда закрепляет «обработчика нет». Поэтому ставим его сразу,
        // а что делать, говорим потом через `on_press`; до этого нажатия теряются.
        let handler: Handler = Arc::default();
        let forward = handler.clone();
        let id = key.id();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.id() == id
                && e.state() == HotKeyState::Pressed
                && let Some(f) = &*forward.lock().unwrap_or_else(PoisonError::into_inner)
            {
                f();
            }
        }));
        Ok(Self {
            _manager: manager,
            handler,
        })
    }

    /// Что делать по нажатию. Зовётся из потока событий системы: только отправить сообщение.
    pub fn on_press(&self, f: impl Fn() + Send + 'static) {
        *self.handler.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(f));
    }
}

/// Сочетание по-человечески: `super+KeyY` → «Win+Y» (на Mac «⌘Y»).
pub fn display(spec: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let parts: Vec<String> = spec
        .split('+')
        .map(|p| {
            let p = p.trim();
            match p.to_ascii_lowercase().as_str() {
                "super" | "cmd" | "command" | "meta" => (if mac { "⌘" } else { "Win" }).into(),
                "control" | "ctrl" => (if mac { "⌃" } else { "Ctrl" }).into(),
                "alt" | "option" => (if mac { "⌥" } else { "Alt" }).into(),
                "shift" => (if mac { "⇧" } else { "Shift" }).into(),
                _ => p
                    .trim_start_matches("Key")
                    .trim_start_matches("Digit")
                    .to_string(),
            }
        })
        .collect();
    parts.join(if mac { "" } else { "+" })
}
