//! Иконка в трее (Windows) и в строке меню (macOS): плеер живёт там, пока окно скрыто.

use std::sync::{Arc, Mutex, PoisonError};

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Клик по иконке или «Показать / скрыть» в меню.
    Toggle,
    Settings,
    Quit,
}

type Handler = Arc<Mutex<Option<Box<dyn Fn(TrayAction) + Send>>>>;

pub struct Tray {
    _icon: TrayIcon,
    handler: Handler,
}

impl Tray {
    /// Звать из главного потока после запуска цикла событий окна (на macOS иначе иконка
    /// не появится).
    pub fn new() -> Result<Self> {
        let toggle = MenuItem::new("Показать / скрыть", true, None);
        let settings = MenuItem::new("Настройки", true, None);
        let quit = MenuItem::new("Выход", true, None);
        let menu = Menu::new();
        menu.append_items(&[&toggle, &settings, &PredefinedMenuItem::separator(), &quit])
            .map_err(|e| Error::other(format!("трей: {e}")))?;

        // Обработчики, как и у горячих клавиш, ставятся один раз за жизнь процесса:
        // ставим сразу, а что делать, говорим потом через `on_action`.
        let handler: Handler = Arc::default();
        let send = {
            let handler = handler.clone();
            move |a: TrayAction| {
                if let Some(f) = &*handler.lock().unwrap_or_else(PoisonError::into_inner) {
                    f(a);
                }
            }
        };
        let ids: [(MenuId, TrayAction); 3] = [
            (toggle.id().clone(), TrayAction::Toggle),
            (settings.id().clone(), TrayAction::Settings),
            (quit.id().clone(), TrayAction::Quit),
        ];
        let on_menu = send.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            if let Some((_, a)) = ids.iter().find(|(id, _)| *id == e.id) {
                on_menu(*a);
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                send(TrayAction::Toggle);
            }
        }));

        let icon = Icon::from_rgba(crate::brand::icon(32), 32, 32)
            .map_err(|e| Error::other(format!("трей: {e}")))?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            // Левый клик показывает окно, меню — по правому.
            .with_menu_on_left_click(false)
            .with_tooltip(crate::APP_NAME)
            .with_icon(icon)
            .build()
            .map_err(|e| Error::other(format!("трей: {e}")))?;
        Ok(Self {
            _icon: tray,
            handler,
        })
    }

    /// Что делать по действию в трее. Зовётся из потока событий системы: только
    /// отправить сообщение.
    pub fn on_action(&self, f: impl Fn(TrayAction) + Send + 'static) {
        *self.handler.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(f));
    }
}
