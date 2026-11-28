//! Как выглядит окно: вход, мини-бар и поиск.

use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use iced::widget::{
    Canvas, Space, button, column, container, image, mouse_area, row, scrollable, stack, text,
    text_input,
};
use iced::{
    Alignment, Background, Border, Color, Element, Gradient, Length, Padding, Pixels, Radians,
    alignment, border, gradient,
};

use crate::app::{App, LIST_ID, Message, Panel, Playback, Row, SEARCH_ID, slot};
use crate::look::{self, Look, MEDIUM, size};
use crate::widgets::{Icon, IconPaint, Timeline};
use yminip_core::hotkey::{self, Action};

// Размеры. Высота окна считается из них же: иначе нижний ряд сплющивается,
// если окно хоть на пиксель ниже содержимого.
const PAD: f32 = 14.0;
const PAD_BOTTOM: f32 = 10.0;
const COVER: f32 = 44.0;
const GAP_TOP: f32 = 12.0;
const TIMELINE: f32 = 48.0;
const GAP_BOTTOM: f32 = 6.0;
const ICON: f32 = 18.0;
const PLAY: f32 = 26.0;
const BUTTON_PAD: f32 = 6.0;
const BUTTON: f32 = ICON + 2.0 * BUTTON_PAD;
const SEARCH_GAP: f32 = 12.0;
/// Поле поиска: строка 20 и отступы по 9.
const INPUT_LINE: f32 = 20.0;
const INPUT: f32 = INPUT_LINE + 18.0;
const LIST_GAP: f32 = 8.0;
pub const ROW_H: f32 = 46.0;
const ROW_GAP: f32 = 2.0;
pub const ROW_PITCH: f32 = ROW_H + ROW_GAP;
/// Список показывает пять строк.
pub const LIST_H: f32 = 5.0 * ROW_PITCH - ROW_GAP;
pub const COLLAPSED: f32 = PAD + COVER + GAP_TOP + TIMELINE + GAP_BOTTOM + BUTTON + PAD_BOTTOM;
/// Высота раскрытой части: поиск или настройки.
const DRAWER: f32 = INPUT + LIST_GAP + LIST_H;
pub const EXPANDED: f32 = COLLAPSED + SEARCH_GAP + DRAWER;
/// Строка с сочетанием в настройках.
const HOTKEY_ROW: f32 = 34.0;
pub const LOGIN: f32 = 140.0;
/// Длинный текст не обрезается посреди буквы, а растворяется на этой ширине.
const FADE_W: f32 = 24.0;

pub fn root(app: &App) -> Element<'_, Message> {
    let look = &app.look;
    let content: Element<_> = if app.api.is_none() {
        container(login(app))
            .height(Length::Fill)
            .align_y(alignment::Vertical::Center)
            .into()
    } else {
        // Всегда колонка с мини-баром первым: визуализатор остаётся на том же месте
        // в дереве виджетов и не теряет своё состояние, когда что-то раскрывают.
        match app.panel {
            Panel::None => column![player(app)].into(),
            Panel::Search => {
                column![player(app), Space::new().height(SEARCH_GAP), search(app)].into()
            }
            Panel::Settings => {
                column![player(app), Space::new().height(SEARCH_GAP), settings(app)].into()
            }
        }
    };
    let panel = container(content)
        .padding(Padding {
            top: PAD,
            right: PAD,
            bottom: PAD_BOTTOM,
            left: PAD,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(look.bg.into()),
            // Там, где углы и тень окна рисует система (Windows 11), своих скруглений нет.
            border: Border::default().rounded(crate::sys::RADIUS),
            text_color: Some(look.text),
            ..Default::default()
        });
    // Нажал на пустое место панели — тащим окно.
    mouse_area(panel).on_press(Message::Drag).into()
}

fn login(app: &App) -> Element<'_, Message> {
    let look = &app.look;
    let mut col = column![text("Вход в Яндекс Музыку").font(MEDIUM).size(size::TITLE)].spacing(10);
    if app.login.expired {
        col = col.push(
            text("Вход истёк, войди заново")
                .size(size::BODY)
                .color(look.dim),
        );
    }
    let body: Element<_> = match (&app.login.code, app.login.failed) {
        (_, true) => column![
            text("Не получилось получить код. Проверь интернет")
                .size(size::BODY)
                .color(look.dim),
            pill(
                look,
                None,
                "Попробовать ещё раз",
                Some(Message::NewCode),
                Pill::Strong
            ),
        ]
        .spacing(10)
        .into(),
        (Some(code), false) => {
            let hint = if app.login.opened {
                "Жду подтверждения на странице…"
            } else {
                "Код уже скопирован. Вставь его на странице и подтверди вход."
            };
            column![
                row![
                    text(code.user_code.as_str())
                        .font(MEDIUM)
                        .size(size::CODE)
                        .color(look.accent()),
                    Space::new().width(Length::Fill),
                    pill(
                        look,
                        None,
                        "Открыть ya.ru/device",
                        Some(Message::OpenLogin),
                        Pill::Strong
                    ),
                ]
                .align_y(Alignment::Center),
                text(hint).size(size::BODY).color(look.dim),
            ]
            .spacing(6)
            .into()
        }
        (None, false) => text("Получаю код для входа…")
            .size(size::BODY)
            .color(look.dim)
            .into(),
    };
    col.push(body).into()
}

fn player(app: &App) -> Element<'_, Message> {
    let look = &app.look;
    let track = app.current();

    let cover: Element<_> = match (&app.cover, track) {
        (Some(h), Some(_)) => image(h.clone())
            .width(COVER)
            .height(COVER)
            .border_radius(6)
            .into(),
        _ => container(Space::new())
            .width(COVER)
            .height(COVER)
            .style(|_| container::Style {
                background: Some(look::REST.into()),
                border: border::rounded(6),
                ..Default::default()
            })
            .into(),
    };
    let (title, artist) = match track {
        Some(t) => (t.title.as_str(), t.artists_short(2)),
        None => (
            "Ничего не играет",
            "Начни печатать, чтобы найти трек".to_string(),
        ),
    };
    let info = column![
        fade(
            text(title)
                .font(MEDIUM)
                .size(size::TITLE)
                .wrapping(text::Wrapping::None),
            look.bg
        ),
        fade(
            text(artist)
                .size(size::BODY)
                .color(look.dim)
                .wrapping(text::Wrapping::None),
            look.bg
        ),
    ]
    .spacing(2)
    .width(Length::Fill);
    let play_icon = if matches!(app.state, Playback::Playing | Playback::Loading) {
        Icon::Pause
    } else {
        Icon::Play
    };
    let controls = row![
        icon_button(look, Icon::Prev, ICON, track.map(|_| Message::Prev), false),
        // Без трека «играть» запускает «Мою волну».
        icon_button(look, play_icon, PLAY, Some(Message::Toggle), false),
        icon_button(
            look,
            Icon::Next,
            ICON,
            app.has_next().then_some(Message::Next),
            false
        ),
    ]
    .align_y(Alignment::Center);
    let top = row![cover, info, controls]
        .spacing(12)
        .align_y(Alignment::Center)
        .height(COVER);

    let duration = track.map_or(Duration::ZERO, |t| Duration::from_millis(t.duration_ms));
    let timeline = Canvas::new(Timeline {
        player: app.player(),
        look,
        // Скрытое окно не анимируем: на macOS перерисовки приходят и скрытому окну.
        live: app.state == Playback::Playing && app.visible,
        frozen: app.state == Playback::Paused,
        position: app.position,
        duration,
        seekable: matches!(app.state, Playback::Playing | Playback::Paused),
    })
    .width(Length::Fill)
    .height(TIMELINE);

    fn small(s: &str, color: Color) -> text::Text<'_> {
        text(s)
            .size(size::SMALL)
            .color(color)
            .wrapping(text::Wrapping::None)
    }
    let status: Element<_> = match app.notice() {
        Some(e) => fade(small(e, look::ERROR), look.bg),
        None if app.wave_starting => small("Запускаю волну…", look.dim).into(),
        None if app.state == Playback::Loading => small("Загружаю…", look.dim).into(),
        None if track.is_some() => row![
            // Цифры у Onest разной ширины: прошедшее время в поле постоянной ширины,
            // иначе «/ 3:55» дёргается каждую секунду.
            container(text(clock(app.position)).size(size::SMALL).color(look.dim))
                .width(32)
                .align_x(alignment::Horizontal::Right),
            text(format!(" / {}", clock(duration)))
                .size(size::SMALL)
                .color(look.dim),
        ]
        .into(),
        None => Space::new().into(),
    };
    let wave = match (track.is_some(), app.wave.is_some()) {
        (false, _) => Pill::Strong,
        (true, true) => Pill::Active,
        (true, false) => Pill::Ghost,
    };
    let bottom = row![
        container(status).width(Length::Fill),
        pill(
            look,
            Some(Icon::Wave),
            "Моя волна",
            Some(Message::StartWave),
            wave
        ),
        icon_button(
            look,
            Icon::Search,
            ICON,
            Some(Message::ToggleSearch),
            app.panel == Panel::Search
        ),
        icon_button(
            look,
            Icon::Settings,
            ICON,
            Some(Message::ToggleSettings),
            app.panel == Panel::Settings
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .height(BUTTON);

    column![
        top,
        Space::new().height(GAP_TOP),
        timeline,
        Space::new().height(GAP_BOTTOM),
        bottom
    ]
    .into()
}

fn search(app: &App) -> Element<'_, Message> {
    let look = &app.look;
    let input = text_input("Трек или исполнитель", &app.query)
        .id(SEARCH_ID)
        .on_input(Message::Query)
        .on_submit(Message::Submit)
        .size(size::TITLE)
        .line_height(Pixels(INPUT_LINE))
        .padding(Padding::from([9, 12]))
        .style(move |_, _| text_input::Style {
            background: look::HOVER.into(),
            border: border::rounded(8),
            icon: look.dim,
            placeholder: look.dim,
            value: look.text,
            selection: Color {
                a: 0.35,
                ..look.accent()
            },
        });

    let hint = |s: String| -> Element<'_, Message> {
        container(text(s).size(size::BODY).color(look.dim))
            .padding([10, 12])
            .height(LIST_H)
            .into()
    };
    let list: Element<_> = if app.results.is_empty() {
        let q = app.query.trim();
        hint(match (app.searching, q.is_empty()) {
            (true, _) => "Ищу…".into(),
            (false, false) => format!("Ничего не нашлось по запросу «{q}»"),
            (false, true) => "Стрелки — выбрать, Enter — включить, Esc — свернуть".into(),
        })
    } else {
        let current = app.current().map(|t| t.id.as_str());
        let rows = app.rows.iter().enumerate().map(|(i, row)| {
            let playing = current == Some(app.results[i].id.as_str());
            result_row(
                look,
                row,
                i,
                app.selected == Some(i),
                playing,
                app.searching,
            )
        });
        scrollable(column(rows).spacing(ROW_GAP))
            .id(LIST_ID)
            .on_scroll(|v| Message::ListScrolled(v.absolute_offset().y))
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new()
                    .width(3)
                    .scroller_width(3)
                    .margin(0)
                    .spacing(5),
            ))
            .style(move |theme, status| {
                let mut s = scrollable::default(theme, status);
                s.vertical_rail.background = None;
                s.vertical_rail.border = border::rounded(2);
                s.vertical_rail.scroller.background = Color::from_rgba(1.0, 1.0, 1.0, 0.18).into();
                s.vertical_rail.scroller.border = border::rounded(2);
                s
            })
            .height(LIST_H)
            .into()
    };
    column![input, Space::new().height(LIST_GAP), list].into()
}

/// Строка результата. Наведение мышью выбирает её, как стрелки: подсветка одна.
/// Настройки: сочетания клавиш и аккаунт.
fn settings(app: &App) -> Element<'_, Message> {
    let look = &app.look;
    let hotkeys = column(Action::ALL.into_iter().map(|a| hotkey_row(app, a)));
    let hint = if app.recording.is_some() {
        "Нажми сочетание. Esc — отмена, Backspace — убрать"
    } else {
        "Нажми на сочетание, чтобы поменять его"
    };
    let account: Element<_> = match &app.account {
        Some(a) => row![
            column![
                text(a.name.as_str()).font(MEDIUM).size(size::BODY),
                text(if a.has_plus {
                    "Плюс подключён"
                } else {
                    "Без Плюса: только отрывки треков"
                })
                .size(size::SMALL)
                .color(look.dim),
            ]
            .spacing(2)
            .width(Length::Fill),
            pill(look, None, "Выйти", Some(Message::Logout), Pill::Ghost),
        ]
        .align_y(Alignment::Center)
        .into(),
        None => row![
            Space::new().width(Length::Fill),
            pill(look, None, "Выйти", Some(Message::Logout), Pill::Ghost),
        ]
        .into(),
    };
    container(
        column![
            hotkeys,
            text(hint).size(size::SMALL).color(look.dim),
            Space::new().height(Length::Fill),
            account,
        ]
        .spacing(8),
    )
    .padding([0, 2])
    .height(DRAWER)
    .into()
}

/// Действие и его сочетание. Клик по сочетанию — записать новое.
fn hotkey_row(app: &App, a: Action) -> Element<'_, Message> {
    let look = &app.look;
    let recording = app.recording == Some(a);
    let spec = app.hotkey(a);
    let (label, color) = match (recording, spec) {
        (true, _) => ("Нажми сочетание…".to_string(), look.text),
        (false, Some(s)) => (hotkey::display(s), look.text),
        (false, None) => ("Не задано".to_string(), look.dim),
    };
    let chip = button(text(label).size(size::BODY).font(MEDIUM).color(color))
        .padding([5, 11])
        .on_press(Message::Record(a))
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let accent = look.accent();
            button::Style {
                background: Some(
                    match (recording, hovered) {
                        (true, _) => Color { a: 0.14, ..accent },
                        (false, true) => look::SELECTED,
                        (false, false) => look::REST,
                    }
                    .into(),
                ),
                border: border::rounded(999)
                    .width(if recording { 1 } else { 0 })
                    .color(accent),
                ..Default::default()
            }
        });
    let line = row![text(a.label()).size(size::BODY).width(Length::Fill), chip]
        .align_y(Alignment::Center)
        .height(HOTKEY_ROW);
    match &app.hotkey_errors[slot(a)] {
        Some(e) => column![line, text(e.as_str()).size(size::SMALL).color(look::ERROR)].into(),
        None => line.into(),
    }
}

fn result_row<'a>(
    look: &'a Look,
    row: &'a Row,
    i: usize,
    selected: bool,
    playing: bool,
    stale: bool,
) -> Element<'a, Message> {
    let under = if selected {
        over(look.bg, look::SELECTED)
    } else {
        look.bg
    };
    let title_color = match (playing, stale) {
        (true, _) => look.accent(),
        // Идёт новый поиск: старые результаты приглушены.
        (false, true) => look.dim,
        (false, false) => look.text,
    };
    let title = text(row.title.as_str())
        .font(MEDIUM)
        .size(size::BODY)
        .color(title_color)
        .wrapping(text::Wrapping::None);
    let artists = text(row.artists.as_str())
        .size(size::SMALL)
        .color(look.dim)
        .wrapping(text::Wrapping::None);
    let content = row![
        column![fade(title, under), fade(artists, under)]
            .spacing(2)
            .width(Length::Fill),
        text(row.length.as_str()).size(size::SMALL).color(look.dim),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let button = button(content)
        .on_press(Message::Pick(i))
        .width(Length::Fill)
        .height(ROW_H)
        .padding([7, 12])
        .style(move |_, _| button::Style {
            background: selected.then(|| look::SELECTED.into()),
            text_color: look.text,
            border: border::rounded(6),
            ..Default::default()
        });
    mouse_area(button).on_enter(Message::Hover(i)).into()
}

/// Текст в одну строку, который у правого края растворяется в фоне `under`.
fn fade<'a>(content: impl Into<Element<'a, Message>>, under: Color) -> Element<'a, Message> {
    let edge = container(Space::new())
        .width(FADE_W)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Gradient(Gradient::Linear(
                gradient::Linear::new(Radians(FRAC_PI_2))
                    .add_stop(0.0, Color { a: 0.0, ..under })
                    .add_stop(1.0, under),
            ))),
            ..Default::default()
        });
    stack![
        container(content).width(Length::Fill).clip(true),
        container(edge)
            .width(Length::Fill)
            .align_x(alignment::Horizontal::Right),
    ]
    .into()
}

/// Цвет фона под полупрозрачной подложкой.
fn over(bg: Color, layer: Color) -> Color {
    let a = layer.a;
    Color::from_rgb(
        bg.r + (layer.r - bg.r) * a,
        bg.g + (layer.g - bg.g) * a,
        bg.b + (layer.b - bg.b) * a,
    )
}

fn icon(icon: Icon, size: f32, color: Color) -> Element<'static, Message> {
    Canvas::new(IconPaint { icon, color })
        .width(size)
        .height(size)
        .into()
}

/// Круглая кнопка-иконка. `active` — подсвечена (например, поиск открыт).
fn icon_button(
    look: &Look,
    i: Icon,
    size: f32,
    on_press: Option<Message>,
    active: bool,
) -> Element<'_, Message> {
    let color = match (on_press.is_some(), active) {
        (false, _) => look.dim,
        (true, true) => look.accent(),
        (true, false) => look.text,
    };
    button(icon(i, size, color))
        .padding(BUTTON_PAD)
        .on_press_maybe(on_press)
        .style(move |_, status| button::Style {
            background: (active
                || matches!(status, button::Status::Hovered | button::Status::Pressed))
            .then(|| look::HOVER.into()),
            border: border::rounded(999),
            ..Default::default()
        })
        .into()
}

#[derive(Clone, Copy, PartialEq)]
enum Pill {
    /// Главное действие: залита акцентом.
    Strong,
    /// Включённый режим (волна играет): лёгкая заливка акцентом.
    Active,
    /// Обычная кнопка: едва заметная подложка.
    Ghost,
}

/// Кнопка-«таблетка» с текстом и, может быть, иконкой.
fn pill<'a>(
    look: &'a Look,
    i: Option<Icon>,
    label: &'a str,
    on_press: Option<Message>,
    kind: Pill,
) -> Element<'a, Message> {
    let fg = if kind == Pill::Strong {
        look.bg
    } else {
        look.text
    };
    let mut content = row![].spacing(6).align_y(Alignment::Center);
    if let Some(i) = i {
        content = content.push(icon(
            i,
            15.0,
            if kind == Pill::Strong {
                fg
            } else {
                look.accent()
            },
        ));
    }
    content = content.push(text(label).size(size::BODY).font(MEDIUM).color(fg));
    button(content)
        .padding([5, 11])
        .on_press_maybe(on_press)
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let accent = look.accent();
            let background = match (kind, hovered) {
                (Pill::Strong, false) => accent,
                (Pill::Strong, true) => Color { a: 0.85, ..accent },
                (Pill::Active, false) => Color { a: 0.14, ..accent },
                (Pill::Active, true) => Color { a: 0.22, ..accent },
                (Pill::Ghost, false) => look::REST,
                (Pill::Ghost, true) => look::SELECTED,
            };
            button::Style {
                background: Some(background.into()),
                border: border::rounded(999),
                ..Default::default()
            }
        })
        .into()
}

pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}
