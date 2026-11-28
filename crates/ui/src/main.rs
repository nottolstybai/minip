//! minip на gpui: карточка поверх контроллера ядра.
//!
//! Ключи запуска — для замеров (`scripts/measure.ps1`), в обычной жизни не нужны:
//! `--pinned` — закрепить (окно не спрячется, когда фокус уйдёт), `--hidden` — не
//! показывать окно, `--wave` — сразу включить «Мою волну», `--full-fps` — 60 кадров
//! и в неактивном окне (gpui по умолчанию даёт ему около 30).

// Без консоли в release; в отладочной сборке она нужна для сообщений об ошибках.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod card;
mod host;
mod keys;
mod look;
mod platform;
mod views;

use std::borrow::Cow;
use std::time::Duration;

use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use minip_core::config;
use minip_core::single::{self, Claim};

use crate::card::Card;
use crate::host::Host;
use crate::look::{FONT, HEIGHT, WIDTH};

/// Как запустить карточку.
#[derive(Clone, Copy)]
pub struct Start {
    pub pinned: bool,
    pub hidden: bool,
    pub wave: bool,
    pub full_fps: bool,
}

fn main() {
    config::migrate_old_name();
    // Плеер уже запущен: он покажет своё окно, а нам делать нечего.
    match single::claim() {
        Ok(Claim::AlreadyRunning) => return,
        Ok(Claim::First) => {}
        Err(e) => eprintln!("minip: {e}"),
    }
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let start = Start {
        pinned: has("--pinned"),
        hidden: has("--hidden"),
        wave: has("--wave"),
        full_fps: has("--full-fps"),
    };

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        // Тема и привязки — один раз здесь: каждая их смена перерисовывает окна целиком.
        Theme::change(ThemeMode::Dark, None, cx);
        Theme::update(cx, |theme| {
            theme.font_family = FONT.into();
            // Каретка мигает только первые секунды после нажатия: мигание — это
            // перерисовка дважды в секунду, пока окно просто открыто.
            theme.cursor_blink = CursorBlink::blinking(Duration::from_millis(500))
                .with_idle_timeout(Duration::from_secs(5));
        });
        let onest = include_bytes!("../../app/assets/fonts/Onest.ttf");
        if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(onest)]) {
            eprintln!("minip: шрифт: {e}");
        }
        keys::bind(cx);

        let settings = config::load_settings();
        let host = cx.new(|cx| Host::new(&settings, !start.hidden, cx));

        let mut bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        bounds.origin.y = px(48.);
        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Без заголовка и рамки; PopUp на Windows — поверх всех окон и без кнопки
            // в панели задач.
            titlebar: None,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            // Покажем сами, когда поставим на место.
            show: false,
            app_id: Some(minip_core::APP_NAME.into()),
            ..Default::default()
        };
        if start.full_fps {
            options.inactive_frame_interval = None;
        }
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Card::new(start, settings, host, window, cx))
        });
        if let Err(e) = opened {
            eprintln!("minip: окно: {e}");
            cx.quit();
        }
    });
}
