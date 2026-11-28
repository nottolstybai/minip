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

        let (rgba, size) = icon();
        let icon =
            Icon::from_rgba(rgba, size, size).map_err(|e| Error::other(format!("трей: {e}")))?;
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

/// Иконка 32×32: янтарный скруглённый квадрат с тремя тёмными полосками эквалайзера.
/// Рисуем сами, чтобы не тащить декодер PNG ради одной картинки.
fn icon() -> (Vec<u8>, u32) {
    const S: u32 = 32;
    const AMBER: [u8; 3] = [0xf2, 0xc1, 0x4e];
    const DARK: [u8; 3] = [0x18, 0x19, 0x1d];
    // Полоски: (левый x, высота), по центру по вертикали.
    const BARS: [(f32, f32); 3] = [(8.0, 10.0), (14.5, 18.0), (21.0, 12.0)];
    let (radius, half) = (8.0f32, S as f32 / 2.0);
    let mut rgba = Vec::with_capacity((S * S * 4) as usize);
    for y in 0..S {
        for x in 0..S {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Расстояние до скруглённого квадрата: снаружи > 0; край сглаживаем на пиксель.
            let (dx, dy) = (
                (px - half).abs() - (half - radius),
                (py - half).abs() - (half - radius),
            );
            let outside = (dx.max(0.0).hypot(dy.max(0.0)) - radius).clamp(-0.5, 0.5);
            let alpha = ((0.5 - outside) * 255.0) as u8;
            let bar = BARS
                .iter()
                .any(|&(bx, h)| px >= bx && px < bx + 3.0 && (py - half).abs() < h / 2.0);
            let [r, g, b] = if bar { DARK } else { AMBER };
            rgba.extend_from_slice(&[r, g, b, alpha]);
        }
    }
    (rgba, S)
}
