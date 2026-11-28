//! Глобальная горячая клавиша: работает, даже когда окно скрыто.

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::{Error, Result};

/// Показать / скрыть плеер: Win+Y на Windows, ⌘Y на macOS.
pub const DEFAULT: &str = "super+KeyY";

pub struct Hotkey {
    // Держит регистрацию сочетания в системе, пока жив.
    _manager: GlobalHotKeyManager,
    key: HotKey,
}

impl Hotkey {
    /// Зарегистрировать сочетание вида `super+KeyY`. Звать из главного потока, где идёт
    /// цикл событий окна: на Windows и macOS система шлёт нажатия туда.
    pub fn register(spec: &str) -> Result<Self> {
        let key: HotKey = spec
            .parse()
            .map_err(|e| Error::other(format!("сочетание «{spec}»: {e}")))?;
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| Error::other(format!("горячие клавиши: {e}")))?;
        manager
            .register(key)
            .map_err(|e| Error::other(format!("сочетание «{spec}» занято: {e}")))?;
        Ok(Self {
            _manager: manager,
            key,
        })
    }

    /// Что делать по нажатию. Зовётся из потока событий системы: только отправить сообщение.
    pub fn on_press(&self, f: impl Fn() + Send + Sync + 'static) {
        let id = self.key.id();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.id() == id && e.state() == HotKeyState::Pressed {
                f();
            }
        }));
    }
}
