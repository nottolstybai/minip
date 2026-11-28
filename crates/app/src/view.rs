//! Как выглядит окно: вход, мини-бар и поиск.

use std::time::Duration;

use iced::widget::{
    Canvas, Space, button, column, container, image, mouse_area, row, scrollable, text, text_input,
};
use iced::{Alignment, Border, Color, Element, Length, Padding, border};

use crate::app::{App, Message, SEARCH_ID};
use crate::look::{Look, MEDIUM};
use crate::widgets::{Icon, IconPaint, Timeline};

// Размеры мини-бара. Высота окна считается из них же: иначе нижний ряд
// сплющивается, если окно хоть на пиксель ниже содержимого.
const PAD: f32 = 14.0;
const COVER: f32 = 52.0;
const TIMELINE: f32 = 32.0;
/// Кнопка-иконка: 18 + отступы по 6.
const BUTTON: f32 = 30.0;
const GAP_TOP: f32 = 10.0;
const GAP_BOTTOM: f32 = 6.0;
const SEARCH_GAP: f32 = 14.0;
/// Высота поиска под мини-баром: поле и шесть строк результатов.
const SEARCH: f32 = 300.0;

pub const COLLAPSED: f32 = PAD * 2.0 + COVER + GAP_TOP + TIMELINE + GAP_BOTTOM + BUTTON;
pub const EXPANDED: f32 = COLLAPSED + SEARCH_GAP + SEARCH;

const ERROR: Color = Color::from_rgb(1.0, 0.54, 0.48);

pub fn root(app: &App) -> Element<'_, Message> {
    let look = &app.look;
    let content: Element<_> = if app.api.is_none() {
        login(app)
    } else if app.expanded {
        column![player(app), search(app)].spacing(SEARCH_GAP).into()
    } else {
        player(app)
    };
    let panel = container(content)
        .padding(PAD)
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
    let heading = text("Вход в Яндекс Музыку").font(MEDIUM).size(15);
    let body: Element<_> = match (&app.login.code, &app.login.failed) {
        (_, Some(err)) => column![
            text(err.as_str()).size(12.5).color(ERROR),
            pill(
                look,
                None,
                "Получить новый код",
                Some(Message::NewCode),
                false
            ),
        ]
        .spacing(10)
        .into(),
        (Some(code), None) => column![
            row![
                text(code.user_code.as_str())
                    .font(MEDIUM)
                    .size(30)
                    .color(look.accent()),
                Space::new().width(Length::Fill),
                pill(
                    look,
                    None,
                    "Открыть ya.ru/device",
                    Some(Message::OpenLogin),
                    true
                ),
            ]
            .align_y(Alignment::Center),
            text("Код уже в буфере обмена. Вставь его на странице и нажми «Разрешить».")
                .size(12.5)
                .color(look.dim),
        ]
        .spacing(8)
        .into(),
        (None, None) => text("Получаю код для входа…")
            .size(12.5)
            .color(look.dim)
            .into(),
    };
    column![heading, body].spacing(12).into()
}

fn player(app: &App) -> Element<'_, Message> {
    let look = &app.look;
    let track = app.current();

    let cover: Element<_> = match &app.cover {
        Some(h) if track.is_some() => image(h.clone())
            .width(COVER)
            .height(COVER)
            .border_radius(8)
            .into(),
        _ => container(icon(Icon::Wave, 22.0, look.accent()))
            .center(COVER)
            .style(move |_| container::Style {
                background: Some(look.hover.into()),
                border: border::rounded(8),
                ..Default::default()
            })
            .into(),
    };
    let (title, artist) = match track {
        Some(t) => (t.title.as_str(), t.artists_line()),
        None => (
            "Ничего не играет",
            "Включи «Мою волну» или найди трек".to_string(),
        ),
    };
    let info = column![
        text(title)
            .font(MEDIUM)
            .size(15)
            .wrapping(text::Wrapping::None),
        text(artist)
            .size(12.5)
            .color(look.dim)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(3)
    .width(Length::Fill)
    .clip(true);
    let play_icon = if app.paused || track.is_none() {
        Icon::Play
    } else {
        Icon::Pause
    };
    let has_track = track.is_some();
    let controls = row![
        icon_button(look, Icon::Prev, 18.0, has_track.then_some(Message::Prev)),
        icon_button(look, play_icon, 22.0, has_track.then_some(Message::Toggle)),
        icon_button(look, Icon::Next, 18.0, has_track.then_some(Message::Next)),
    ]
    .align_y(Alignment::Center);
    let top = row![cover, info, controls]
        .spacing(12)
        .align_y(Alignment::Center);

    let duration = track.map_or(Duration::ZERO, |t| Duration::from_millis(t.duration_ms));
    let progress = if duration.is_zero() {
        0.0
    } else {
        (app.position.as_secs_f32() / duration.as_secs_f32()).min(1.0)
    };
    let timeline = Canvas::new(Timeline {
        bars: &app.bars,
        progress,
        look,
        seekable: has_track && !app.loading,
    })
    .width(Length::Fill)
    .height(TIMELINE);

    let status: Element<_> = match &app.error {
        Some(e) => text(e.as_str())
            .size(11.5)
            .color(ERROR)
            .wrapping(text::Wrapping::None)
            .into(),
        None if app.loading => text("Загружаю…").size(11.5).color(look.dim).into(),
        None if has_track => text(format!("{} / {}", clock(app.position), clock(duration)))
            .size(11.5)
            .color(look.dim)
            .into(),
        None => Space::new().into(),
    };
    let bottom = row![
        container(status).width(Length::Fill).clip(true),
        pill(
            look,
            Some(Icon::Wave),
            "Моя волна",
            Some(Message::StartWave),
            false
        ),
        icon_button(look, Icon::Search, 18.0, Some(Message::ToggleSearch)),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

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
        .size(14)
        .padding(Padding::from([9, 12]))
        .style(move |_, _| text_input::Style {
            background: look.hover.into(),
            border: border::rounded(10),
            icon: look.dim,
            placeholder: look.dim,
            value: look.text,
            selection: Color {
                a: 0.35,
                ..look.accent()
            },
        });

    let hint = |s: String| -> Element<'_, Message> {
        container(text(s).size(12.5).color(look.dim))
            .padding([10, 12])
            .into()
    };
    let list: Element<_> = if app.searching && app.results.is_empty() {
        hint("Ищу…".into())
    } else if app.results.is_empty() && !app.query.trim().is_empty() && !app.searching {
        hint(format!(
            "Ничего не нашлось по запросу «{}»",
            app.query.trim()
        ))
    } else if app.results.is_empty() {
        hint("Найди трек по названию или исполнителю. Enter включает выбранный.".into())
    } else {
        let current = app.current().map(|t| t.id.as_str());
        let rows = app.results.iter().enumerate().map(|(i, t)| {
            result_row(
                look,
                t,
                i,
                app.selected == Some(i),
                current == Some(t.id.as_str()),
            )
        });
        scrollable(column(rows).spacing(2))
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new()
                    .width(4)
                    .scroller_width(4)
                    .margin(2),
            ))
            .style(move |theme, status| {
                let mut s = scrollable::default(theme, status);
                s.vertical_rail.background = None;
                s.vertical_rail.border = border::rounded(2);
                s.vertical_rail.scroller.background = Color::from_rgba(1.0, 1.0, 1.0, 0.18).into();
                s.vertical_rail.scroller.border = border::rounded(2);
                s
            })
            .height(Length::Fill)
            .into()
    };
    column![input, list].spacing(8).height(SEARCH).into()
}

fn result_row<'a>(
    look: &'a Look,
    t: &'a yminip_core::model::Track,
    i: usize,
    selected: bool,
    playing: bool,
) -> Element<'a, Message> {
    let title = text(t.title.as_str())
        .font(MEDIUM)
        .size(13.5)
        .wrapping(text::Wrapping::None)
        .color(if playing { look.accent() } else { look.text });
    let artist = text(t.artists_line())
        .size(12)
        .color(look.dim)
        .wrapping(text::Wrapping::None);
    let length = text(clock(Duration::from_millis(t.duration_ms)))
        .size(11.5)
        .color(look.dim);
    let content = row![
        column![title, artist]
            .spacing(2)
            .width(Length::Fill)
            .clip(true),
        length
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    button(content)
        .on_press(Message::Pick(i))
        .width(Length::Fill)
        .padding([7, 10])
        .style(move |_, status| button::Style {
            background: (selected
                || matches!(status, button::Status::Hovered | button::Status::Pressed))
            .then(|| look.hover.into()),
            text_color: look.text,
            border: border::rounded(8),
            ..Default::default()
        })
        .into()
}

fn icon(icon: Icon, size: f32, color: Color) -> Element<'static, Message> {
    Canvas::new(IconPaint { icon, color })
        .width(size)
        .height(size)
        .into()
}

fn icon_button(look: &Look, i: Icon, size: f32, on_press: Option<Message>) -> Element<'_, Message> {
    let enabled = on_press.is_some();
    button(icon(i, size, if enabled { look.text } else { look.dim }))
        .padding((BUTTON - 18.0) / 2.0)
        .on_press_maybe(on_press)
        .style(move |_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| look.hover.into()),
            border: border::rounded(999),
            ..Default::default()
        })
        .into()
}

/// Кнопка-«таблетка» с текстом и, может быть, иконкой. `strong` — залитая акцентом.
fn pill<'a>(
    look: &'a Look,
    i: Option<Icon>,
    label: &'a str,
    on_press: Option<Message>,
    strong: bool,
) -> Element<'a, Message> {
    let fg = if strong { look.bg } else { look.text };
    let mut content = row![].spacing(6).align_y(Alignment::Center);
    if let Some(i) = i {
        content = content.push(icon(i, 15.0, if strong { fg } else { look.accent() }));
    }
    content = content.push(
        text(label)
            .size(12.5)
            .font(MEDIUM)
            .color(Color { a: 1.0, ..fg }),
    );
    button(content)
        .padding([5, 11])
        .on_press_maybe(on_press)
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(match (strong, hovered) {
                    (true, false) => look.accent().into(),
                    (true, true) => Color {
                        a: 0.85,
                        ..look.accent()
                    }
                    .into(),
                    (false, true) => look.hover.into(),
                    (false, false) => Color::TRANSPARENT.into(),
                }),
                border: border::rounded(999),
                ..Default::default()
            }
        })
        .into()
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}
