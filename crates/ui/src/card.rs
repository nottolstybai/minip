//! Карточка: окно плеера. Части (`views/`) рисуют сами, карточка решает, что
//! показать, и раскладывает их.
//!
//! Её `render` gpui выполняет на каждом кадре любой из частей, поэтому в нём только
//! раскладка кэшированных частей. Клавиши слушает строка ввода.
//!
//! - `visibility.rs` — показать, спрятать, закрепить; трей, глобальные сочетания,
//!   второй запуск;
//! - `list.rs` — «Твоё» и поиск над строкой ввода;
//! - `palette.rs` — палитра Ctrl+K и запись сочетаний;
//! - `actions.rs` — сочетания карточки, Esc и команды, которые они запускают;
//! - `lyrics.rs` — текст песни на месте шапки;
//! - `colors.rs` — цвета от обложки и их смена между треками.

mod actions;
mod colors;
mod list;
mod lyrics;
mod palette;
mod visibility;

use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use minip_core::config::{self, Settings};
use minip_core::controller::{Changes, Command};
use minip_core::hotkey::{Action as HotkeyAction, Hotkeys};
use minip_core::tray::Tray;

use crate::bindings::Bindings;
use crate::host::{Changed, Host};
use crate::look::{self, FONT, LINE, Look, TEXT, VIZ_GAP, VIZ_HEIGHT, VIZ_INSET};
use crate::views::glow::Glow;
use crate::views::hero::{self, Hero};
use crate::views::line::{self, Line};
use crate::views::list::{List, Picked};
use crate::views::login::Login;
use crate::views::lyrics::Lyrics;
use crate::views::title::Title;
use crate::views::toast::Toast;
use crate::views::viz::{self, Viz};
use crate::{Start, platform};

/// Низ визуализатора: над строкой ввода с зазором.
const VIZ_BOTTOM: f32 = LINE + VIZ_GAP;
/// Подсказка: высота и насколько её низ выше низа визуализатора.
const TOAST_HEIGHT: f32 = 28.0;
const TOAST_LIFT: f32 = 8.0;

/// Что карточка показывает над строкой ввода.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Шапка и визуализатор (до входа — экран входа).
    Player,
    /// «Твоё»: открыто по ↓ в пустой строке.
    Own,
    /// Результаты поиска: в строке что-то напечатано.
    Search,
    /// Палитра команд (Ctrl+K): строка ввода ищет по командам.
    Palette,
}

pub struct Card {
    host: Entity<Host>,
    hero: Entity<Hero>,
    /// Свечение фона цветами обложки.
    glow: Entity<Glow>,
    title: Entity<Title>,
    /// Текст песни на месте шапки.
    lyrics: Entity<Lyrics>,
    viz: Entity<Viz>,
    toast: Entity<Toast>,
    line: Entity<Line>,
    list: Entity<List>,
    /// Экран входа: вместо шапки и визуализатора, пока человек не вошёл.
    login: Entity<Login>,
    input: Entity<InputState>,
    mode: Mode,
    /// Последний поиск шёл (`searching`): чтобы заметить, когда он закончится.
    was_searching: bool,
    /// Запрос, поиск по которому закончился. Пока запрос не тот (его ещё печатают
    /// или ждут ответа), пустые результаты — не «ничего не нашлось».
    searched: Option<String>,
    /// Режим текста песни (Ctrl+T). Остаётся и у спрятанного окна: закреплённая
    /// карточка с текстом — маленькое караоке.
    lyrics_shown: bool,
    /// Текст на экране сейчас. В режиме текста у трека без слов на экране обычный
    /// плеер, а текст вернётся со следующей песней, где он есть.
    lyrics_view: bool,
    /// У какого трека уже сказали, что текста нет: говорим один раз.
    lyrics_told: Option<String>,
    /// Идёт запись сочетания в палитре.
    recording: Option<palette::Recording>,
    /// Сочетания команд карточки: по умолчанию и свои из настроек.
    bindings: Bindings,
    /// Что не так с каждым глобальным сочетанием (занято другой программой…).
    hotkey_errors: [Option<String>; HotkeyAction::COUNT],
    /// Ключ `--liked`: включить «Мне нравится», когда придёт аккаунт.
    liked_on_account: bool,
    /// Ключ `--play`: сыграть первый результат, как только придёт поиск.
    play_first_result: bool,
    settings: Settings,
    visible: bool,
    pinned: bool,
    /// Когда окно спрятала потеря фокуса: клик по трею сразу после — не «показать».
    blur_hidden_at: Option<Instant>,
    fade: Option<colors::Fade>,
    hotkeys: Option<Hotkeys>,
    tray: Option<Tray>,
    _subscriptions: Vec<Subscription>,
    _outside: Task<()>,
}

impl Card {
    pub fn new(
        start: Start,
        settings: Settings,
        host: Entity<Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        platform::style(window);
        if let Some(at) = settings.window {
            platform::place(window, at);
        }
        let pinned = start.pinned || settings.pinned();

        // Без контекстного меню: в маленьком окне оно вылезает за край, а вставить
        // и так можно через Ctrl+V.
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(line::PLACEHOLDER)
                .context_menu(false)
        });
        let this = cx.weak_entity();
        let line = cx.new(|cx| Line::new(this, input.clone(), cx));
        let effect = start.effect.unwrap_or_else(|| settings.effect());
        let viz = cx.new(|cx| Viz::new(host.clone(), effect, start.fps, window, cx));
        let hero = cx.new(|cx| Hero::new(host.clone(), &viz, pinned, window, cx));
        let glow = cx.new(Glow::new);
        let title = cx.new(|cx| Title::new(host.clone(), &viz, title_room(), cx));
        let toast = cx.new(Toast::new);
        let list = cx.new(List::new);
        let login = cx.new(|cx| Login::new(host.clone(), cx));
        let lyrics = {
            let (host, hero) = (host.clone(), hero.clone());
            cx.new(|cx| Lyrics::new(host, hero, &viz, pinned, window, cx))
        };

        let subscriptions = Self::subscribe(&input, &list, &host, &viz, window, cx);
        let (hotkeys, hotkey_errors) = visibility::register_hotkeys(&settings);
        let problem = hotkey_errors[HotkeyAction::ToggleWindow.index()].clone();
        hero.update(cx, |hero, cx| hero.set_hotkey_problem(problem, cx));
        let (tray, outside) = Self::listen_outside(hotkeys.as_ref(), window, cx);

        host.update(cx, |host, _| host.attach_media(platform::handle(window)));
        // Alt+F4: спрятать, если есть откуда вернуть, иначе выйти.
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |card, cx| card.close_requested(window, cx))
                .unwrap_or(true)
        });

        let visible = !start.hidden;
        if visible {
            // Окно создано невидимым, чтобы не мелькнуть не на своём месте.
            let activate = !start.inactive;
            cx.defer_in(window, move |card, window, cx| {
                card.reveal(activate, window, cx)
            });
        }
        if let Some(query) = &start.play {
            host.update(cx, |host, cx| {
                host.command(Command::SetQuery(query.clone()), cx);
                host.command(Command::SearchNow, cx);
            });
        }
        if start.wave {
            host.update(cx, |host, cx| host.command(Command::StartWave, cx));
        }
        let mut card = Self {
            host,
            hero,
            glow,
            title,
            lyrics,
            viz,
            toast,
            line,
            list,
            login,
            input,
            mode: Mode::Player,
            was_searching: false,
            searched: None,
            lyrics_shown: false,
            lyrics_view: false,
            lyrics_told: None,
            recording: None,
            bindings: Bindings::load(&settings.keys),
            hotkey_errors,
            liked_on_account: start.liked,
            play_first_result: start.play.is_some(),
            settings,
            visible,
            pinned,
            blur_hidden_at: None,
            fade: None,
            hotkeys,
            tray,
            _subscriptions: subscriptions,
            _outside: outside,
        };
        // Обложка могла прийти раньше окна: цвета — сразу её.
        card.recolor(window, cx);
        card.load_shelf(cx);
        if start.lyrics {
            card.toggle_lyrics(cx);
        }
        card
    }

    fn subscribe(
        input: &Entity<InputState>,
        list: &Entity<List>,
        host: &Entity<Host>,
        viz: &Entity<Viz>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let this = cx.weak_entity();
        vec![
            // Сочетания карточки — своя таблица, а не привязки gpui: их переназначают
            // на ходу, а смена привязок gpui перерисовывает окна целиком. Нажатие
            // сверяется с таблицей раньше привязок и строки ввода.
            cx.intercept_keystrokes(move |event, window, cx| {
                let handled = this
                    .update(cx, |card, cx| card.shortcut(&event.keystroke, window, cx))
                    .unwrap_or(false);
                if handled {
                    cx.stop_propagation();
                }
            }),
            cx.subscribe_in(input, window, |card, _, event: &InputEvent, window, cx| {
                card.input_event(event, window, cx)
            }),
            cx.subscribe_in(list, window, |card, _, event: &Picked, window, cx| {
                card.activate(event.0, window, cx)
            }),
            cx.subscribe_in(host, window, |card, _, event: &Changed, window, cx| {
                card.changed(event.0, window, cx)
            }),
            // Клик по визуализатору: следующий эффект.
            cx.subscribe(viz, |card, _, _: &viz::NextEffect, cx| card.next_effect(cx)),
            cx.observe_window_activation(window, |card, window, cx| {
                card.activation_changed(window, cx)
            }),
        ]
    }

    fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.command(command, cx));
    }

    fn input_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            // В палитре строка ищет по командам, а не по музыке.
            InputEvent::Change if self.mode == Mode::Palette => {
                self.refresh_list(cx);
                self.list.update(cx, |list, cx| list.select(0, cx));
            }
            InputEvent::Change => {
                let query = self.input.read(cx).text().to_string();
                let empty = query.is_empty();
                self.command(Command::SetQuery(query), cx);
                self.query_changed(empty, cx);
            }
            InputEvent::PressEnter { .. } => self.enter(window, cx),
            _ => {}
        }
    }

    fn line_is_empty(&self, cx: &App) -> bool {
        self.input.read(cx).text().len() == 0
    }

    fn clear_line(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.clean(window, cx));
    }

    fn changed(&mut self, changed: Changes, window: &mut Window, cx: &mut Context<Self>) {
        // `--liked`: «Мне нравится» играет, как только известен аккаунт (до него
        // контроллер не знает, чьи это лайки).
        if self.liked_on_account
            && changed.contains(Changes::ACCOUNT)
            && self.host.read(cx).ctl().account().is_some()
        {
            self.liked_on_account = false;
            self.command(Command::PlayLiked, cx);
        }
        if self.play_first_result && changed.contains(Changes::SEARCH) {
            let search = self.host.read(cx).ctl().search();
            if !search.searching && !search.results.is_empty() {
                self.play_first_result = false;
                self.command(Command::PlayResult(0), cx);
            }
        }
        // Новый код входа — сразу в буфер обмена: останется вставить его на сайте.
        if changed.contains(Changes::CODE_ISSUED)
            && let Some(code) = &self.host.read(cx).ctl().login().code
        {
            cx.write_to_clipboard(ClipboardItem::new_string(code.user_code.clone()));
        }
        if changed.contains(Changes::COVER) {
            self.recolor(window, cx);
        }
        if changed.contains(Changes::VOLUME) {
            let level = self.host.read(cx).ctl().volume();
            self.toast.update(cx, |toast, cx| toast.volume(level, cx));
        }
        if changed.contains(Changes::SHUFFLE) {
            let text = if self.host.read(cx).ctl().shuffle() {
                "Вперемешку"
            } else {
                "По порядку"
            };
            self.toast.update(cx, |toast, cx| toast.say(text, cx));
        }
        if self.lyrics_shown && changed.intersects(Changes::LYRICS | Changes::QUEUE) {
            self.sync_lyrics_view(cx);
        }
        // До обновления списка: от этого зависит, писать ли «Ничего не нашлось».
        if changed.contains(Changes::SEARCH) {
            self.note_search_done(cx);
        }
        if self.mode != Mode::Player && changed.intersects(list::changes()) {
            self.refresh_list(cx);
        }
        // Вошли или вышли: экран входа сменяется плеером и обратно.
        if changed.contains(Changes::AUTH) {
            if self.mode != Mode::Palette {
                self.set_mode(Mode::Player, cx);
            }
            self.load_shelf(cx);
            cx.notify();
        }
    }

    /// Поменять настройки и записать их в файл.
    fn change_settings(&mut self, change: impl Fn(&mut Settings)) -> minip_core::Result<()> {
        change(&mut self.settings);
        config::update_settings(&self.settings, change)
    }

    /// То же, а если записать не вышло — только в лог.
    fn save(&mut self, change: impl Fn(&mut Settings)) {
        if let Err(e) = self.change_settings(change) {
            eprintln!("minip: {e}");
        }
    }
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ctl = self.host.read(cx).ctl();
        let signed_in = ctl.signed_in();
        // Ничего не играет: на месте визуализатора полка своего, его самого нет.
        let idle = ctl.current().is_none() && !ctl.wave_starting();
        let player = self.mode == Mode::Player;
        // У каждой части — точный размер: без него gpui не может её кэшировать.
        let card = div()
            .size_full()
            .relative()
            .bg(cx.global::<Look>().bg)
            .text_color(TEXT)
            .font_family(FONT)
            // Свечение — самый нижний слой, под всем остальным.
            .child(
                self.glow
                    .clone()
                    .cached(StyleRefinement::default().absolute().inset_0()),
            );
        if player && !signed_in {
            return card
                .child(drag_zone(LINE))
                .child(self.login.clone().cached(above(LINE)))
                .child(self.line.clone().cached(line_area()));
        }
        if player && idle {
            return card
                .child(drag_zone(LINE))
                .child(self.hero.clone().cached(above(LINE)))
                .child(self.title.clone().cached(title_area(true)))
                .child(self.toast.clone().cached(toast_area()))
                .child(self.line.clone().cached(line_area()));
        }
        // С текстом песни визуализатор сжат в полосу.
        let viz_height = if self.lyrics_view {
            viz::BARE
        } else {
            VIZ_HEIGHT
        };
        let header_bottom = VIZ_BOTTOM + viz_height;
        let card = card.child(self.viz.clone().cached(viz_area(viz_height)));
        let card = if !player {
            // Список — на месте шапки, поверх приглушённого визуализатора.
            card.child(self.list.clone().cached(above(LINE)))
        } else if self.lyrics_view {
            card.child(drag_zone(header_bottom))
                .child(self.lyrics.clone().cached(above(header_bottom)))
        } else {
            card.child(drag_zone(header_bottom))
                .child(self.hero.clone().cached(above(header_bottom)))
                .child(self.title.clone().cached(title_area(false)))
        };
        card.child(self.toast.clone().cached(toast_area()))
            .child(self.line.clone().cached(line_area()))
    }
}

/// Сколько места в строке шапки достаётся названию: от обложки до сердца.
fn title_room() -> f32 {
    look::WIDTH - 2.0 * hero::PAD - hero::COVER - hero::GAP - hero::HEART_ROOM
}

/// Вся ширина карточки над тем, что ниже `bottom` пикселей от низа.
fn above(bottom: f32) -> StyleRefinement {
    StyleRefinement::default()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(px(bottom))
}

/// Строка ввода внизу.
fn line_area() -> StyleRefinement {
    StyleRefinement::default()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(LINE))
}

fn viz_area(height: f32) -> StyleRefinement {
    StyleRefinement::default()
        .absolute()
        .left(px(VIZ_INSET))
        .right(px(VIZ_INSET))
        .bottom(px(VIZ_BOTTOM))
        .h(px(height))
}

/// Подсказка — поверх нижних рядов визуализатора, над шкалой трека.
fn toast_area() -> StyleRefinement {
    StyleRefinement::default()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(VIZ_BOTTOM + TOAST_LIFT))
        .h(px(TOAST_HEIGHT))
}

/// Название — в строке шапки справа от обложки, отдельной частью: оно движется.
/// На старте плитка волны меньше обложки и ниже: название ближе к краю и ниже.
fn title_area(idle: bool) -> StyleRefinement {
    let (tile, top) = if idle {
        (hero::IDLE_TILE, hero::IDLE_TOP + hero::IDLE_TITLE_DROP)
    } else {
        (hero::COVER, hero::PAD)
    };
    StyleRefinement::default()
        .absolute()
        .left(px(hero::PAD + tile + hero::GAP))
        .top(px(top))
        .w(px(title_room()))
        .h(px(hero::TITLE_HEIGHT))
}

/// Пустое место над всем, что ниже `bottom` пикселей от низа: за него карточку
/// можно перетащить. Зона лежит под шапкой (или экраном входа), поэтому сердце
/// и булавка ловят клик сами.
///
/// Зона — здесь, а не в кэшированной части: часть, взятую из кэша, gpui переносит
/// в кадр без её зон окна (`reuse_paint` не копирует `window_control_hitboxes`).
/// Тогда карточка перетаскивалась бы, только если последний кадр перерисовал
/// шапку, а на кадрах визуализатора это почти никогда. Корень рисуется на каждом
/// кадре.
///
/// Зоны окна gpui понимает только на Windows: на macOS окно тащится от нажатия.
fn drag_zone(bottom: f32) -> Div {
    let zone = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(px(bottom))
        .window_control_area(WindowControlArea::Drag);
    #[cfg(target_os = "macos")]
    let zone = zone.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move());
    zone
}
