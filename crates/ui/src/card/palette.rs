//! Палитра команд в карточке (Ctrl+K) и запись глобальных сочетаний.

use gpui_kit::*;
use minip_core::config;
use minip_core::controller::Command;
use minip_core::hotkey::{self, Action as HotkeyAction};

use super::{Card, Mode};
use crate::commands::{self, Cmd, Found};
use crate::hotkeys::{self, Recorded};
use crate::views::list::{Item, Row};

/// Идёт запись сочетания для действия: следующее нажатие станет им.
pub(super) struct Recording {
    pub action: HotkeyAction,
    /// Почему прошлое нажатие не подошло.
    pub problem: Option<String>,
    /// Пока запись идёт, все нажатия перехватываются.
    _keys: Subscription,
}

impl Card {
    /// Ctrl+K: открыть палитру или закрыть её.
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Palette {
            self.done(window, cx);
        } else {
            self.open_palette(false, window, cx);
        }
    }

    /// Ctrl+,: палитра сразу на глобальных сочетаниях.
    pub fn open_hotkeys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(true, window, cx);
    }

    fn open_palette(&mut self, at_hotkeys: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Строка ввода теперь ищет по командам: поиск треков сбрасываем.
        self.command(Command::SetQuery(String::new()), cx);
        self.set_mode(Mode::Palette, cx);
        self.input.update(cx, |input, cx| input.clean(window, cx));
        self.placeholder(true, window, cx);
        if at_hotkeys {
            let first = self
                .palette_rows(cx)
                .iter()
                .position(|f| matches!(f, Found::Hotkey(_)));
            if let Some(row) = first {
                self.list.update(cx, |list, cx| list.select(row, cx));
            }
        }
    }

    fn palette_state(&self, cx: &App) -> commands::State {
        let ctl = self.host.read(cx).ctl();
        commands::State {
            shuffle: ctl.shuffle(),
            pinned: self.pinned,
            liked: ctl.current().is_some_and(|t| ctl.is_liked(t)),
            account: ctl.account().map(|a| {
                let plus = if a.has_plus {
                    "Плюс"
                } else {
                    "без Плюса"
                };
                format!("{} · {plus}", a.name)
            }),
        }
    }

    fn palette_found(&self, cx: &App) -> Vec<Found> {
        let query = self.input.read(cx).text().to_string();
        commands::find(&query, &self.palette_state(cx))
    }

    /// Строки палитры без заголовков: по ним считается номер выбранной.
    fn palette_rows(&self, cx: &App) -> Vec<Found> {
        let mut found = self.palette_found(cx);
        found.retain(|f| !matches!(f, Found::Header(_)));
        found
    }

    pub(super) fn palette_items(&self, cx: &App) -> Vec<Item> {
        let found = self.palette_found(cx);
        if found.is_empty() {
            return vec![Item::Note("Ничего не нашлось".into())];
        }
        found
            .into_iter()
            .map(|f| match f {
                Found::Header(group) => Item::Header(group.name().into()),
                Found::Command(entry) => Item::Row(Row {
                    title: entry.name.into(),
                    sub: entry.sub.map(Into::into),
                    keys: entry.keys.iter().map(|&k| k.into()).collect(),
                    ..Row::default()
                }),
                Found::Hotkey(action) => Item::Row(self.hotkey_row(action)),
            })
            .collect()
    }

    fn hotkey_row(&self, action: HotkeyAction) -> Row {
        let recording = self.recording.as_ref().filter(|r| r.action == action);
        let spec = self.settings.hotkey(action);
        let problem = match recording {
            Some(r) => r.problem.clone(),
            None => self.hotkey_errors[action.index()].clone(),
        };
        Row {
            title: action.label().into(),
            sub: problem.map(Into::into),
            sub_is_error: true,
            note: recording.map(|_| "Нажми сочетание…".into()),
            keys: match (recording, spec) {
                (None, Some(spec)) => hotkey::display(spec)
                    .split('+')
                    .map(|k| k.to_string().into())
                    .collect(),
                _ => Vec::new(),
            },
            tail: (recording.is_none() && spec.is_none()).then(|| "не задано".into()),
            ..Row::default()
        }
    }

    /// Enter или клик по строке палитры.
    pub(super) fn palette_activate(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.palette_rows(cx).into_iter().nth(row) {
            Some(Found::Command(entry)) => self.run(entry.cmd, window, cx),
            Some(Found::Hotkey(action)) => self.record(action, cx),
            _ => {}
        }
    }

    fn run(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        // Палитра своё дело сделала: под ней снова плеер.
        self.done(window, cx);
        match cmd {
            Cmd::Toggle => self.command(Command::Toggle, cx),
            Cmd::Next => self.command(Command::Next, cx),
            Cmd::Prev => self.command(Command::Prev, cx),
            Cmd::SeekForward => self.command(Command::SeekBy(10), cx),
            Cmd::SeekBack => self.command(Command::SeekBy(-10), cx),
            Cmd::Shuffle => self.toggle_shuffle(cx),
            Cmd::VolumeUp => self.command(Command::VolumeBy(0.05), cx),
            Cmd::VolumeDown => self.command(Command::VolumeBy(-0.05), cx),
            Cmd::Like => self.command(Command::ToggleLike, cx),
            Cmd::Dislike => self.command(Command::Dislike, cx),
            Cmd::Own => self.open_own(cx),
            Cmd::Liked => self.command(Command::PlayLiked, cx),
            Cmd::Wave => self.command(Command::StartWave, cx),
            Cmd::Pin => self.toggle_pin(cx),
            Cmd::Hide => self.hide(window, cx),
            Cmd::Quit => self.quit(window, cx),
            Cmd::Logout => self.command(Command::Logout, cx),
        }
    }

    /// Начать запись сочетания: следующее нажатие перехватывается целиком.
    fn record(&mut self, action: HotkeyAction, cx: &mut Context<Self>) {
        if self.hotkeys.is_none() {
            self.toast.update(cx, |toast, cx| {
                toast.say("Глобальные сочетания недоступны", cx)
            });
            return;
        }
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, _, cx| {
            let _ = this.update(cx, |card, cx| card.recorded(&event.keystroke, cx));
            cx.stop_propagation();
        });
        self.recording = Some(Recording {
            action,
            problem: None,
            _keys: keys,
        });
        self.refresh_list(cx);
    }

    /// Нажатие во время записи.
    fn recorded(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        let Some(action) = self.recording.as_ref().map(|r| r.action) else {
            return;
        };
        match hotkeys::record(action, keystroke, &self.settings) {
            Recorded::Cancel => self.recording = None,
            Recorded::Set(spec) => self.assign(action, Some(spec), cx),
            Recorded::Clear => self.assign(action, None, cx),
            other => self.record_problem(hotkeys::problem(&other)),
        }
        self.refresh_list(cx);
    }

    pub(super) fn record_problem(&mut self, problem: Option<String>) {
        if let Some(recording) = &mut self.recording {
            recording.problem = problem;
        }
    }

    /// Зарегистрировать сочетание в системе и сохранить его.
    fn assign(&mut self, action: HotkeyAction, spec: Option<String>, cx: &mut Context<Self>) {
        let Some(hotkeys) = &mut self.hotkeys else {
            return;
        };
        // Занято другой программой: прежнее сочетание остаётся, запись продолжается.
        if let Err(e) = hotkeys.set(action, spec.as_deref()) {
            self.record_problem(Some(e.to_string()));
            return;
        }
        self.recording = None;
        self.hotkey_errors[action.index()] = None;
        self.settings.set_hotkey(action, spec.clone());
        let saved = config::update_settings(&self.settings, |s| {
            s.set_hotkey(action, spec.clone());
        });
        if saved.is_err() {
            self.hotkey_errors[action.index()] =
                Some("Не получилось сохранить: после перезапуска сочетание пропадёт".into());
        }
        if action == HotkeyAction::ToggleWindow {
            let problem = self.hotkey_errors[action.index()].clone();
            self.hero
                .update(cx, |hero, cx| hero.set_hotkey_problem(problem, cx));
        }
    }
}
