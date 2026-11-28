// В релизе не открываем консоль рядом с окном (Windows).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bg;
mod look;
mod sys;
mod view;
mod widgets;

// wgpu напрямую не используется: зависимость нужна, чтобы фичами оставить только
// Metal, см. Cargo.toml.
#[cfg(target_os = "macos")]
use wgpu as _;

fn main() -> iced::Result {
    minip_core::config::migrate_old_name();
    // Плеер уже работает — он покажет окно, а эта копия не нужна.
    match minip_core::single::claim() {
        Ok(minip_core::single::Claim::AlreadyRunning) => return Ok(()),
        Ok(minip_core::single::Claim::First) => {}
        Err(e) => eprintln!("minip: {e}"),
    }
    // iced по умолчанию просит самую мощную видеокарту. Мини-плееру хватает встроенной:
    // на ноутбуке дискретная не просыпается ради полосок (на Windows замер дал минус
    // четверть процессорного времени на кадр). WGPU_POWER_PREF=high вернёт как было.
    #[cfg(target_os = "macos")]
    if std::env::var_os("WGPU_POWER_PREF").is_none() {
        // SAFETY: в начале main, других потоков ещё нет.
        unsafe { std::env::set_var("WGPU_POWER_PREF", "low") };
    }
    iced::daemon(app::App::boot, app::App::update, app::App::view)
        .title(|_: &app::App, _| minip_core::APP_NAME.to_string())
        .theme(|_: &app::App, _| iced::Theme::Dark)
        // На macOS окно прозрачное, видна только панель со скруглёнными углами.
        .style(|app, _| iced::theme::Style {
            background_color: if cfg!(windows) {
                app.look().bg
            } else {
                iced::Color::TRANSPARENT
            },
            text_color: app.look().text,
        })
        .subscription(app::App::subscription)
        .executor::<bg::Executor>()
        .font(include_bytes!("../assets/fonts/Onest.ttf").as_slice())
        .default_font(look::FONT)
        .run()
}
