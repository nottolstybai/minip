//! Команды карточки: что делают её сочетания (`bindings.rs`), Esc и клик по
//! визуализатору.

use gpui_kit::*;
use minip_core::controller::Command;
use minip_core::visual::EffectKind;

use super::{Card, Mode};
use crate::bindings::Combo;
use crate::commands::Cmd;
use crate::views::viz;

/// Шаг громкости на одно нажатие.
pub(super) const VOLUME_STEP: f32 = 0.05;
/// Шаг перемотки, секунды.
const SEEK_STEP: i32 = 10;

impl Card {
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
        // Сочетание без Ctrl, Alt и Win (пробел, F1–F24) срабатывает, только пока
        // строка пуста: иначе пробел — просто символ в запросе.
        if !combo.has_modifier() && !self.line_is_empty(cx) {
            return false;
        }
        self.exec(cmd, window, cx);
        true
    }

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
            Cmd::Like => self.like(cx),
            Cmd::Dislike => self.dislike(cx),
            Cmd::Own => self.open_own(cx),
            Cmd::Liked => self.command(Command::PlayLiked, cx),
            Cmd::Lyrics => self.toggle_lyrics(cx),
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

    /// Esc: по очереди стереть запрос, закрыть список или палитру, убрать текст
    /// песни, спрятать окно.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty = self.line_is_empty(cx);
        if self.mode == Mode::Palette {
            if empty {
                self.done(window, cx);
            } else {
                self.clear_line(window, cx);
            }
        } else if !empty {
            self.clear_line(window, cx);
            self.set_mode(Mode::Player, cx);
        } else if self.mode == Mode::Own {
            self.set_mode(Mode::Player, cx);
        } else if self.lyrics_view {
            self.toggle_lyrics(cx);
        } else {
            self.hide(window, cx);
        }
    }

    /// Лайк текущему треку (или снять) — с подсказкой, что вышло.
    pub(super) fn like(&mut self, cx: &mut Context<Self>) {
        self.command(Command::ToggleLike, cx);
        let ctl = self.host.read(cx).ctl();
        let Some(track) = ctl.current() else { return };
        let text = if ctl.is_liked(track) {
            "Добавлено в «Мне нравится»"
        } else {
            "Убрано из «Мне нравится»"
        };
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    /// Дизлайк: трек пропускается, волна запоминает.
    pub(super) fn dislike(&mut self, cx: &mut Context<Self>) {
        let ctl = self.host.read(cx).ctl();
        if ctl.current().is_none() {
            return;
        }
        let text = if ctl.in_wave() {
            "Дизлайк: волна больше его не поставит"
        } else {
            "Дизлайк: трек пропущен"
        };
        self.command(Command::Dislike, cx);
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        if self.host.read(cx).ctl().can_shuffle() {
            self.command(Command::ToggleShuffle, cx);
        } else {
            self.toast.update(cx, |toast, cx| {
                toast.say("Волна и так подбирается на ходу", cx)
            });
        }
    }

    /// Tab и клик по визуализатору: следующий эффект.
    pub fn next_effect(&mut self, cx: &mut Context<Self>) {
        let kind = self.viz.read(cx).effect().next();
        self.set_effect(kind, cx);
    }

    /// Shift+Tab: предыдущий эффект.
    pub fn prev_effect(&mut self, cx: &mut Context<Self>) {
        let kind = self.viz.read(cx).effect().previous();
        self.set_effect(kind, cx);
    }

    /// Показать эффект и запомнить его до следующего запуска.
    fn set_effect(&mut self, kind: EffectKind, cx: &mut Context<Self>) {
        self.viz.update(cx, |viz, cx| viz.set_effect(kind, cx));
        self.save(|s| s.effect = Some(kind.id().into()));
        self.toast
            .update(cx, |toast, cx| toast.say(viz::announce(kind), cx));
    }
}
