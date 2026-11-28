//! Пробное окно-карточка на gpui-kit.
//!
//! Проверяет то, что нужно новому интерфейсу на Windows, прежде чем писать его всерьёз:
//! - окно 440×300 без рамки, поверх всех окон и без кнопки в панели задач;
//! - показ и скрытие по Win+Y и из трея (оба — из ядра), прятание при потере фокуса,
//!   закрепление;
//! - поле ввода gpui-kit с фокусом сразу после показа;
//! - сочетания из брифа, в том числе в русской раскладке и поверх привязок поля ввода;
//! - сколько стоит эквалайзер на 60 кадрах: память и процессор.
//!
//! Ключи запуска: `--still` — без анимации, `--hidden` — сразу спрятать окно,
//! `--pinned` — сразу закрепить (для замеров: окно не спрячется, когда уйдёшь в другое),
//! `--full-fps` — 60 кадров и в неактивном окне (gpui по умолчанию даёт ему около 30).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod win;

use std::borrow::Cow;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use minip_core::hotkey::{self, Action as HotkeyAction, Hotkeys};
use minip_core::tray::{Tray, TrayAction};

const WIDTH: f32 = 440.0;
const HEIGHT: f32 = 300.0;
/// Кадры эквалайзера: не частота монитора, а 60 в секунду, как у нынешнего плеера.
const FRAME: Duration = Duration::from_micros(16_667);
/// Когда анимировать нечего, цикл кадров просыпается редко.
const IDLE: Duration = Duration::from_millis(250);
/// Клик по иконке трея сначала забирает фокус у окна (оно прячется), потом приходит
/// сам клик: его нельзя считать «показать».
const BLUR_CLICK: Duration = Duration::from_millis(400);
const BARS: usize = 52;
const COLS: usize = 26;
const ACCENT_A: Rgba = Rgba { r: 0.949, g: 0.757, b: 0.306, a: 1.0 };
const ACCENT_B: Rgba = Rgba { r: 0.941, g: 0.541, b: 0.294, a: 1.0 };
const DIM: Rgba = Rgba { r: 0.933, g: 0.929, b: 0.918, a: 0.6 };

actions!(
    card,
    [
        OpenPalette,
        OpenSettings,
        LikeTrack,
        DislikeTrack,
        TogglePin,
        ToggleShuffle,
        ToggleLyrics,
        Back,
        NextEffect,
        VolumeUp,
        VolumeDown,
        SeekForward,
        SeekBack,
        NextTrack,
        PrevTrack,
        SelectNext,
        SelectPrev,
    ]
);

/// Раскладка из брифа.
fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-k", OpenPalette, Some("Card")),
        KeyBinding::new("ctrl-,", OpenSettings, Some("Card")),
        KeyBinding::new("ctrl-l", LikeTrack, Some("Card")),
        KeyBinding::new("ctrl-d", DislikeTrack, Some("Card")),
        KeyBinding::new("ctrl-p", TogglePin, Some("Card")),
        KeyBinding::new("ctrl-s", ToggleShuffle, Some("Card")),
        KeyBinding::new("ctrl-t", ToggleLyrics, Some("Card")),
        KeyBinding::new("alt-right", NextTrack, Some("Card")),
        KeyBinding::new("alt-left", PrevTrack, Some("Card")),
        KeyBinding::new("alt-up", VolumeUp, Some("Card")),
        KeyBinding::new("alt-down", VolumeDown, Some("Card")),
        // Эти клавиши поле ввода берёт себе (выделение, курсор, отступ, Esc). Привязка
        // на глубине поля, добавленная позже его собственных, перекрывает их.
        KeyBinding::new("alt-shift-right", SeekForward, Some("Card > Input")),
        KeyBinding::new("alt-shift-left", SeekBack, Some("Card > Input")),
        KeyBinding::new("up", SelectPrev, Some("Card > Input")),
        KeyBinding::new("down", SelectNext, Some("Card > Input")),
        KeyBinding::new("tab", NextEffect, Some("Card > Input")),
        KeyBinding::new("escape", Back, Some("Card > Input")),
    ]);
}

/// События не из окна: глобальное сочетание и трей. Приходят из цикла сообщений
/// системы, в окно попадают через канал.
enum Outside {
    Hotkey(HotkeyAction),
    Tray(TrayAction),
}

struct Card {
    focus: FocusHandle,
    input: Entity<InputState>,
    visible: bool,
    pinned: bool,
    animate: bool,
    blur_hidden_at: Option<Instant>,
    /// Последнее сработавшее сочетание — чтобы видеть, дошло ли оно.
    last: SharedString,
    status: SharedString,
    spectrum: Spectrum,
    frames: u32,
    fps: u32,
    fps_at: Instant,
    _hotkeys: Option<Hotkeys>,
    _tray: Option<Tray>,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

impl Card {
    fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        win::style(window);
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Поиск · Ctrl+K — команды"));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.note("Enter — играть выбранное", cx);
                }
            }),
            // Как Spotlight: ушёл в другое окно — карточка прячется, если не закреплена.
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.visible && !this.pinned {
                    this.blur_hidden_at = Some(Instant::now());
                    this.hide(window, cx);
                }
            }),
        ];

        let (tx, mut rx) = mpsc::unbounded();
        let mut problems = Vec::new();
        let hotkeys = Hotkeys::new().and_then(|mut h| {
            h.set(HotkeyAction::ToggleWindow, Some(hotkey::DEFAULT))?;
            Ok(h)
        });
        let hotkeys = match hotkeys {
            Ok(h) => {
                let tx = tx.clone();
                h.on_press(move |a| {
                    let _ = tx.unbounded_send(Outside::Hotkey(a));
                });
                Some(h)
            }
            Err(e) => {
                problems.push(format!("Win+Y: {e}"));
                None
            }
        };
        let tray = match Tray::new() {
            Ok(t) => {
                let tx = tx.clone();
                t.on_action(move |a| {
                    let _ = tx.unbounded_send(Outside::Tray(a));
                });
                Some(t)
            }
            Err(e) => {
                problems.push(format!("трей: {e}"));
                None
            }
        };
        let outside = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = rx.next().await {
                let handled = this.update_in(cx, |this, window, cx| this.outside(event, window, cx));
                if handled.is_err() {
                    break;
                }
            }
        });
        // Кадры эквалайзера. Перерисовывается вся карточка: так в gpui устроено всё,
        // это и меряем.
        let frames = cx.spawn(async move |this, cx| {
            loop {
                let Ok(delay) = this.update(cx, |this, _| {
                    if this.animating() { FRAME } else { IDLE }
                }) else {
                    break;
                };
                cx.background_executor().timer(delay).await;
                let stepped = this.update(cx, |this, cx| {
                    if this.animating() {
                        this.spectrum.step();
                        cx.notify();
                    }
                });
                if stepped.is_err() {
                    break;
                }
            }
        });

        let status = if problems.is_empty() {
            "Win+Y и трей на месте".into()
        } else {
            problems.join(" · ").into()
        };
        let mut this = Self {
            focus: cx.focus_handle(),
            input,
            visible: true,
            pinned: start.pinned,
            animate: start.animate,
            blur_hidden_at: None,
            last: "Нажми сочетание из брифа".into(),
            status,
            spectrum: Spectrum::new(),
            frames: 0,
            fps: 0,
            fps_at: Instant::now(),
            _hotkeys: hotkeys,
            _tray: tray,
            _subscriptions: subscriptions,
            _tasks: vec![outside, frames],
        };
        if start.hidden {
            this.hide(window, cx);
        } else {
            this.focus_input(window, cx);
        }
        this
    }

    fn animating(&self) -> bool {
        self.animate && self.visible
    }

    fn note(&mut self, what: &str, cx: &mut Context<Self>) {
        self.last = what.to_string().into();
        cx.notify();
    }

    fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = false;
        win::hide(window);
        cx.notify();
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = true;
        win::show(window);
        window.activate_window();
        self.focus_input(window, cx);
        cx.notify();
    }

    fn outside(&mut self, event: Outside, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            // Закреплённое окно не в фокусе: Win+Y возвращает ему фокус, а не прячет.
            Outside::Hotkey(HotkeyAction::ToggleWindow)
                if self.visible && !window.is_window_active() =>
            {
                self.show(window, cx)
            }
            Outside::Hotkey(HotkeyAction::ToggleWindow) if self.visible => self.hide(window, cx),
            Outside::Hotkey(HotkeyAction::ToggleWindow) => self.show(window, cx),
            Outside::Hotkey(_) => {}
            Outside::Tray(TrayAction::Toggle)
                if !self.visible
                    && self
                        .blur_hidden_at
                        .is_some_and(|t| t.elapsed() < BLUR_CLICK) => {}
            Outside::Tray(TrayAction::Toggle) if self.visible => self.hide(window, cx),
            Outside::Tray(TrayAction::Toggle | TrayAction::Show | TrayAction::Settings) => {
                self.show(window, cx)
            }
            Outside::Tray(TrayAction::Quit) => cx.quit(),
        }
    }

    /// Esc: сначала очистить строку, потом спрятать окно.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).value().is_empty() {
            self.hide(window, cx);
        } else {
            self.input.update(cx, |input, cx| input.clean(window, cx));
            self.note("Esc — строка очищена", cx);
        }
    }

    fn count_frame(&mut self) {
        self.frames += 1;
        let elapsed = self.fps_at.elapsed();
        if elapsed >= Duration::from_secs(1) {
            self.fps = (self.frames as f32 / elapsed.as_secs_f32()).round() as u32;
            self.frames = 0;
            self.fps_at = Instant::now();
        }
    }
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.count_frame();
        let bars = self.spectrum.bars;
        let peaks = self.spectrum.peaks;
        let progress = (self.spectrum.t / 214.0).fract();
        let pin = if self.pinned { "закреплено" } else { "не закреплено" };
        let info = format!("{} · {} кадров/с · {pin}", self.status, self.fps);

        let header = div()
            .flex()
            .gap(px(14.))
            .items_center()
            .px(px(18.))
            .pt(px(18.))
            .child(
                div()
                    .size(px(64.))
                    .flex_none()
                    .rounded(px(6.))
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(ACCENT_A, 0.),
                        linear_color_stop(rgb(0x5a2b1e), 1.),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Пробная карточка"),
                    )
                    .child(div().text_size(px(13.)).child(self.last.clone()))
                    .child(div().text_size(px(12.)).text_color(DIM).child(info)),
            );
        let equalizer = div().flex_1().mx(px(16.)).mt(px(10.)).child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| paint_equalizer(bounds, &bars, &peaks, window),
            )
            .size_full(),
        );
        let timeline = div()
            .mx(px(16.))
            .mt(px(6.))
            .h(px(3.))
            .rounded(px(1.5))
            .bg(rgba(0xffffff1f))
            .child(
                div()
                    .h_full()
                    .w(relative(progress))
                    .rounded(px(1.5))
                    .bg(ACCENT_A),
            );
        let line = div()
            .h(px(48.))
            .px(px(8.))
            .flex()
            .items_center()
            .child(Input::new(&self.input).appearance(false));

        div()
            .key_context("Card")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenPalette, _, cx| this.note("Ctrl+K — палитра", cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.note("Ctrl+, — сочетания в палитре", cx)
            }))
            .on_action(cx.listener(|this, _: &LikeTrack, _, cx| this.note("Ctrl+L — лайк", cx)))
            .on_action(cx.listener(|this, _: &DislikeTrack, _, cx| this.note("Ctrl+D — дизлайк", cx)))
            .on_action(cx.listener(|this, _: &ToggleShuffle, _, cx| {
                this.note("Ctrl+S — перемешать", cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleLyrics, _, cx| {
                this.note("Ctrl+T — текст песни", cx)
            }))
            .on_action(cx.listener(|this, _: &TogglePin, _, cx| {
                this.pinned = !this.pinned;
                this.note("Ctrl+P — закрепление", cx);
            }))
            .on_action(cx.listener(|this, _: &NextTrack, _, cx| this.note("Alt+→ — следующий трек", cx)))
            .on_action(cx.listener(|this, _: &PrevTrack, _, cx| this.note("Alt+← — предыдущий трек", cx)))
            .on_action(cx.listener(|this, _: &VolumeUp, _, cx| this.note("Alt+↑ — громче", cx)))
            .on_action(cx.listener(|this, _: &VolumeDown, _, cx| this.note("Alt+↓ — тише", cx)))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| {
                this.note("Alt+Shift+→ — вперёд на 10 секунд", cx)
            }))
            .on_action(cx.listener(|this, _: &SeekBack, _, cx| {
                this.note("Alt+Shift+← — назад на 10 секунд", cx)
            }))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.note("↓ — ниже по списку", cx)))
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.note("↑ — выше по списку", cx)))
            .on_action(cx.listener(|this, _: &NextEffect, _, cx| this.note("Tab — следующий эффект", cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.back(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x18191d))
            .text_color(rgb(0xeeedea))
            .font_family("Onest")
            .child(header)
            .child(equalizer)
            .child(timeline)
            .child(div().mt(px(10.)).h(px(1.)).bg(rgba(0xffffff0f)))
            .child(line)
    }
}

/// Эквалайзер: столбики из точек и пик, который медленно опадает. Каждая точка —
/// скруглённый прямоугольник, как в `Scene` ядра.
fn paint_equalizer(
    bounds: Bounds<Pixels>,
    bars: &[f32; BARS],
    peaks: &[f32; COLS],
    window: &mut Window,
) {
    const PITCH: f32 = 8.0;
    const R: f32 = 1.7;
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let rows = ((h / PITCH) as usize).max(2);
    let col_w = w / COLS as f32;
    let unlit = Rgba { r: 1., g: 1., b: 1., a: 0.07 };
    for c in 0..COLS {
        let t = c as f32 / (COLS - 1) as f32;
        let color = Rgba {
            r: ACCENT_A.r + (ACCENT_B.r - ACCENT_A.r) * t,
            g: ACCENT_A.g + (ACCENT_B.g - ACCENT_A.g) * t,
            b: ACCENT_A.b + (ACCENT_B.b - ACCENT_A.b) * t,
            a: 1.,
        };
        let lit = (bars[2 * c].max(bars[2 * c + 1]) * rows as f32).round() as usize;
        let peak = ((peaks[c] * rows as f32).round() as usize).min(rows - 1);
        let x = x0 + c as f32 * col_w + col_w / 2.;
        for row in 0..rows {
            let y = y0 + h - PITCH / 2. - row as f32 * PITCH;
            let (paint, r) = if row < lit {
                (color, R)
            } else if row == peak && peaks[c] > 0.03 {
                (Rgba { a: 0.9, ..color }, R * 1.15)
            } else {
                (unlit, R)
            };
            let dot = Bounds::new(point(px(x - r), px(y - r)), size(px(2. * r), px(2. * r)));
            window.paint_quad(fill(dot, paint).corner_radii(px(r)));
        }
    }
}

/// Выдуманный спектр, как в прототипе: живой, но без звука.
struct Spectrum {
    bars: [f32; BARS],
    peaks: [f32; COLS],
    phases: [[f32; 4]; BARS],
    t: f32,
    beat: f32,
    beat_acc: f32,
    last: Instant,
}

impl Spectrum {
    fn new() -> Self {
        let mut seed = 0x2545_f491_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let phases = std::array::from_fn(|_| {
            [
                next() * 6.283,
                0.7 + next() * 1.5,
                next() * 6.283,
                0.4 + next() * 1.2,
            ]
        });
        Self {
            bars: [0.; BARS],
            peaks: [0.; COLS],
            phases,
            t: 0.,
            beat: 0.,
            beat_acc: 0.,
            last: Instant::now(),
        }
    }

    fn step(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.05);
        self.last = now;
        self.t += dt;
        self.beat_acc += dt;
        if self.beat_acc >= 60. / 112. {
            self.beat_acc -= 60. / 112.;
            self.beat = 1.;
        }
        self.beat = (self.beat - dt * 3.5).max(0.);
        let level = 0.72 + 0.22 * (self.t * 0.23).sin() * (self.t * 0.11 + 1.3).sin();
        for (i, bar) in self.bars.iter_mut().enumerate() {
            let [p1, f1, p2, f2] = self.phases[i];
            let x = i as f32 / (BARS - 1) as f32;
            let env = 0.95 - 0.5 * x + 0.18 * (x * 9. + self.t * 0.3).sin();
            let n = 0.5 + 0.5 * (self.t * f1 * 2.4 + p1).sin() * (self.t * f2 * 1.7 + p2).cos();
            let kick = self.beat * if i < 7 { 0.55 } else { 0.12 * (1. - x) };
            let target = ((0.15 + 0.7 * n) * env * level + kick).clamp(0., 1.);
            let k = if target > *bar { 20. } else { 5. };
            *bar += (target - *bar) * (dt * k).min(1.);
        }
        for (c, peak) in self.peaks.iter_mut().enumerate() {
            let v = self.bars[2 * c].max(self.bars[2 * c + 1]);
            *peak = if v > *peak { v } else { (*peak - dt * 0.35).max(0.) };
        }
    }
}

/// Как запустить карточку: ключи командной строки.
#[derive(Clone, Copy)]
struct Start {
    animate: bool,
    hidden: bool,
    pinned: bool,
    full_fps: bool,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let start = Start {
        animate: !has("--still"),
        hidden: has("--hidden"),
        pinned: has("--pinned"),
        full_fps: has("--full-fps"),
    };
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let onest = include_bytes!("../../../crates/app/assets/fonts/Onest.ttf");
        if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(onest)]) {
            eprintln!("шрифт: {e}");
        }
        bind_keys(cx);
        let mut bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        bounds.origin.y = px(48.);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Без заголовка и рамки; PopUp на Windows — поверх всех окон и без кнопки
            // в панели задач.
            titlebar: None,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            app_id: Some("minip".into()),
            ..Default::default()
        };
        let options = if start.full_fps {
            WindowOptions {
                inactive_frame_interval: None,
                ..options
            }
        } else {
            options
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Card::new(start, window, cx))
        });
        if let Err(e) = opened {
            eprintln!("окно: {e}");
            cx.quit();
        }
    });
}
