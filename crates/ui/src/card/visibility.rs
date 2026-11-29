//! Окно карточки: показать, спрятать, закрепить, запомнить место, Alt+F4 и выход.
//! И события не из окна: глобальные сочетания, трей, второй запуск.

use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::*;
use minip_core::config::Settings;
use minip_core::controller::Command;
use minip_core::hotkey::{Action as HotkeyAction, Hotkeys};
use minip_core::single;
use minip_core::tray::{Tray, TrayAction};

use super::Card;
use super::actions::VOLUME_STEP;
use crate::platform;

/// Клик по иконке трея сначала забирает фокус у окна (оно прячется), потом приходит
/// сам клик: его нельзя считать «показать».
const BLUR_CLICK: Duration = Duration::from_millis(400);

/// События не из окна. Приходят из потоков системы, в окно попадают через канал.
enum Outside {
    Hotkey(HotkeyAction),
    Tray(TrayAction),
    /// Плеер запустили второй раз: показать уже работающий.
    AnotherLaunch,
}

/// Зарегистрировать глобальные сочетания из настроек. Занятое другой программой
/// сочетание — не повод не запускаться: оно просто не сработает.
pub(super) fn register_hotkeys(
    settings: &Settings,
) -> (Option<Hotkeys>, [Option<String>; HotkeyAction::COUNT]) {
    let mut errors: [Option<String>; HotkeyAction::COUNT] = Default::default();
    let mut hotkeys = match Hotkeys::new() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("minip: {e}");
            errors[HotkeyAction::ToggleWindow.index()] = Some(e.to_string());
            return (None, errors);
        }
    };
    for action in HotkeyAction::ALL {
        if let Err(e) = hotkeys.set(action, settings.hotkey(action)) {
            eprintln!("minip: {e}");
            errors[action.index()] = Some(e.to_string());
        }
    }
    (Some(hotkeys), errors)
}

impl Card {
    /// Слушать глобальные сочетания, трей и второй запуск. Задача живёт, пока жива
    /// карточка.
    pub(super) fn listen_outside(
        hotkeys: Option<&Hotkeys>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Tray>, Task<()>) {
        let (tx, mut rx) = mpsc::unbounded();
        if let Some(h) = hotkeys {
            let tx = tx.clone();
            h.on_press(move |a| {
                let _ = tx.unbounded_send(Outside::Hotkey(a));
            });
        }
        let tray = match Tray::new() {
            Ok(t) => {
                let tx = tx.clone();
                t.on_action(move |a| {
                    let _ = tx.unbounded_send(Outside::Tray(a));
                });
                Some(t)
            }
            Err(e) => {
                eprintln!("minip: {e}");
                None
            }
        };
        single::on_show(move || {
            let _ = tx.unbounded_send(Outside::AnotherLaunch);
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = rx.next().await {
                let handled =
                    this.update_in(cx, |card, window, cx| card.outside(event, window, cx));
                if handled.is_err() {
                    break;
                }
            }
        });
        (tray, task)
    }

    fn outside(&mut self, event: Outside, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            // Во время записи сочетания нажали уже назначенное: система отдала его как
            // сочетание, а не как клавиши. Действие не выполняем, говорим, что занято.
            Outside::Hotkey(action) if self.recording.is_some() => {
                self.record_problem(Some(format!("Уже назначено: {}", action.label())));
                self.refresh_list(cx);
            }
            Outside::Hotkey(action) => self.global_hotkey(action, window, cx),
            Outside::Tray(action) => self.tray_action(action, window, cx),
            Outside::AnotherLaunch => self.show(window, cx),
        }
    }

    fn global_hotkey(&mut self, action: HotkeyAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            // Прячется только окно в фокусе: закреплённому окну не в фокусе сочетание
            // возвращает фокус.
            HotkeyAction::ToggleWindow if self.visible && window.is_window_active() => {
                self.hide(window, cx)
            }
            HotkeyAction::ToggleWindow => self.show(window, cx),
            HotkeyAction::PlayPause => self.command(Command::Toggle, cx),
            HotkeyAction::Next => self.command(Command::Next, cx),
            HotkeyAction::Previous => self.command(Command::Prev, cx),
            HotkeyAction::Like => self.like(cx),
            HotkeyAction::Dislike => self.dislike(cx),
            HotkeyAction::VolumeUp => self.command(Command::VolumeBy(VOLUME_STEP), cx),
            HotkeyAction::VolumeDown => self.command(Command::VolumeBy(-VOLUME_STEP), cx),
        }
    }

    fn tray_action(&mut self, action: TrayAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            TrayAction::Toggle if self.visible => self.hide(window, cx),
            // Окно спрятал сам этот клик: он сначала забрал у окна фокус.
            TrayAction::Toggle
                if self
                    .blur_hidden_at
                    .is_some_and(|t| t.elapsed() < BLUR_CLICK) => {}
            TrayAction::Toggle | TrayAction::Show => self.show(window, cx),
            // «Настройки» в трее — палитра сразу на сочетаниях.
            TrayAction::Settings => {
                self.show(window, cx);
                if self.host.read(cx).ctl().signed_in() {
                    self.open_hotkeys(window, cx);
                }
            }
            TrayAction::Quit => self.quit(window, cx),
        }
    }

    /// Показать окно, созданное невидимым, или спрятанное. Показ — из отдельной
    /// задачи, когда текущий обработчик gpui уже вернулся (почему — в `platform::Raw`).
    pub(super) fn reveal(&mut self, activate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(raw) = platform::raw(window) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            raw.show(activate);
            let _ = this.update_in(cx, |card, window, cx| {
                if activate {
                    window.activate_window();
                    card.input.update(cx, |input, cx| input.focus(window, cx));
                }
                // Кадры могли потеряться, пока окно было спрятано: начать заново.
                card.viz.update(cx, |viz, cx| viz.wake(window, cx));
            });
        })
        .detach();
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal(true, window, cx);
        if self.visible {
            return;
        }
        self.visible = true;
        self.command(Command::SetVisible(true), cx);
        self.load_shelf(cx);
        if self.lyrics_shown {
            self.command(Command::ShowLyrics(true), cx);
        }
    }

    pub(super) fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible || !self.can_hide() {
            return;
        }
        self.visible = false;
        self.remember_place(window);
        platform::hide(window);
        self.command(Command::SetVisible(false), cx);
        if self.lyrics_shown {
            self.command(Command::ShowLyrics(false), cx);
        }
        // В следующий раз карточка откроется плеером, с пустой строкой.
        self.done(window, cx);
    }

    /// Прятать можно, только если есть чем вернуть: трей или сочетание.
    fn can_hide(&self) -> bool {
        self.tray.is_some()
            || self
                .hotkeys
                .as_ref()
                .is_some_and(|h| h.is_set(HotkeyAction::ToggleWindow))
    }

    /// Как Spotlight: ушёл в другое окно — карточка прячется. Не прячется
    /// закреплённая и экран входа: код вводят в браузере.
    pub(super) fn activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active()
            || !self.visible
            || self.pinned
            || !self.host.read(cx).ctl().signed_in()
        {
            return;
        }
        self.blur_hidden_at = Some(Instant::now());
        self.hide(window, cx);
    }

    pub(super) fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        self.pinned = !self.pinned;
        let pinned = self.pinned;
        self.save(|s| s.pinned = Some(pinned));
        self.hero.update(cx, |hero, cx| hero.set_pinned(pinned, cx));
        self.lyrics
            .update(cx, |lyrics, cx| lyrics.set_pinned(pinned, cx));
        let text = if pinned {
            "Закреплено поверх окон"
        } else {
            "Откреплено"
        };
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    /// Окно просят закрыть (Alt+F4). Отвечает, закрывать ли его на самом деле.
    pub(super) fn close_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tray.is_some() && self.host.read(cx).ctl().signed_in() {
            self.hide(window, cx);
            false
        } else {
            self.quit(window, cx);
            true
        }
    }

    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible {
            self.remember_place(window);
        }
        // Несохранённые громкость и перемешивание допишет Host: он слушает выход.
        cx.quit();
    }

    /// Запомнить, где окно стоит: в следующий раз оно откроется там же.
    fn remember_place(&mut self, window: &Window) {
        if let Some(at) = platform::position(window)
            && self.settings.window != Some(at)
        {
            self.save(|s| s.window = Some(at));
        }
    }
}
