//! Строка ввода внизу карточки. Фокус всегда в ней, поэтому здесь же слушаются
//! клавиши карточки: это представление пересобирается только при печати,
//! а не на каждом кадре визуализатора.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use minip_core::controller::Command;

use crate::card::Card;
use crate::keys::{self, *};

/// Шаг громкости на одно нажатие.
const VOLUME_STEP: f32 = 0.05;
/// Шаг перемотки, секунды.
const SEEK_STEP: i32 = 10;

pub struct Line {
    card: WeakEntity<Card>,
    input: Entity<InputState>,
}

impl Line {
    pub fn new(card: WeakEntity<Card>, input: Entity<InputState>) -> Self {
        Self { card, input }
    }

    /// Обработчик клавиши: зовёт карточку.
    fn on<A: 'static>(
        &self,
        f: impl Fn(&mut Card, &mut Window, &mut Context<Card>) + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        let card = self.card.clone();
        move |_, window, cx| {
            let _ = card.update(cx, |card, cx| f(card, window, cx));
        }
    }

    fn send<A: 'static>(&self, command: Command) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        self.on(move |card, _, cx| card.command(command.clone(), cx))
    }
}

impl Render for Line {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(keys::CARD)
            .on_action(self.on::<PlayPause>(|card, _, cx| card.space(cx)))
            .on_action(self.on::<Back>(Card::back))
            .on_action(self.on::<SelectNext>(|card, _, cx| card.select_next(cx)))
            .on_action(self.on::<SelectPrev>(|card, _, cx| card.select_prev(cx)))
            .on_action(self.on::<OpenPalette>(Card::toggle_palette))
            .on_action(self.on::<OpenHotkeys>(Card::open_hotkeys))
            .on_action(self.on::<TogglePin>(|card, _, cx| card.toggle_pin(cx)))
            .on_action(self.on::<ToggleShuffle>(|card, _, cx| card.toggle_shuffle(cx)))
            .on_action(self.send::<Like>(Command::ToggleLike))
            .on_action(self.send::<Dislike>(Command::Dislike))
            .on_action(self.send::<NextTrack>(Command::Next))
            .on_action(self.send::<PrevTrack>(Command::Prev))
            .on_action(self.send::<VolumeUp>(Command::VolumeBy(VOLUME_STEP)))
            .on_action(self.send::<VolumeDown>(Command::VolumeBy(-VOLUME_STEP)))
            .on_action(self.send::<SeekForward>(Command::SeekBy(SEEK_STEP)))
            .on_action(self.send::<SeekBack>(Command::SeekBy(-SEEK_STEP)))
            .on_action(|_: &Nothing, _, _| {})
            .size_full()
            .px(px(8.))
            .flex()
            .items_center()
            .border_t_1()
            .border_color(crate::look::REST)
            .child(Input::new(&self.input).appearance(false))
    }
}
