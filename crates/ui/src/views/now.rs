//! Что сейчас играет — пока текстом. На этапе «лицо карточки» это место займут
//! обложка, шапка и подсказки из прототипа.

use std::fmt::Write as _;

use gpui_kit::*;
use minip_core::ErrorKind;
use minip_core::controller::{Changes, Controller, Notice, Playback, Source};

use crate::host::{Changed, Host};
use crate::look::{DIM, ERROR, TEXT};
use crate::views::viz::{Second, Viz};

pub struct Now {
    host: Entity<Host>,
    pinned: bool,
    /// Короткая подпись от карточки: почему команда не сработала.
    hint: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl Now {
    pub fn new(
        host: Entity<Host>,
        viz: &Entity<Viz>,
        pinned: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        // Всё, что здесь написано текстом.
        let mine = Changes::AUTH
            | Changes::LOGIN
            | Changes::ACCOUNT
            | Changes::PLAYBACK
            | Changes::QUEUE
            | Changes::WAVE
            | Changes::SEARCH
            | Changes::NOTICE
            | Changes::VOLUME
            | Changes::SHUFFLE;
        let changed = cx.subscribe(&host, move |this, _, event: &Changed, cx| {
            if event.0.intersects(mine) {
                this.hint = None;
                cx.notify();
            }
        });
        // Время трека: своих часов нет, секунды отсчитывает визуализатор на своих
        // кадрах. Пока он не рисует (пауза, тишина), время и не меняется.
        let second = cx.subscribe(viz, |_, _, _: &Second, cx| cx.notify());
        Self {
            host,
            pinned,
            hint: None,
            _subscriptions: [changed, second],
        }
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        cx.notify();
    }

    pub fn set_hint(&mut self, hint: &'static str, cx: &mut Context<Self>) {
        self.hint = Some(hint.into());
        cx.notify();
    }
}

impl Render for Now {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.host.read(cx).ctl();
        let (title, sub) = headline(c);
        let state = state_line(c, self.pinned);
        let note = self
            .hint
            .clone()
            .map(|h| (h, DIM))
            .or_else(|| notice(c).map(|n| (n.into(), ERROR)))
            .or_else(|| search_line(c).map(|s| (s.into(), DIM)));

        div()
            // Пустое место карточки — за него её можно перетащить.
            .window_control_area(WindowControlArea::Drag)
            .size_full()
            .px(px(18.))
            .pt(px(18.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(TEXT)
                    .truncate()
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(DIM)
                    .truncate()
                    .child(sub),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(DIM)
                    .truncate()
                    .child(state),
            )
            .children(note.map(|(text, color)| {
                div()
                    .text_size(px(12.))
                    .text_color(color)
                    .truncate()
                    .child(text)
            }))
    }
}

fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Название и подпись: трек, вход или приглашение начать.
fn headline(c: &Controller) -> (SharedString, SharedString) {
    if !c.signed_in() {
        let login = c.login();
        return match &login.code {
            Some(code) => (
                format!("Код: {}", code.user_code).into(),
                "Код уже в буфере обмена · Enter откроет ya.ru/device".into(),
            ),
            None if login.failed => (
                "Не получилось получить код".into(),
                "Enter — попробовать снова".into(),
            ),
            None => ("Вход в Яндекс Музыку".into(), "Получаю код…".into()),
        };
    }
    match c.current() {
        Some(t) => {
            let title = match &t.version {
                Some(v) => format!("{} ({v})", t.title),
                None => t.title.clone(),
            };
            (title.into(), t.artists_line().into())
        }
        None if c.wave_starting() => ("Моя волна".into(), "Запускаю…".into()),
        None => ("minip".into(), "Пробел — «Моя волна», буквы — поиск".into()),
    }
}

fn state_line(c: &Controller, pinned: bool) -> SharedString {
    let mut s = String::new();
    if let Some(t) = c.current() {
        s.push_str(match c.playback() {
            Playback::Idle => "тишина",
            Playback::Loading => "загрузка…",
            Playback::Playing => "играет",
            Playback::Paused => "пауза",
        });
        let _ = write!(
            s,
            " · {} / {}",
            clock(c.position().as_millis() as u64),
            clock(t.duration_ms)
        );
        match c.queue().source() {
            Some(Source::Wave) => s.push_str(" · Моя волна"),
            Some(Source::Search { query }) => {
                let _ = write!(s, " · поиск «{query}»");
            }
            None => {}
        }
        s.push_str(" · ");
    }
    let _ = write!(s, "громкость {:.0}%", c.volume() * 100.0);
    if c.shuffle() {
        s.push_str(" · вперемешку");
    }
    if pinned {
        s.push_str(" · закреплено");
    }
    s.into()
}

fn notice(c: &Controller) -> Option<&'static str> {
    Some(match c.notice()? {
        Notice::TrackFailed => "Трек не загрузился — играю следующий",
        Notice::Failed(ErrorKind::Audio) => "Нет звука: не получилось открыть устройство",
        Notice::Failed(ErrorKind::Network) => "Нет связи",
        Notice::Failed(ErrorKind::Server) => "Сервер не ответил",
        Notice::Failed(_) => "Не получилось",
    })
}

/// Временная замена списку результатов: сколько нашлось и что сыграет Enter.
fn search_line(c: &Controller) -> Option<String> {
    let search = c.search();
    if search.query.is_empty() {
        return None;
    }
    Some(match search.results.first() {
        _ if search.searching => "Ищу…".to_string(),
        None => "Ничего не нашлось".to_string(),
        Some(t) => format!(
            "Найдено {} · Enter — {} — {}",
            search.results.len(),
            t.artists_short(2),
            t.title
        ),
    })
}
