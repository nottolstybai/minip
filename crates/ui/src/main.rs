//! minip на gpui: карточка поверх контроллера ядра.
//!
//! Ключи запуска — для замеров (`scripts/measure.ps1`), в обычной жизни не нужны:
//! `--pinned` — закрепить (окно не спрячется, когда фокус уйдёт), `--hidden` — не
//! показывать окно, `--wave` — сразу включить «Мою волну» (волна шлёт Яндексу отзывы
//! и меняет рекомендации; для замеров лучше `--liked` — «Мне нравится»), `--effect
//! equalizer|silhouette|scope` — эффект визуализатора, `--lyrics` — сразу текст песни,
//! `--inactive` — показать
//! окно, не отдавая ему фокус (неактивному окну gpui даёт около 30 кадров: так
//! живёт закреплённая карточка, пока работаешь в другом окне), `--fps` — раз в секунду
//! писать в stderr, сколько кадров монитора пришло и сколько нарисовано, `--quit-after N`
//! — выйти через N секунд. В сборке с `--features profiler` ещё `--profile`: фазы кадра
//! по замерам gpui (`profile.rs`); с `--features heap-profile` при выходе пишется
//! профиль кучи `dhat-heap.json`.

// Без консоли в release; в отладочной сборке она нужна для сообщений об ошибках.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bindings;
mod card;
mod commands;
mod host;
mod hotkeys;
mod icons;
mod keys;
mod look;
mod notices;
mod platform;
#[cfg(feature = "profiler")]
mod profile;
mod views;

use std::borrow::Cow;
use std::time::Duration;

use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use minip_core::config;
use minip_core::single::{self, Claim};
use minip_core::visual::EffectKind;

use crate::card::Card;
use crate::host::Host;
use crate::look::{FONT, HEIGHT, WIDTH};

/// Профилировщик кучи (`--features heap-profile`): считает каждое выделение памяти
/// и при выходе по `--quit-after N` пишет `dhat-heap.json` в текущую папку.
#[cfg(feature = "heap-profile")]
#[global_allocator]
static HEAP: dhat::Alloc = dhat::Alloc;

#[cfg(feature = "heap-profile")]
static HEAP_PROFILE: std::sync::Mutex<Option<dhat::Profiler>> = std::sync::Mutex::new(None);

/// Как запустить карточку.
#[derive(Clone, Copy)]
pub struct Start {
    pub pinned: bool,
    pub hidden: bool,
    pub wave: bool,
    /// Включить «Мне нравится», как только придёт аккаунт.
    pub liked: bool,
    /// Эффект визуализатора вместо того, что в настройках (настройки не меняются).
    pub effect: Option<EffectKind>,
    /// Сразу показать текст песни.
    pub lyrics: bool,
    pub inactive: bool,
    pub fps: bool,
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
        liked: has("--liked"),
        lyrics: has("--lyrics"),
        effect: args
            .iter()
            .position(|a| a == "--effect")
            .and_then(|i| EffectKind::from_id(args.get(i + 1)?)),
        inactive: has("--inactive"),
        fps: has("--fps"),
    };
    #[cfg(feature = "profiler")]
    let has_profile = has("--profile");
    // Выйти самому через столько секунд: профилировщику кучи нужен обычный выход,
    // а не снятие процесса.
    let quit_after = args
        .iter()
        .position(|a| a == "--quit-after")
        .and_then(|i| args.get(i + 1)?.parse().ok())
        .map(Duration::from_secs);
    #[cfg(feature = "heap-profile")]
    {
        // Стеки глубже обычных десяти кадров: иначе всё выделенное внутри gpui
        // выглядит одинаково и не видно, кто это просил.
        let profiler = dhat::Profiler::builder().trim_backtraces(Some(40)).build();
        *HEAP_PROFILE.lock().unwrap() = Some(profiler);
    }

    gpui_kit::application().run(move |cx| {
        if let Some(after) = quit_after {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(after).await;
                // Профиль пишется, когда профилировщик уничтожается.
                #[cfg(feature = "heap-profile")]
                drop(HEAP_PROFILE.lock().unwrap().take());
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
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
        let onest = include_bytes!("../assets/fonts/Onest.ttf");
        if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(onest)]) {
            eprintln!("minip: шрифт: {e}");
        }
        keys::bind(cx);
        // Цвета карточки, пока нет обложки.
        cx.set_global(look::Look::default());

        let settings = config::load_settings();

        let host = cx.new(|cx| Host::new(&settings, !start.hidden, cx));
        if !open_card(start, settings, host, cx) {
            cx.quit();
        }
        #[cfg(feature = "profiler")]
        if has_profile {
            profile::start(cx);
        }
    });
}

/// Открыть окно карточки. false — не вышло.
fn open_card(start: Start, settings: config::Settings, host: Entity<Host>, cx: &mut App) -> bool {
    let mut bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
    bounds.origin.y = px(48.);
    let options = WindowOptions {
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
    // Окно открывает сам gpui, а не `gpui_kit::open_window`: тот оборачивает карточку
    // в корень со слоями уведомлений и диалогов, которых у нас нет, а пересобирается
    // корень на каждом кадре визуализатора. Без него сборка и раскладка кадра —
    // 27 мкс вместо 65 (замер профилировщиком кадров). Полю ввода корень не нужен.
    let opened = cx.open_window(options, |window, cx| {
        cx.new(|cx| Card::new(start, settings, host, window, cx))
    });
    match opened {
        Ok(_) => true,
        Err(e) => {
            eprintln!("minip: окно: {e}");
            false
        }
    }
}
