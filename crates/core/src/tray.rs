//! Иконка в трее (Windows) и в строке меню (macOS): плеер живёт там, пока окно скрыто.

use std::sync::{Arc, Mutex, Once, PoisonError};

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{Error, Result};

/// Сторона значка в пикселях. В строке меню macOS он 18 точек — 36 пикселей на Retina.
const ICON: u32 = if cfg!(target_os = "macos") { 36 } else { 32 };

/// Что сделали с иконкой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Клик по иконке: показать или спрятать окно.
    Toggle,
    /// «Показать» в меню. Пока меню открыто, окно уже спрятано (оно потеряло фокус),
    /// поэтому пункт только показывает.
    Show,
    Settings,
    Quit,
}

/// Что делать по действию. Общее на процесс: обработчик иконки в tray-icon ставится
/// один раз за жизнь процесса (OnceLock), так что и наш — один, а не по экземпляру.
type Handler = Box<dyn Fn(TrayAction) + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);
/// Пункты текущего меню.
static ITEMS: Mutex<Vec<(MenuId, TrayAction)>> = Mutex::new(Vec::new());
static INSTALL: Once = Once::new();

fn send(a: TrayAction) {
    if let Some(f) = &*HANDLER.lock().unwrap_or_else(PoisonError::into_inner) {
        f(a);
    }
}

/// Поставить обработчики один раз, до создания иконки: событие, пришедшее раньше
/// обработчика, у tray-icon закрепляет «обработчика нет» навсегда. Обработчик меню
/// у muda можно заменить, но тогда другое меню (например, меню программы на macOS)
/// перехватило бы наше — поэтому тоже ставим один раз и сверяем пункты по id.
fn install() {
    INSTALL.call_once(|| {
        MenuEvent::set_event_handler(Some(Arc::new(|e: MenuEvent| {
            let action = ITEMS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .find(|(id, _)| *id == e.id)
                .map(|(_, a)| *a);
            if let Some(a) = action {
                send(a);
            }
        })));
        TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                send(TrayAction::Toggle);
            }
        }));
    });
}

pub struct Tray {
    _icon: TrayIcon,
}

impl Tray {
    /// Звать из главного потока после запуска цикла событий окна (на macOS иначе иконка
    /// не появится).
    pub fn new() -> Result<Self> {
        install();
        let show = MenuItem::new("Показать", true, None);
        let settings = MenuItem::new("Настройки", true, None);
        let quit = MenuItem::new("Выход", true, None);
        let menu = Menu::new();
        menu.append_items(&[&show, &settings, &PredefinedMenuItem::separator(), &quit])
            .map_err(fail)?;
        *ITEMS.lock().unwrap_or_else(PoisonError::into_inner) = vec![
            (show.id().clone(), TrayAction::Show),
            (settings.id().clone(), TrayAction::Settings),
            (quit.id().clone(), TrayAction::Quit),
        ];
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            // Левый клик показывает окно, меню — по правому.
            .with_menu_on_left_click(false)
            .with_tooltip(crate::APP_NAME);
        // В строке меню macOS — шаблон: система красит его под светлую или тёмную строку.
        #[cfg(target_os = "macos")]
        let tray = tray.with_icon_templated(icon(crate::brand::template(ICON))?);
        #[cfg(not(target_os = "macos"))]
        let tray = tray.with_icon(icon(crate::brand::icon(ICON))?);
        let tray = tray.build().map_err(fail)?;
        Ok(Self { _icon: tray })
    }

    /// Что делать по действию в трее. Зовётся из потока событий системы: только
    /// отправить сообщение.
    pub fn on_action(&self, f: impl Fn(TrayAction) + Send + 'static) {
        *HANDLER.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(f));
    }
}

fn icon(rgba: Vec<u8>) -> Result<Icon> {
    Icon::from_rgba(rgba, ICON, ICON).map_err(fail)
}

fn fail(e: impl std::fmt::Display) -> Error {
    Error::other(format!("трей: {e}"))
}
