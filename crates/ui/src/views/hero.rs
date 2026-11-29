//! Шапка карточки: обложка, название, исполнители, источник и время, значок
//! «Закреплено».

use std::fmt::Write as _;
use std::sync::Arc;

use gpui_kit::*;
use minip_core::ErrorKind;
use minip_core::controller::{Changes, Controller, Notice, Playback, Source};
use minip_core::cover::Cover;

use crate::host::{Changed, Host};
use crate::look::{DIM, ERROR, Look, REST};
use crate::views::viz::{Second, Viz};

/// Отступ шапки от краёв карточки.
pub const PAD: f32 = 18.0;
/// Сторона обложки и зазор между ней и текстом.
pub const COVER: f32 = 76.0;
pub const GAP: f32 = 14.0;
/// Высота строки названия.
pub const TITLE_HEIGHT: f32 = 24.0;
/// Булавка «окно закреплено» и место, которое она занимает в строке названия.
const PIN_SIZE: f32 = 14.0;
pub const PIN_ROOM: f32 = PIN_SIZE + 10.0;
/// Булавка из прототипа.
const PIN_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9 3h6l-1 6 3 3v2H7v-2l3-3z" fill="currentColor"/><path d="M12 14v7" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"#;

pub struct Hero {
    host: Entity<Host>,
    /// Обложка, готовая к показу. Картинка лежит в видеопамяти, пока её не освободят.
    picture: Option<Arc<RenderImage>>,
    /// От какой обложки картинка: чтобы не пересобирать её на каждое изменение.
    picture_of: Option<Arc<Cover>>,
    pinned: bool,
    _subscriptions: [Subscription; 3],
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
            | Changes::SEARCH
            | Changes::COVER
            | Changes::NOTICE
            | Changes::SHUFFLE;
        let changed = cx.subscribe_in(
            &host,
            window,
            move |this, _, event: &Changed, window, cx| {
                if event.0.contains(Changes::COVER) {
                    this.take_cover(window, cx);
                }
                if event.0.intersects(mine) {
                    cx.notify();
                }
            },
        );
        // Время трека: своих часов нет, секунды отсчитывает визуализатор на своих
        // кадрах. Пока он не рисует (пауза, тишина), время и не меняется.
        let second = cx.subscribe(viz, |_, _, _: &Second, cx| cx.notify());
        // Значок «Закреплено» красится акцентом обложки.
        let look = cx.observe_global::<Look>(|_, cx| cx.notify());
        let mut this = Self {
            host,
            picture: None,
            picture_of: None,
            pinned,
            _subscriptions: [changed, second, look],
        };
        this.take_cover(window, cx);
        this
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        cx.notify();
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
        self.picture = cover.as_deref().and_then(picture);
        self.picture_of = cover;
    }
}

/// Картинка для gpui: ему нужны пиксели BGRA.
fn picture(cover: &Cover) -> Option<Arc<RenderImage>> {
    let mut bgra = cover.rgba.clone();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let pixels = image::RgbaImage::from_raw(cover.width, cover.height, bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

impl Render for Hero {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.host.read(cx).ctl();
        let (_, artist) = headline(c);
        let sub = sub_line(c);
        let note = notice(c)
            .map(|n| (SharedString::from(n), ERROR))
            .or_else(|| search_line(c).map(|s| (s.into(), DIM)));
        let accent = cx.global::<Look>().accent();

        let cover = match &self.picture {
            Some(picture) => img(ImageSource::Render(picture.clone()))
                .size(px(COVER))
                .flex_none()
                .rounded(px(6.))
                .into_any_element(),
            None => div()
                .size(px(COVER))
                .flex_none()
                .rounded(px(6.))
                .bg(REST)
                .into_any_element(),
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
            .child(div().h(px(TITLE_HEIGHT)))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(DIM)
                    .truncate()
                    .child(artist),
            )
            .children(sub.map(|sub| {
                div()
                    .text_size(px(12.))
                    .text_color(DIM)
                    .truncate()
                    .child(sub)
            }))
            .children(note.map(|(text, color)| {
                div()
                    .text_size(px(12.))
                    .text_color(color)
                    .truncate()
                    .child(text)
            }));

        div()
            // Пустое место карточки — за него её можно перетащить.
            .window_control_area(WindowControlArea::Drag)
            .relative()
            .size_full()
            .px(px(PAD))
            .pt(px(PAD))
            .flex()
            .items_start()
            .gap(px(GAP))
            .child(cover)
            .child(meta)
            // Окно закреплено: булавка в конце строки названия.
            .children(self.pinned.then(|| {
                svg()
                    .data(PIN_ICON)
                    .absolute()
                    .top(px(PAD + (TITLE_HEIGHT - PIN_SIZE) / 2.0))
                    .right(px(PAD))
                    .size(px(PIN_SIZE))
                    .text_color(accent)
            }))
    }
}

fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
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
        None => ("Тишина".into(), "Пробел — «Моя волна»".into()),
    }
}

/// Откуда играет и где трек сейчас: «Моя волна · 0:42 / 3:29 · пауза».
fn sub_line(c: &Controller) -> Option<SharedString> {
    let track = c.current()?;
    let mut s = String::new();
    match c.queue().source() {
        Some(Source::Wave) => s.push_str("Моя волна · "),
        Some(Source::Search { query }) => {
            let _ = write!(s, "Поиск «{query}» · ");
        }
        None => {}
    }
    if c.shuffle() && c.can_shuffle() {
        s.push_str("вперемешку · ");
    }
    match c.playback() {
        Playback::Loading => s.push_str("Загрузка…"),
        state => {
            let _ = write!(
                s,
                "{} / {}",
                clock(c.position().as_millis() as u64),
                clock(track.duration_ms)
            );
            s.push_str(match state {
                Playback::Paused => " · пауза",
                Playback::Idle => " · конец очереди",
                _ => "",
            });
        }
    }
    Some(s.into())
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
