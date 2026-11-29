//! Строка ввода внизу карточки. Фокус всегда в ней, поэтому здесь же слушаются
//! клавиши карточки: это представление пересобирается только при печати,
//! а не на каждом кадре визуализатора.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use minip_core::controller::Command;

use crate::card::Card;
use crate::icons;
use crate::keys::{self, *};
use crate::look::{DIM, Look, REST, TEXT};

/// Шаг громкости на одно нажатие.
const VOLUME_STEP: f32 = 0.05;
/// Шаг перемотки, секунды.
const SEEK_STEP: i32 = 10;

/// Подсказки в пустой строке: в плеере и в палитре.
pub const PLACEHOLDER: &str = "Поиск · Ctrl+K — команды";
pub const PLACEHOLDER_PALETTE: &str = "Команда или настройка";

pub struct Line {
    card: WeakEntity<Card>,
    input: Entity<InputState>,
    /// Открыта палитра: перед строкой метка «Палитра».
    palette: bool,
    _look: Subscription,
}

impl Line {
    pub fn new(card: WeakEntity<Card>, input: Entity<InputState>, cx: &mut Context<Self>) -> Self {
        Self {
            card,
            input,
            palette: false,
            // Метка палитры красится акцентом обложки.
            _look: cx.observe_global::<Look>(|line, cx| {
                if line.palette {
                    cx.notify();
                }
            }),
        }
    }

    pub fn set_palette(&mut self, palette: bool, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chip = self.palette.then(|| {
            div()
                .flex_none()
                .px(px(9.))
                .py(px(2.))
                .rounded_full()
                .bg(cx.global::<Look>().at(0.0, 0.16))
                .text_size(px(12.))
                .text_color(TEXT)
                .child("Палитра")
        });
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
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_t_1()
            .border_color(REST)
            .children(chip)
            .child(icons::icon(icons::SEARCH, 16.).text_color(DIM))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(15.))
                    .child(Input::new(&self.input).appearance(false)),
            )
    }
}
