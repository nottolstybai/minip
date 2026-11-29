//! Палитра (Ctrl+K): все команды и сочетания, переназначение клавиш.
//!
//! Enter или клик по строке начинает запись нового сочетания для неё. Нажатое
//! сочетание сначала показывается, и только Enter его сохраняет: так случайное
//! нажатие ничего не ломает. Сочетания карточки работают, пока она в фокусе;
//! глобальные (помечены «везде») — всегда, их ловит система.

use gpui_kit::*;
use minip_core::config;
use minip_core::controller::Command;
use minip_core::hotkey::{self, Action as HotkeyAction};

use super::{Card, Mode};
use crate::bindings::{self, Combo};
use crate::commands::{self, Cmd, Found};
use crate::hotkeys::{self, Recorded};
use crate::views::list::{Item, Row};

/// Шаг громкости на одно нажатие.
const VOLUME_STEP: f32 = 0.05;
/// Шаг перемотки, секунды.
const SEEK_STEP: i32 = 10;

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

    // ——— Сочетания карточки ———

    /// Нажатие в карточке: если это сочетание команды — выполнить её. true — нажатие
    /// забрано, дальше (в строку ввода) оно не идёт.
    pub(super) fn shortcut(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Идёт запись: нажатие перехватывает она.
        if self.recording.is_some() {
            return false;
        }
        let combo = Combo::from_keystroke(keystroke);
        let Some(cmd) = self.bindings.find(&combo) else {
            return false;
        };
        // Сочетание без Ctrl и Alt (пробел) — команда, только пока строка пуста;
        // иначе это просто символ в запросе.
        if !combo.has_modifier() && self.input.read(cx).text().len() != 0 {
            return false;
        }
        self.exec(cmd, window, cx);
        true
    }

    /// Выполнить команду: по её сочетанию.
    fn exec(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Toggle => self.command(Command::Toggle, cx),
            Cmd::Next => self.command(Command::Next, cx),
            Cmd::Prev => self.command(Command::Prev, cx),
            Cmd::SeekForward => self.command(Command::SeekBy(SEEK_STEP), cx),
            Cmd::SeekBack => self.command(Command::SeekBy(-SEEK_STEP), cx),
            Cmd::Shuffle => self.toggle_shuffle(cx),
            Cmd::VolumeUp => self.command(Command::VolumeBy(VOLUME_STEP), cx),
            Cmd::VolumeDown => self.command(Command::VolumeBy(-VOLUME_STEP), cx),
            Cmd::Like => self.command(Command::ToggleLike, cx),
            Cmd::Dislike => self.command(Command::Dislike, cx),
            Cmd::Own => self.open_own(cx),
            Cmd::Liked => self.command(Command::PlayLiked, cx),
            Cmd::Wave => self.command(Command::StartWave, cx),
            Cmd::Pin => self.toggle_pin(cx),
            Cmd::Hide => self.hide(window, cx),
            Cmd::Quit => self.quit(window, cx),
            Cmd::NextEffect => self.next_effect(cx),
            Cmd::PrevEffect => self.prev_effect(cx),
            Cmd::Effect(kind) => self.set_effect(kind, cx),
            Cmd::Logout => self.command(Command::Logout, cx),
        }
        // Названия команд в палитре зависят от состояния («Лайк» / «Убрать лайк»).
        if self.mode == Mode::Palette {
            self.refresh_list(cx);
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
            effect: self.viz.read(cx).effect(),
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
        let current = self.bindings.get(entry.cmd).map(|c| c.chips());
        let pending = recording.and_then(|r| match &r.pending {
            Some(Pending::Card(combo)) => Some(combo.as_ref().map(Combo::chips)),
            _ => None,
        });
        let row = Row {
            title: entry.name.into(),
            sub: entry.sub.map(Into::into),
            note: entry.now.then(|| "сейчас".into()),
            keys: current
                .unwrap_or_default()
                .into_iter()
                .map(Into::into)
                .collect(),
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
            // Глобальные работают и у спрятанной карточки.
            note: Some("везде".into()),
            keys: spec
                .map(spec_chips)
                .unwrap_or_default()
                .into_iter()
                .map(Into::into)
                .collect(),
            tail: spec.is_none().then(|| "не задано".into()),
            ..Row::default()
        };
        recording_row(row, recording, pending)
    }

    // ——— Запись сочетания ———

    /// Enter или клик по строке палитры: записать ей новое сочетание.
    pub(super) fn palette_activate(
        &mut self,
        row: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    /// Нажатие во время записи.
    fn recorded(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let m = &keystroke.modifiers;
        let plain = !(m.control || m.alt || m.shift || m.platform);
        let key = keystroke.key.as_str();
        if plain && key == "escape" {
            self.recording = None;
        } else if plain && key == "enter" && recording.pending.is_some() {
            self.commit(cx);
        } else {
            match recording.target {
                Target::Card(cmd) => {
                    let result = if plain && (key == "backspace" || key == "delete") {
                        Ok(None)
                    } else {
                        let combo = Combo::from_keystroke(keystroke);
                        self.bindings.check(cmd, &combo).map(|()| Some(combo))
                    };
                    let recording = self.recording.as_mut().expect("запись идёт");
                    match result {
                        Ok(combo) => {
                            recording.pending = Some(Pending::Card(combo));
                            recording.problem = None;
                        }
                        Err(problem) => {
                            recording.pending = None;
                            recording.problem = Some(problem.text());
                        }
                    }
                }
                Target::Global(action) => {
                    let recorded = hotkeys::record(action, keystroke, &self.settings);
                    let recording = self.recording.as_mut().expect("запись идёт");
                    match recorded {
                        Recorded::Set(spec) => {
                            recording.pending = Some(Pending::Global(Some(spec)));
                            recording.problem = None;
                        }
                        Recorded::Clear => {
                            recording.pending = Some(Pending::Global(None));
                            recording.problem = None;
                        }
                        Recorded::Cancel => self.recording = None,
                        other => {
                            recording.pending = None;
                            recording.problem = hotkeys::problem(&other);
                        }
                    }
                }
            }
        }
        self.refresh_list(cx);
    }

    pub(super) fn record_problem(&mut self, problem: Option<String>) {
        if let Some(recording) = &mut self.recording {
            recording.pending = None;
            recording.problem = problem;
        }
    }

    /// Enter после нажатого сочетания: сохранить.
    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(recording) = &self.recording else {
            return;
        };
        let (target, pending) = (recording.target, recording.pending.clone());
        match (target, pending) {
            (Target::Card(cmd), Some(Pending::Card(combo))) => {
                let text = combo.as_ref().map(Combo::text).unwrap_or_default();
                self.bindings.set(cmd, combo);
                self.recording = None;
                self.settings
                    .keys
                    .insert(bindings::id(cmd).into(), text.clone());
                let saved = config::update_settings(&self.settings, |s| {
                    s.keys.insert(bindings::id(cmd).into(), text.clone());
                });
                let note = if saved.is_ok() {
                    "Сочетание сохранено"
                } else {
                    "Не получилось сохранить: после перезапуска сочетание пропадёт"
                };
                self.toast.update(cx, |toast, cx| toast.say(note, cx));
            }
            (Target::Global(action), Some(Pending::Global(spec))) => {
                if self.assign(action, spec, cx) {
                    self.toast
                        .update(cx, |toast, cx| toast.say("Сочетание сохранено", cx));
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
            row.note = Some("Нажми сочетание…".into());
            row.keys.clear();
            row.sub = Some(
                recording
                    .problem
                    .clone()
                    .unwrap_or_else(|| "Esc — отменить, Backspace — убрать сочетание".into())
                    .into(),
            );
            row.sub_is_error = recording.problem.is_some();
        }
        Some(None) => {
            row.note = None;
            row.keys.clear();
            row.tail = Some("без сочетания".into());
            row.sub = Some("Убрать сочетание? Enter — да, Esc — нет".into());
            row.sub_is_error = false;
        }
        Some(Some(chips)) => {
            row.note = None;
            row.keys = chips.into_iter().map(Into::into).collect();
            row.sub = Some("Сохранить? Enter — да, Esc — нет".into());
            row.sub_is_error = false;
        }
    }
    row
}

/// Глобальное сочетание ядра («super+KeyY») — на чипы: ["Win", "Y"].
fn spec_chips(spec: &str) -> Vec<String> {
    hotkey::display(spec)
        .split('+')
        .map(str::to_string)
        .collect()
}
