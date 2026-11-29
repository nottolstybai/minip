//! Палитра (Ctrl+K): все команды и сочетания, переназначение клавиш.
//!
//! Enter или клик по строке начинает запись нового сочетания для неё. Нажатое
//! сочетание сначала показывается, и только Enter его сохраняет: так случайное
//! нажатие ничего не ломает. Сочетания карточки работают, пока она в фокусе;
//! глобальные — всегда, их ловит система.

use gpui_kit::*;
use minip_core::controller::Command;
use minip_core::hotkey::{self, Action as HotkeyAction};

use super::{Card, Mode};
use crate::bindings::{self, Combo};
use crate::commands::{self, Cmd, Found};
use crate::hotkeys::{self, Recorded};
use crate::views::list::{Item, Row};

const SAVED: &str = "Сочетание сохранено";
const NOT_SAVED: &str = "Не получилось сохранить: после перезапуска сочетание пропадёт";

/// Чему записываем сочетание.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    /// Команде карточки.
    Card(Cmd),
    /// Глобальному действию.
    Global(HotkeyAction),
}

/// Нажатое сочетание, которое ждёт подтверждения. None внутри — «убрать».
#[derive(Clone)]
enum Pending {
    Card(Option<Combo>),
    Global(Option<String>),
}

/// Идёт запись сочетания: все нажатия перехватываются.
pub(super) struct Recording {
    target: Target,
    pending: Option<Pending>,
    /// Почему прошлое нажатие не подошло.
    problem: Option<String>,
    _keys: Subscription,
}

impl Recording {
    /// Нажатое подошло: ждать Enter.
    fn accept(&mut self, pending: Pending) {
        self.pending = Some(pending);
        self.problem = None;
    }

    /// Нажатое не подошло; `problem` — почему.
    fn refuse(&mut self, problem: Option<String>) {
        self.pending = None;
        self.problem = problem;
    }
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
        // В палитре строка ищет по командам: поиск треков сбросить.
        self.command(Command::SetQuery(String::new()), cx);
        self.set_mode(Mode::Palette, cx);
        self.clear_line(window, cx);
        self.placeholder(true, window, cx);
        if !at_hotkeys {
            return;
        }
        let first = self
            .palette_rows(cx)
            .iter()
            .position(|f| matches!(f, Found::Hotkey(_)));
        if let Some(row) = first {
            self.list.update(cx, |list, cx| list.select(row, cx));
        }
    }

    // ——— Строки палитры ———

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
            lyrics: self.lyrics_shown,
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
                Found::Command(entry) => Item::Row(self.command_row(entry)),
                Found::Hotkey(action) => Item::Row(self.hotkey_row(action)),
            })
            .collect()
    }

    /// Запись идёт для этой строки.
    fn recording_for(&self, target: Target) -> Option<&Recording> {
        self.recording.as_ref().filter(|r| r.target == target)
    }

    fn command_row(&self, entry: commands::Entry) -> Row {
        let recording = self.recording_for(Target::Card(entry.cmd));
        let pending = recording.and_then(|r| match &r.pending {
            Some(Pending::Card(combo)) => Some(combo.as_ref().map(Combo::chips)),
            _ => None,
        });
        let row = Row {
            title: entry.name.into(),
            sub: entry.sub.map(Into::into),
            keys: chips(self.bindings.get(entry.cmd).map(|c| c.chips())),
            ..Row::default()
        };
        recording_row(row, recording, pending)
    }

    fn hotkey_row(&self, action: HotkeyAction) -> Row {
        let recording = self.recording_for(Target::Global(action));
        let spec = self.settings.hotkey(action);
        let pending = recording.and_then(|r| match &r.pending {
            Some(Pending::Global(spec)) => Some(spec.as_deref().map(spec_chips)),
            _ => None,
        });
        let row = Row {
            title: action.label().into(),
            sub: self.hotkey_errors[action.index()].clone().map(Into::into),
            sub_is_error: true,
            keys: chips(spec.map(spec_chips)),
            tail: spec.is_none().then(|| "не задано".into()),
            ..Row::default()
        };
        recording_row(row, recording, pending)
    }

    // ——— Запись сочетания ———

    /// Enter или клик по строке палитры: записать ей новое сочетание.
    pub(super) fn palette_activate(&mut self, row: usize, cx: &mut Context<Self>) {
        let target = match self.palette_rows(cx).into_iter().nth(row) {
            Some(Found::Command(entry)) => Target::Card(entry.cmd),
            Some(Found::Hotkey(action)) => Target::Global(action),
            _ => return,
        };
        match target {
            Target::Card(cmd) if bindings::fixed(cmd).is_some() => {
                self.toast.update(cx, |toast, cx| {
                    toast.say("Эту клавишу не переназначить", cx)
                });
            }
            Target::Global(_) if self.hotkeys.is_none() => {
                self.toast.update(cx, |toast, cx| {
                    toast.say("Глобальные сочетания недоступны", cx)
                });
            }
            _ => self.record(target, cx),
        }
    }

    /// Начать запись: следующее нажатие перехватывается целиком.
    fn record(&mut self, target: Target, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, _, cx| {
            let _ = this.update(cx, |card, cx| card.recorded(&event.keystroke, cx));
            cx.stop_propagation();
        });
        self.recording = Some(Recording {
            target,
            pending: None,
            problem: None,
            _keys: keys,
        });
        self.refresh_list(cx);
    }

    /// Нажатие во время записи: Esc — отменить, Enter — сохранить нажатое раньше,
    /// остальное — новое сочетание (Backspace и Delete — «убрать»).
    fn recorded(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        let Some(recording) = &self.recording else {
            return;
        };
        let (target, has_pending) = (recording.target, recording.pending.is_some());
        let bare = hotkeys::plain(keystroke);
        let key = keystroke.key.as_str();
        if bare && key == "escape" {
            self.recording = None;
        } else if bare && key == "enter" && has_pending {
            self.commit(cx);
        } else {
            match target {
                Target::Card(cmd) => {
                    let clear = bare && matches!(key, "backspace" | "delete");
                    self.recorded_card(cmd, keystroke, clear)
                }
                Target::Global(action) => self.recorded_global(action, keystroke),
            }
        }
        self.refresh_list(cx);
    }

    /// `clear` — нажали Backspace или Delete: сочетание убрать.
    fn recorded_card(&mut self, cmd: Cmd, keystroke: &Keystroke, clear: bool) {
        let checked = if clear {
            Ok(None)
        } else {
            let combo = Combo::from_keystroke(keystroke);
            self.bindings.check(cmd, &combo).map(|()| Some(combo))
        };
        let recording = self.recording.as_mut().expect("запись идёт");
        match checked {
            Ok(combo) => recording.accept(Pending::Card(combo)),
            Err(problem) => recording.refuse(Some(problem.text())),
        }
    }

    fn recorded_global(&mut self, action: HotkeyAction, keystroke: &Keystroke) {
        let recorded = hotkeys::record(action, keystroke, &self.settings);
        let recording = self.recording.as_mut().expect("запись идёт");
        match recorded {
            Recorded::Set(spec) => recording.accept(Pending::Global(Some(spec))),
            Recorded::Clear => recording.accept(Pending::Global(None)),
            Recorded::Cancel => self.recording = None,
            other => recording.refuse(hotkeys::problem(&other)),
        }
    }

    pub(super) fn record_problem(&mut self, problem: Option<String>) {
        if let Some(recording) = &mut self.recording {
            recording.refuse(problem);
        }
    }

    /// Enter после нажатого сочетания: сохранить.
    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(recording) = &self.recording else {
            return;
        };
        match (recording.target, recording.pending.clone()) {
            (Target::Card(cmd), Some(Pending::Card(combo))) => {
                let text = combo.as_ref().map(Combo::text).unwrap_or_default();
                self.bindings.set(cmd, combo);
                self.recording = None;
                let saved = self.change_settings(|s| {
                    s.keys.insert(bindings::id(cmd).into(), text.clone());
                });
                let note = if saved.is_ok() { SAVED } else { NOT_SAVED };
                self.toast.update(cx, |toast, cx| toast.say(note, cx));
            }
            (Target::Global(action), Some(Pending::Global(spec))) => {
                if self.assign(action, spec, cx) {
                    self.toast.update(cx, |toast, cx| toast.say(SAVED, cx));
                }
            }
            _ => {}
        }
    }

    /// Зарегистрировать глобальное сочетание в системе и сохранить его.
    /// false — не вышло, запись продолжается с сообщением.
    fn assign(
        &mut self,
        action: HotkeyAction,
        spec: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(hotkeys) = &mut self.hotkeys else {
            return false;
        };
        // Занято другой программой: прежнее сочетание остаётся, запись продолжается.
        if let Err(e) = hotkeys.set(action, spec.as_deref()) {
            self.record_problem(Some(e.to_string()));
            return false;
        }
        self.recording = None;
        let saved = self.change_settings(|s| s.set_hotkey(action, spec.clone()));
        self.hotkey_errors[action.index()] = saved.is_err().then(|| NOT_SAVED.into());
        if action == HotkeyAction::ToggleWindow {
            let problem = self.hotkey_errors[action.index()].clone();
            self.hero
                .update(cx, |hero, cx| hero.set_hotkey_problem(problem, cx));
        }
        true
    }
}

/// Строка во время записи: что нажали и что делать дальше.
/// `pending` — None: ещё ничего не нажали; Some(None): «убрать»; Some(Some(..)): новое.
fn recording_row(
    mut row: Row,
    recording: Option<&Recording>,
    pending: Option<Option<Vec<String>>>,
) -> Row {
    let Some(recording) = recording else {
        return row;
    };
    row.tail = None;
    match pending {
        None => {
            row.note = Some("Нажми сочетание".into());
            row.keys.clear();
            // Подпись — только если прошлое нажатие не подошло: почему.
            if let Some(problem) = &recording.problem {
                row.sub = Some(problem.clone().into());
                row.sub_is_error = true;
            }
        }
        Some(None) => {
            row.note = None;
            row.keys.clear();
            row.tail = Some("без сочетания".into());
            row.sub = Some("Enter — убрать".into());
            row.sub_is_error = false;
        }
        Some(Some(keys)) => {
            row.note = None;
            row.keys = chips(Some(keys));
            row.sub = Some("Enter — сохранить".into());
            row.sub_is_error = false;
        }
    }
    row
}

/// Клавиши для чипов строки; None — сочетания нет.
fn chips(keys: Option<Vec<String>>) -> Vec<SharedString> {
    keys.unwrap_or_default()
        .into_iter()
        .map(Into::into)
        .collect()
}

/// Глобальное сочетание ядра («super+KeyY») — на чипы: ["Win", "Y"].
fn spec_chips(spec: &str) -> Vec<String> {
    hotkey::display(spec)
        .split('+')
        .map(str::to_string)
        .collect()
}
