//! minip на gpui: карточка поверх контроллера ядра.
//!
//! Ключи запуска нужны только для замеров (`scripts/measure.ps1`):
//!
//! - `--pinned` — закрепить: окно не спрячется, когда фокус уйдёт;
//! - `--hidden` — не показывать окно;
//! - `--inactive` — показать окно, не отдавая ему фокус (неактивному окну gpui даёт
//!   около 30 кадров: так живёт закреплённая карточка, пока работаешь в другом окне);
//! - `--wave` — сразу включить «Мою волну». Волна шлёт Яндексу отзывы и меняет
//!   рекомендации, поэтому для замеров лучше `--liked`;
//! - `--liked` — включить «Мне нравится», как только придёт аккаунт;
//! - `--play <запрос>` — найти и играть первый результат (для снимков и замеров
//!   на конкретном треке);
//! - `--effect equalizer|silhouette|scope` — эффект визуализатора, настройки не меняются;
//! - `--lyrics` — сразу текст песни;
//! - `--fps` — раз в секунду писать в stderr, сколько кадров монитора пришло и сколько
//!   нарисовано;
//! - `--quit-after N` — выйти через N секунд;
//! - `--profile` (сборка с `--features profiler`) — фазы кадра по замерам gpui
//!   (`profile.rs`).
//!
//! В сборке с `--features heap-profile` при выходе пишется профиль кучи `dhat-heap.json`.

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

/// Без сохранённого места окно встаёт по центру экрана, на столько пикселей ниже
/// его верха.
const FIRST_TOP: f32 = 48.0;

/// Профилировщик кучи (`--features heap-profile`): считает каждое выделение памяти
/// и при выходе по `--quit-after N` пишет `dhat-heap.json` в текущую папку.
#[cfg(feature = "heap-profile")]
#[global_allocator]
static HEAP: dhat::Alloc = dhat::Alloc;

#[cfg(feature = "heap-profile")]
static HEAP_PROFILE: std::sync::Mutex<Option<dhat::Profiler>> = std::sync::Mutex::new(None);

/// Как запустить карточку: ключи командной строки.
#[derive(Clone)]
pub struct Start {
    pub pinned: bool,
    pub hidden: bool,
    pub wave: bool,
    /// Включить «Мне нравится», как только придёт аккаунт.
    pub liked: bool,
    /// Найти и играть первый результат.
    pub play: Option<String>,
    /// Эффект визуализатора вместо того, что в настройках (настройки не меняются).
    pub effect: Option<EffectKind>,
    /// Сразу показать текст песни.
    pub lyrics: bool,
    pub inactive: bool,
    pub fps: bool,
}

impl Start {
    fn from_args(args: &[String]) -> Self {
        Self {
            pinned: has(args, "--pinned"),
            hidden: has(args, "--hidden"),
            wave: has(args, "--wave"),
            liked: has(args, "--liked"),
            play: value(args, "--play").map(String::from),
            lyrics: has(args, "--lyrics"),
            effect: value(args, "--effect").and_then(EffectKind::from_id),
            inactive: has(args, "--inactive"),
            fps: has(args, "--fps"),
        }
    }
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
    let start = Start::from_args(&args);
    #[cfg(feature = "profiler")]
    let has_profile = has(&args, "--profile");
    // Выйти самому через столько секунд: профилировщику кучи нужен обычный выход,
    // а не снятие процесса.
    let quit_after = value(&args, "--quit-after")
        .and_then(|n| n.parse().ok())
        .map(Duration::from_secs);
    #[cfg(feature = "heap-profile")]
    {
        // Стеки глубже обычных десяти кадров: иначе всё выделенное внутри gpui
        // выглядит одинаково и не видно, кто это просил.
        let profiler = dhat::Profiler::builder().trim_backtraces(Some(40)).build();
        *HEAP_PROFILE.lock().unwrap() = Some(profiler);
    }

    let app = gpui_kit::application();
    // Ни значка в Dock, ни меню программы с первой секунды: плеер живёт в строке меню.
    // У gpui это зовётся «Headless», но окна рисуются как обычно.
    #[cfg(target_os = "macos")]
    let app = app.with_windowing(WindowingRequest::Headless);
    app.run(move |cx| {
        if let Some(after) = quit_after {
            quit_later(after, cx);
        }
        gpui_kit::init(cx);
        // Тема и привязки — один раз здесь: каждая их смена перерисовывает окна целиком.
        set_theme(cx);
        load_font(cx);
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

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

/// Слово после ключа: `--effect scope` → «scope».
fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).map(String::as_str)
}

fn quit_later(after: Duration, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(after).await;
        // Профиль пишется, когда профилировщик уничтожается.
        #[cfg(feature = "heap-profile")]
        drop(HEAP_PROFILE.lock().unwrap().take());
        cx.update(|cx| cx.quit());
    })
    .detach();
}

fn set_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = FONT.into();
        // Каретка мигает только первые секунды после нажатия: мигание — это
        // перерисовка дважды в секунду, пока окно просто открыто.
        theme.cursor_blink = CursorBlink::blinking(Duration::from_millis(500))
            .with_idle_timeout(Duration::from_secs(5));
    });
}

fn load_font(cx: &mut App) {
    let onest = include_bytes!("../assets/fonts/Onest.ttf");
    if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(onest)]) {
        eprintln!("minip: шрифт: {e}");
    }
}

/// Открыть окно карточки. false — не вышло.
fn open_card(start: Start, settings: config::Settings, host: Entity<Host>, cx: &mut App) -> bool {
    let mut bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
    bounds.origin.y = px(FIRST_TOP);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // Без заголовка и рамки; PopUp на Windows — поверх всех окон и без кнопки
        // в панели задач.
        titlebar: None,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        // macOS: прозрачный заголовок не тащит окно сам и не задерживает клики по
        // шапке — окно тащит `drag_zone` карточки.
        app_owns_titlebar_drag: true,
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
