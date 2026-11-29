//! Шапка карточки: обложка, название, исполнители, источник и время, значок
//! «Закреплено». На старте вместо обложки — плитка «Моей волны», под шапкой — полка
//! своего.
//!
//! Обложку, сердце и булавку так же рисует компактная шапка текста песни.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::*;
use minip_core::controller::{Changes, Command, Controller, Playback, Source};
use minip_core::cover::Cover;

use crate::host::{Changed, Host};
use crate::icons;
use crate::look::{DIM, ERROR, Look, REST};
use crate::notices::{self, Tone};
use crate::views::chip;
use crate::views::viz::{Second, Viz};

/// Отступ шапки от краёв карточки.
pub const PAD: f32 = 18.0;
/// Сторона обложки и зазор между ней и текстом.
pub const COVER: f32 = 76.0;
pub const GAP: f32 = 14.0;
/// Высота строки названия.
pub const TITLE_HEIGHT: f32 = 24.0;
/// Сторона булавки «окно закреплено».
pub(super) const PIN_SIZE: f32 = 14.0;
/// Сердце справа и место, которое оно отнимает у названия.
const HEART: f32 = 22.0;
pub const HEART_ROOM: f32 = HEART + GAP;
/// Скругление обложки и плиток.
const CORNER: f32 = 6.0;
/// Непрозрачность акцента под значком на плитке без обложки.
const TINT: f32 = 0.22;
/// Полка на старте: сколько плиток, их сторона, зазор, значок без обложки и отступ
/// от шапки.
const SHELF_TILES: usize = 5;
const SHELF_TILE: f32 = 72.0;
const SHELF_GAP: f32 = 11.0;
const SHELF_ICON: f32 = 26.0;
const SHELF_TOP: f32 = 30.0;
/// Плитка «Моей волны» на старте и насколько название ниже её верха: название
/// с клавишей под ним стоят посередине плитки.
pub const IDLE_TILE: f32 = 60.0;
pub const IDLE_TITLE_DROP: f32 = 4.0;
/// Отступ шапки сверху на старте. Вместе с `SHELF_TOP` делит свободное место над
/// строкой ввода поровну: сверху, между шапкой и полкой и снизу.
pub const IDLE_TOP: f32 = 34.0;

pub struct Hero {
    host: Entity<Host>,
    /// Обложка, готовая к показу. Картинка лежит в видеопамяти, пока её не освободят.
    picture: Option<Arc<RenderImage>>,
    /// От какой обложки картинка: чтобы не пересобирать её на каждое изменение.
    picture_of: Option<Arc<Cover>>,
    pinned: bool,
    /// Обложки плейлистов на полке (по `kind`) и от какой обложки каждая.
    shelf: HashMap<u64, (Arc<Cover>, Arc<RenderImage>)>,
    /// Что не так с сочетанием «показать / скрыть окно»: без него окно не вернуть.
    hotkey_problem: Option<String>,
    _subscriptions: [Subscription; 3],
}

/// Строка под исполнителем: откуда играет, перемешано ли и где трек сейчас.
struct Sub {
    source: Option<String>,
    /// Перемешано: значок вместо слова.
    shuffled: bool,
    time: String,
}

impl Hero {
    pub fn new(
        host: Entity<Host>,
        viz: &Entity<Viz>,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Всё, что здесь показано.
        let mine = Changes::AUTH
            | Changes::LOGIN
            | Changes::PLAYBACK
            | Changes::QUEUE
            | Changes::WAVE
            | Changes::COVER
            | Changes::NOTICE
            | Changes::ACCOUNT
            | Changes::LIKES
            | Changes::SHUFFLE
            | Changes::OWN;
        let changed = cx.subscribe_in(
            &host,
            window,
            move |this, _, event: &Changed, window, cx| {
                if event.0.contains(Changes::COVER) {
                    this.take_cover(window, cx);
                }
                if event.0.contains(Changes::OWN) {
                    this.take_shelf(window, cx);
                }
                if event.0.intersects(mine) {
                    cx.notify();
                }
            },
        );
        // Время трека: своих часов нет, секунды отсчитывает визуализатор на своих
        // кадрах. Пока он не рисует (пауза, тишина), время и не меняется.
        let second = cx.subscribe(viz, |_, _, _: &Second, cx| cx.notify());
        // Акцент обложки красит булавку, сердце и плитки.
        let look = cx.observe_global::<Look>(|_, cx| cx.notify());
        let mut this = Self {
            host,
            picture: None,
            picture_of: None,
            pinned,
            hotkey_problem: None,
            shelf: HashMap::new(),
            _subscriptions: [changed, second, look],
        };
        this.take_cover(window, cx);
        this
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        cx.notify();
    }

    pub fn set_hotkey_problem(&mut self, problem: Option<String>, cx: &mut Context<Self>) {
        if self.hotkey_problem != problem {
            self.hotkey_problem = problem;
            cx.notify();
        }
    }

    /// Обложка, готовая к показу: её же показывает текст песни.
    pub fn picture(&self) -> Option<Arc<RenderImage>> {
        self.picture.clone()
    }

    /// Картинки для новых обложек плейлистов; ушедшие — освободить.
    fn take_shelf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let covers = &self.host.read(cx).ctl().own().covers;
        let gone: Vec<u64> = self
            .shelf
            .iter()
            .filter(|(kind, (cover, _))| !covers.get(kind).is_some_and(|c| Arc::ptr_eq(c, cover)))
            .map(|(kind, _)| *kind)
            .collect();
        let fresh: Vec<_> = covers
            .iter()
            .filter(|(kind, cover)| {
                !self
                    .shelf
                    .get(kind)
                    .is_some_and(|(have, _)| Arc::ptr_eq(have, cover))
            })
            .map(|(kind, cover)| (*kind, cover.clone()))
            .collect();
        for kind in gone {
            if let Some((_, old)) = self.shelf.remove(&kind) {
                cx.drop_image(old, Some(window));
            }
        }
        for (kind, cover) in fresh {
            if let Some(image) = to_image(&cover) {
                self.shelf.insert(kind, (cover, image));
            }
        }
    }

    /// Взять у плеера новую обложку и освободить прежнюю.
    fn take_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cover = self.host.read(cx).ctl().cover().cloned();
        let same = match (&cover, &self.picture_of) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(old) = self.picture.take() {
            // Иначе прежняя обложка так и останется в видеопамяти.
            cx.drop_image(old, Some(window));
        }
        self.picture = cover.as_deref().and_then(to_image);
        self.picture_of = cover;
    }

    /// Полка: «Мне нравится» и первые плейлисты, клик включает.
    fn shelf(&self, c: &Controller, accent: Rgba) -> Div {
        let liked = {
            let host = self.host.clone();
            tile(
                div()
                    .bg(Rgba { a: TINT, ..accent })
                    .child(icons::icon(icons::HEART, SHELF_ICON).text_color(accent)),
                "Мне нравится".into(),
                move |cx| host.update(cx, |host, cx| host.command(Command::PlayLiked, cx)),
            )
        };
        let lists = c
            .own()
            .playlists
            .iter()
            .take(SHELF_TILES - 1)
            .enumerate()
            .map(|(i, p)| {
                let face = match self.shelf.get(&p.kind) {
                    Some((_, picture)) => div().child(
                        img(ImageSource::Render(picture.clone()))
                            .size(px(SHELF_TILE))
                            .rounded(px(CORNER)),
                    ),
                    None => div()
                        .bg(REST)
                        .child(icons::icon(icons::PLAYLIST, SHELF_ICON).text_color(DIM)),
                };
                let host = self.host.clone();
                tile(face, p.title.clone().into(), move |cx| {
                    host.update(cx, |host, cx| host.command(Command::PlayPlaylist(i), cx))
                })
            });
        div()
            .flex()
            .gap(px(SHELF_GAP))
            .px(px(PAD))
            .mt(px(SHELF_TOP))
            .child(liked)
            .children(lists)
    }
}

impl Render for Hero {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.host.read(cx).ctl();
        let (_, artist) = headline(c);
        // Одно сообщение: ошибка плеера, иначе беда с сочетанием, иначе «без Плюса».
        let note = notices::pick(
            c.notice(),
            self.hotkey_problem.as_deref(),
            c.account().map(|a| a.has_plus),
        );
        let accent = cx.global::<Look>().accent();
        // Ничего не играет: волна наготове — вместо обложки её значок, под названием
        // клавиша, которая её включит.
        let idle = c.current().is_none() && !c.wave_starting();

        let art = if idle {
            wave_tile(accent)
        } else {
            cover(self.picture.clone(), COVER, CORNER)
        };
        let meta = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(2.))
            // Место под название: его рисует отдельная часть карточки (`Title`),
            // потому что длинное название движется, а шапку ради этого каждый кадр
            // пересобирать незачем.
            .pt(px(if idle { IDLE_TITLE_DROP } else { 0.0 }))
            .child(div().h(px(TITLE_HEIGHT)))
            .child(if idle {
                play_hint()
            } else {
                div()
                    .text_size(px(13.))
                    .text_color(DIM)
                    .truncate()
                    .child(artist)
            })
            .children(sub_line(c).map(sub_row))
            .children(note.map(|note| {
                div()
                    .text_size(px(12.))
                    .text_color(match note.tone {
                        Tone::Error => ERROR,
                        Tone::Hint => DIM,
                    })
                    .truncate()
                    .child(note.text)
            }));

        let row = div()
            .relative()
            .w_full()
            .px(px(PAD))
            .pt(px(if idle { IDLE_TOP } else { PAD }))
            .flex()
            .items_start()
            .gap(px(GAP))
            .child(art)
            .child(meta)
            // Сердце справа, по центру обложки.
            .children(c.current().map(|t| {
                heart(&self.host, c.is_liked(t), HEART, accent).mt(px((COVER - HEART) / 2.0))
            }));
        // Ничего не играет: под волной — полка своего: «Мне нравится» и плейлисты.
        let shelf = idle.then(|| self.shelf(c, accent));
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(row)
            .children(shelf)
            .children(self.pinned.then(|| pin(accent)))
    }
}

/// Название и подпись: трек, вход или приглашение начать.
pub fn headline(c: &Controller) -> (SharedString, SharedString) {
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
        // Ничего не играет: волна наготове, подпись — клавиша Space (её рисует шапка).
        None => ("Моя волна".into(), "".into()),
    }
}

/// Где трек сейчас: «0:42 / 3:29», пока грузится — «Загрузка…». None — трека нет.
pub fn time_line(c: &Controller) -> Option<String> {
    let track = c.current()?;
    Some(match c.playback() {
        Playback::Loading => "Загрузка…".into(),
        _ => format!(
            "{} / {}",
            clock(c.position().as_millis() as u64),
            clock(track.duration_ms)
        ),
    })
}

/// Обложка со стороной `side`; пока её нет — серый квадрат.
pub(super) fn cover(picture: Option<Arc<RenderImage>>, side: f32, corner: f32) -> AnyElement {
    match picture {
        Some(picture) => img(ImageSource::Render(picture))
            .size(px(side))
            .flex_none()
            .rounded(px(corner))
            .into_any_element(),
        None => div()
            .size(px(side))
            .flex_none()
            .rounded(px(corner))
            .bg(REST)
            .into_any_element(),
    }
}

/// Сердце: закрашенное — трек в «Мне нравится». Клик ставит или снимает лайк.
pub(super) fn heart(host: &Entity<Host>, liked: bool, size: f32, accent: Rgba) -> Div {
    let (data, color) = if liked {
        (icons::HEART, accent)
    } else {
        (icons::HEART_OUTLINE, DIM)
    };
    let host = host.clone();
    div()
        .flex_none()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            host.update(cx, |host, cx| host.command(Command::ToggleLike, cx));
        })
        .child(icons::icon(data, size).text_color(color))
}

/// Булавка в правом верхнем углу: окно закреплено.
pub(super) fn pin(accent: Rgba) -> Svg {
    icons::icon(icons::PIN, PIN_SIZE)
        .absolute()
        .top(px(12.))
        .right(px(14.))
        .text_color(accent)
}

/// Плитка «Моей волны» на месте обложки, пока ничего не играет.
fn wave_tile(accent: Rgba) -> AnyElement {
    div()
        .size(px(IDLE_TILE))
        .flex_none()
        .rounded(px(CORNER))
        .bg(Rgba { a: TINT, ..accent })
        .flex()
        .items_center()
        .justify_center()
        .child(icons::icon(icons::WAVE, IDLE_TILE / 2.0).text_color(accent))
        .into_any_element()
}

/// Под названием на старте: какой клавишей включить волну.
fn play_hint() -> Div {
    div()
        .mt(px(6.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(DIM)
        .child(chip::key("Space"))
        .child("играть")
}

/// «Моя волна · 0:42 / 3:29». Длинное название источника сокращается, время — никогда.
fn sub_row(sub: Sub) -> Div {
    let dot = if sub.source.is_some() || sub.shuffled {
        "· "
    } else {
        ""
    };
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .min_w(px(0.))
        .text_size(px(12.))
        .text_color(DIM)
        .children(sub.source.map(|s| div().min_w(px(0.)).truncate().child(s)))
        .children(
            sub.shuffled
                .then(|| icons::icon(icons::SHUFFLE, 12.).text_color(DIM)),
        )
        .child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .child(format!("{dot}{}", sub.time)),
        )
}

/// Плитка полки: квадрат (обложка или значок) и подпись под ним.
fn tile(face: Div, title: SharedString, play: impl Fn(&mut App) + 'static) -> Div {
    div()
        .w(px(SHELF_TILE))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(5.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| play(cx))
        .child(
            face.size(px(SHELF_TILE))
                .rounded(px(CORNER))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center(),
        )
        // Подпись может зайти в зазор до соседней плитки: так «Мне нравится» влезает.
        .child(
            div()
                .w(px(SHELF_TILE + SHELF_GAP - 4.0))
                .text_size(px(11.))
                .text_color(DIM)
                .truncate()
                .child(title),
        )
}

/// Картинка для gpui: ему нужны пиксели BGRA.
fn to_image(cover: &Cover) -> Option<Arc<RenderImage>> {
    let mut bgra = cover.rgba.clone();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let pixels = image::RgbaImage::from_raw(cover.width, cover.height, bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

/// Строка под исполнителем; трека нет — None. Паузы в ней нет: визуализатор и так
/// застывает и тускнеет.
fn sub_line(c: &Controller) -> Option<Sub> {
    let time = time_line(c)?;
    let source = c.queue().source().map(|s| match s {
        Source::Wave => "Моя волна".to_string(),
        Source::Search { query } => format!("Поиск «{query}»"),
        Source::Liked => "Мне нравится".to_string(),
        Source::Playlist { title, .. } => title.clone(),
    });
    Some(Sub {
        source,
        shuffled: c.shuffle() && c.can_shuffle(),
        time,
    })
}

/// Минуты и секунды: «3:29».
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}
