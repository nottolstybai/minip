//! Текст песни на месте шапки (Ctrl+T). Сверху компактная шапка с треком, ниже —
//! строки. У текста с отметками времени звучащая строка крупно посередине, соседние
//! приглушены, и текст прокручивается в такт. Текст без отметок едет сам по ходу
//! трека, без подсветки. Колесо мыши сдвигает текст.
//!
//! Кадров своих нет: прокрутку двигают кадры визуализатора, а пока трек стоит,
//! двигать нечего.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use minip_core::controller::{Changes, Command, LyricsState};
use minip_core::lyrics::Lyrics as Text;

use crate::host::{Changed, Host};
use crate::icons;
use crate::look::{DIM, FONT, HEIGHT, LINE, Look, REST, TEXT, VIZ_GAP, WIDTH};
use crate::views::hero::{self, Hero};
use crate::views::viz::{self, Frame, Second, Viz};

/// Шапка: отступы, обложка, зазор до текста.
const PAD_X: f32 = 18.0;
const PAD_TOP: f32 = 14.0;
const COVER: f32 = 34.0;
const GAP: f32 = 10.0;
const HEART: f32 = 15.0;
const PIN: f32 = 14.0;
/// Область строк: от шапки до полосы визуализатора, с зазором над ней.
const TOP: f32 = 60.0;
const BOTTOM_GAP: f32 = 6.0;
/// Высота области строк.
const AREA: f32 = HEIGHT - LINE - VIZ_GAP - viz::BARE - BOTTOM_GAP - TOP;
/// Строки: отступ от краёв, размер шрифта, межстрочный и зазор между строками.
const SIDE: f32 = 22.0;
const SIZE: f32 = 15.0;
const SIZE_NOW: f32 = 18.0;
const LEADING: f32 = 1.3;
const SPACE: f32 = 3.0;
/// Пауза между куплетами в тексте без отметок времени.
const VERSE_GAP: f32 = 10.0;
/// Сверху и снизу строки растворяются: на такой доле области.
const FADE: f32 = 0.24;
/// Переход к новой строке.
const GLIDE: Duration = Duration::from_millis(350);
/// Прозрачность строк: соседних со звучащей и остальных.
const NEAR: f32 = 0.85;
const FAR: f32 = 0.5;

pub struct Lyrics {
    host: Entity<Host>,
    hero: Entity<Hero>,
    pinned: bool,
    /// Разметка показанного текста: считается при отрисовке, ей нужен шрифт.
    layout: Option<Layout>,
    /// Звучащая строка.
    current: Option<usize>,
    scroll: Scroll,
    /// Сдвиг колесом мыши поверх своей прокрутки.
    nudge: f32,
    /// Перейти к нужному месту сразу, без прокрутки: новый текст, перемотка.
    jump: bool,
    _subscriptions: [Subscription; 4],
}

/// Высоты строк одного текста.
struct Layout {
    text: Arc<Text>,
    /// Обычной строки и звучащей (она крупнее и может занять больше рядов).
    heights: Vec<(f32, f32)>,
}

impl Layout {
    /// Верх строки `i`, если звучит строка `now`.
    fn top(&self, i: usize, now: Option<usize>) -> f32 {
        self.heights[..i]
            .iter()
            .enumerate()
            .map(|(j, &(h, h_now))| if Some(j) == now { h_now } else { h })
            .sum()
    }

    fn height(&self, i: usize, now: Option<usize>) -> f32 {
        let (h, h_now) = self.heights[i];
        if Some(i) == now { h_now } else { h }
    }

    fn total(&self, now: Option<usize>) -> f32 {
        self.top(self.heights.len(), now)
    }
}

/// Прокрутка: верх области строк стоит на этой высоте текста. Переход к новой
/// строке плавный, как `ease-out`.
#[derive(Default)]
struct Scroll {
    from: f32,
    to: f32,
    since: Option<Instant>,
}

impl Scroll {
    fn at(&self, now: Instant) -> f32 {
        let Some(since) = self.since else {
            return self.to;
        };
        let t = (now.saturating_duration_since(since).as_secs_f32() / GLIDE.as_secs_f32()).min(1.0);
        let k = 1.0 - (1.0 - t).powi(3);
        self.from + (self.to - self.from) * k
    }

    fn moving(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|s| now.saturating_duration_since(s) < GLIDE)
    }

    fn go(&mut self, to: f32, glide: bool, now: Instant) {
        if glide {
            self.from = self.at(now);
            self.since = Some(now);
        } else {
            self.since = None;
        }
        self.to = to;
    }
}

impl Lyrics {
    pub fn new(
        host: Entity<Host>,
        hero: Entity<Hero>,
        viz: &Entity<Viz>,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mine = Changes::AUTH
            | Changes::PLAYBACK
            | Changes::QUEUE
            | Changes::COVER
            | Changes::LIKES
            | Changes::LYRICS;
        let changed = cx.subscribe_in(&host, window, move |this, _, event: &Changed, _, cx| {
            if event
                .0
                .intersects(Changes::LYRICS | Changes::QUEUE | Changes::PLAYBACK)
            {
                // Новый текст или перемотка: сразу на место, без прокрутки.
                this.jump = true;
            }
            if event.0.intersects(mine) {
                cx.notify();
            }
        });
        // Прокрутку двигают кадры визуализатора; время в шапке — его секунды.
        let frame = cx.subscribe(viz, |this, _, _: &Frame, cx| this.frame(cx));
        let second = cx.subscribe(viz, |_, _, _: &Second, cx| cx.notify());
        let look = cx.observe_global::<Look>(|_, cx| cx.notify());
        Self {
            host,
            hero,
            pinned,
            layout: None,
            current: None,
            scroll: Scroll::default(),
            nudge: 0.0,
            jump: true,
            _subscriptions: [changed, frame, second, look],
        }
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        cx.notify();
    }

    /// Кадр визуализатора: не пора ли к следующей строке и не едет ли текст.
    fn frame(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.layout.as_ref().map(|l| l.text.clone()) else {
            return;
        };
        let now = Instant::now();
        let before = self.scroll.at(now);
        let current = self.aim(text, now, cx);
        if current != self.current
            || self.scroll.moving(now)
            || (self.scroll.at(now) - before).abs() >= 0.5
        {
            cx.notify();
        }
    }

    /// Куда прокрутить: к звучащей строке или по ходу трека. Возвращает звучащую.
    fn aim(&mut self, text: Arc<Text>, now: Instant, cx: &App) -> Option<usize> {
        let layout = self
            .layout
            .as_ref()
            .filter(|l| Arc::ptr_eq(&l.text, &text))?;
        let ctl = self.host.read(cx).ctl();
        let position = ctl.position();
        let current = text.current(position);
        let to = if text.synced() {
            let i = current.unwrap_or(0);
            layout.top(i, current) + layout.height(i, current) / 2.0 - AREA / 2.0
        } else {
            let total = layout.total(None);
            let duration = ctl.current().map_or(0, |t| t.duration_ms) as f32 / 1000.0;
            let progress = if duration > 0.0 {
                (position.as_secs_f32() / duration).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if total > AREA {
                progress * (total - AREA)
            } else {
                (total - AREA) / 2.0
            }
        };
        let new_line = current != self.current;
        if new_line && text.synced() {
            // Колесом сдвинули, а строка сменилась — назад к звучащей.
            self.nudge = 0.0;
        }
        let glide = new_line && text.synced() && !self.jump;
        if (to - self.scroll.to).abs() > 0.01 || self.jump {
            self.scroll.go(to, glide, now);
        }
        self.jump = false;
        self.current = current;
        current
    }

    /// Высоты строк текста: сколько рядов займёт каждая при ширине области.
    fn measure(text: Arc<Text>, window: &Window) -> Layout {
        let width = px(WIDTH - 2.0 * SIDE);
        let rows = |line: &str, size: f32, weight: FontWeight| -> usize {
            let run = TextRun {
                len: line.len(),
                font: Font {
                    weight,
                    ..font(FONT)
                },
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_text(line.to_string().into(), px(size), &[run], Some(width), None)
                .ok()
                .and_then(|lines| lines.first().map(|l| l.wrap_boundaries().len() + 1))
                .unwrap_or(1)
        };
        let synced = text.synced();
        let heights = text
            .lines
            .iter()
            .map(|l| {
                if l.text.is_empty() && !synced {
                    return (VERSE_GAP, VERSE_GAP);
                }
                let shown = shown(&l.text);
                let h = rows(shown, SIZE, FontWeight::NORMAL) as f32 * SIZE * LEADING;
                let h_now = rows(shown, SIZE_NOW, FontWeight::SEMIBOLD) as f32 * SIZE_NOW * LEADING;
                (h + 2.0 * SPACE, h_now + 2.0 * SPACE)
            })
            .collect();
        Layout { text, heights }
    }

    fn head(&self, cx: &App) -> Div {
        let c = self.host.read(cx).ctl();
        let accent = cx.global::<Look>().accent();
        let (title, artist) = hero::headline(c);
        let time = hero::time_line(c);
        let cover = match self.hero.read(cx).picture() {
            Some(picture) => img(ImageSource::Render(picture))
                .size(px(COVER))
                .flex_none()
                .rounded(px(4.))
                .into_any_element(),
            None => div()
                .size(px(COVER))
                .flex_none()
                .rounded(px(4.))
                .bg(REST)
                .into_any_element(),
        };
        let heart = c.current().map(|t| {
            let (data, color) = if c.is_liked(t) {
                (icons::HEART, accent)
            } else {
                (icons::HEART_OUTLINE, DIM)
            };
            let host = self.host.clone();
            div()
                .flex_none()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    host.update(cx, |host, cx| host.command(Command::ToggleLike, cx));
                })
                .child(icons::icon(data, HEART).text_color(color))
        });
        let sub = match time {
            Some(time) => format!("{artist} · {time}"),
            None => artist.to_string(),
        };
        div()
            .flex()
            .items_center()
            .gap(px(GAP))
            .px(px(PAD_X))
            .pt(px(PAD_TOP))
            // Булавке справа нужно место.
            .pr(px(PAD_X + if self.pinned { PIN + 6.0 } else { 0.0 }))
            .child(cover)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(title),
                            )
                            .children(heart),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(DIM)
                            .truncate()
                            .child(sub),
                    ),
            )
    }

    /// Вместо строк — одна подпись посередине области.
    fn note(text: &'static str) -> AnyElement {
        div()
            .absolute()
            .top(px(TOP))
            .left(px(PAD_X))
            .right(px(PAD_X))
            .h(px(AREA))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.))
            .text_color(DIM)
            .child(text)
            .into_any_element()
    }

    fn lines(
        &mut self,
        text: Arc<Text>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self
            .layout
            .as_ref()
            .is_none_or(|l| !Arc::ptr_eq(&l.text, &text))
        {
            self.layout = Some(Self::measure(text.clone(), window));
            self.current = None;
            self.nudge = 0.0;
            self.jump = true;
        }
        let now = Instant::now();
        let current = self.aim(text.clone(), now, cx);
        let layout = self.layout.as_ref().expect("разметка только что посчитана");
        let total = layout.total(current);
        // Колесом не дальше, чем пока на экране остаётся хоть немного текста.
        let offset =
            (self.scroll.at(now) + self.nudge).clamp(-AREA / 2.0, (total - AREA / 2.0).max(0.0));
        let synced = text.synced();

        let mut rows = Vec::new();
        let mut y = 0.0;
        for (i, line) in text.lines.iter().enumerate() {
            let h = layout.height(i, current);
            let top = y - offset;
            y += h;
            if top + h < 0.0 || top > AREA || (line.text.is_empty() && !synced) {
                continue;
            }
            let is_now = synced && current == Some(i);
            let near = synced && current.is_some_and(|c| c.abs_diff(i) == 1);
            let (color, opacity) = if is_now {
                (TEXT, 1.0)
            } else if near || !synced {
                (DIM, NEAR)
            } else {
                (DIM, FAR)
            };
            // Сверху и снизу области строки растворяются в фоне.
            let middle = top + h / 2.0;
            let fade = (middle.min(AREA - middle) / (FADE * AREA)).clamp(0.0, 1.0);
            let alpha = color.a * opacity * fade;
            if alpha < 0.02 {
                continue;
            }
            let size = if is_now { SIZE_NOW } else { SIZE };
            rows.push(
                div()
                    .absolute()
                    .top(px(top))
                    .left(px(SIDE))
                    .right(px(SIDE))
                    .py(px(SPACE))
                    .text_size(px(size))
                    .line_height(px(size * LEADING))
                    .font_weight(if is_now {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(Rgba { a: alpha, ..color })
                    .child(shown(&line.text).to_string()),
            );
        }
        let this = cx.entity();
        div()
            .id("lyrics")
            .absolute()
            .top(px(TOP))
            .left_0()
            .right_0()
            .h(px(AREA))
            .overflow_hidden()
            .on_scroll(move |event, _, cx| {
                let dy = f32::from(event.delta.pixel_delta(px(SIZE * LEADING)).y);
                this.update(cx, |this, cx| {
                    this.nudge -= dy;
                    cx.notify();
                });
            })
            .children(rows)
            .into_any_element()
    }
}

/// Как показать строку: у текста с отметками пустая — проигрыш.
fn shown(text: &str) -> &str {
    if text.is_empty() { "♪" } else { text }
}

impl Render for Lyrics {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let head = self.head(cx);
        let c = self.host.read(cx).ctl();
        let body = if c.current().is_none() {
            Self::note("Ничего не играет · Пробел — «Моя волна»")
        } else {
            match c.lyrics() {
                Some(LyricsState::Ready(text)) => {
                    let text = text.clone();
                    self.lines(text, window, cx)
                }
                Some(LyricsState::Missing) => Self::note("У этого трека нет текста"),
                Some(LyricsState::Failed) => Self::note("Текст не загрузился"),
                Some(LyricsState::Loading) | None => Self::note("Загружаю текст…"),
            }
        };
        let accent = cx.global::<Look>().accent();
        div()
            .relative()
            .size_full()
            .child(head)
            .child(body)
            .children(self.pinned.then(|| {
                icons::icon(icons::PIN, PIN)
                    .absolute()
                    .top(px(12.))
                    .right(px(14.))
                    .text_color(accent)
            }))
    }
}
