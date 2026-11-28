//! Свои виджеты на canvas: иконки и спектр со шкалой трека.

use std::cell::Cell;
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke, gradient};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse, window};
use yminip_core::audio::{Player, Spectrum};

use crate::app::{BARS, Message};
use crate::look::Look;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Prev,
    Play,
    Pause,
    Next,
    Wave,
    Search,
    Settings,
}

/// Иконка, нарисованная линиями: не зависит от того, есть ли нужный символ в шрифте.
pub struct IconPaint {
    pub icon: Icon,
    pub color: Color,
}

impl canvas::Program<Message> for IconPaint {
    /// Иконка не меняется от кадра к кадру: геометрия кэшируется, и при перерисовке
    /// визуализатора iced не считает иконки изменившимися (иначе он расширяет область
    /// перерисовки на всё окно вокруг них).
    type State = IconState;

    fn draw(
        &self,
        state: &IconState,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        // Кэш — по иконке и цвету: кнопка «играть/пауза» — один виджет, который меняет
        // рисунок, а не цвет.
        let key = Some((self.icon, self.color));
        if state.key.get() != key {
            state.key.set(key);
            state.cache.clear();
        }
        let geometry = state.cache.draw(renderer, bounds.size(), |f| {
            // Рисуем в квадрате 24×24 (глиф занимает 4–20) и масштабируем под размер виджета.
            f.scale(bounds.width.min(bounds.height) / 24.0);
            let stroke = Stroke::default()
                .with_width(2.0)
                .with_color(self.color)
                .with_line_cap(LineCap::Round);
            let tri = |f: &mut Frame, x0: f32, x1: f32| {
                let path = Path::new(|p| {
                    p.move_to(Point::new(x0, 4.5));
                    p.line_to(Point::new(x1, 12.0));
                    p.line_to(Point::new(x0, 19.5));
                    p.close();
                });
                f.fill(&path, self.color);
            };
            let bar = |f: &mut Frame, x: f32| {
                f.fill(
                    &Path::rounded_rectangle(Point::new(x, 4.5), Size::new(3.0, 15.0), 1.5.into()),
                    self.color,
                );
            };
            match self.icon {
                // Треугольник сдвинут вправо: так он выглядит по центру.
                Icon::Play => tri(f, 6.5, 20.0),
                Icon::Pause => {
                    bar(f, 6.5);
                    bar(f, 14.5);
                }
                Icon::Next => {
                    tri(f, 4.0, 15.0);
                    bar(f, 16.0);
                }
                // Зеркало «вперёд»: треугольник смотрит влево.
                Icon::Prev => {
                    tri(f, 20.0, 9.0);
                    bar(f, 5.0);
                }
                Icon::Wave => {
                    let wave = Path::new(|p| {
                        p.move_to(Point::new(3.0, 12.0));
                        p.bezier_curve_to(
                            Point::new(6.0, 4.0),
                            Point::new(9.0, 4.0),
                            Point::new(12.0, 12.0),
                        );
                        p.bezier_curve_to(
                            Point::new(15.0, 20.0),
                            Point::new(18.0, 20.0),
                            Point::new(21.0, 12.0),
                        );
                    });
                    f.stroke(&wave, stroke);
                }
                Icon::Search => {
                    f.stroke(&Path::circle(Point::new(10.5, 10.5), 6.0), stroke);
                    f.stroke(
                        &Path::line(Point::new(15.0, 15.0), Point::new(20.0, 20.0)),
                        stroke,
                    );
                }
                // Три ползунка: «настройки» без шестерёнки, которую трудно прочитать в 18 пикселях.
                Icon::Settings => {
                    for (y, knob) in [(7.0, 15.0), (12.0, 8.5), (17.0, 13.0)] {
                        f.stroke(&Path::line(Point::new(4.0, y), Point::new(20.0, y)), stroke);
                        f.fill(&Path::circle(Point::new(knob, y), 2.6), self.color);
                    }
                }
            }
        });
        vec![geometry]
    }
}

#[derive(Default)]
pub struct IconState {
    cache: canvas::Cache,
    key: Cell<Option<(Icon, Color)>>,
}

/// Спектр и под ним шкала трека. Полоски всегда в цветах обложки, сыгранную часть
/// показывает линия под ними. Клик в любом месте перематывает.
///
/// Пока звук идёт, виджет анимирует себя сам: на каждой перерисовке берёт спектр и
/// позицию прямо у плеера и заказывает следующую через 1/60 секунды. Сообщений
/// приложению при этом нет, поэтому окно не пересобирается и не раскладывается
/// заново 60 раз в секунду — только рисуется, и то лишь эта полоса.
pub struct Timeline<'a> {
    pub player: Option<&'a Player>,
    pub look: &'a Look,
    /// Звук идёт: полоски живые, позиция — от плеера на каждом кадре.
    pub live: bool,
    /// Пауза: полоски застыли и приглушены.
    pub frozen: bool,
    /// Позиция, когда звук не идёт (пауза, конец очереди).
    pub position: Duration,
    pub duration: Duration,
    pub seekable: bool,
}

/// Состояние виджета между кадрами.
pub struct TimelineState {
    spectrum: Spectrum,
    bars: [f32; BARS],
    /// Позиция с прошлого кадра, пока звук идёт.
    position: Option<Duration>,
    /// Где курсор, 0..1, если он над шкалой.
    hover: Option<f32>,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            spectrum: Spectrum::new(BARS),
            bars: [0.0; BARS],
            position: None,
            hover: None,
        }
    }
}

/// Частота кадров визуализатора. Не частота монитора: звук обновляет спектр
/// ~100 раз в секунду, а 240 кадров на 240-герцовом мониторе стоили вчетверо больше
/// процессора. Сглаживание полосок считается по времени, на любой частоте одинаково.
const FRAME: Duration = Duration::from_micros(1_000_000 / 60);
const GAP: f32 = 4.0;
/// Высота «точки покоя»: гребёнка видна, даже когда звука нет.
const REST: f32 = 2.0;
/// Шкала: обычная толщина, толщина под курсором и отступ от полосок.
const LINE: f32 = 3.0;
const LINE_HOVER: f32 = 5.0;
const LINE_GAP: f32 = 5.0;

impl Timeline<'_> {
    /// Градиент акцентов по всей ширине: полоски и шкала в одной точке одного цвета.
    fn gradient(&self, width: f32, y: f32, alpha: f32) -> canvas::Fill {
        let mut g = gradient::Linear::new(Point::new(0.0, y), Point::new(width, y));
        for &(at, c) in &self.look.stops {
            g = g.add_stop(
                at,
                Color {
                    a: c.a * alpha,
                    ..c
                },
            );
        }
        g.into()
    }

    /// Следующий кадр анимации. None — анимировать нечего, кадры не нужны.
    fn tick(&self, state: &mut TimelineState, now: Instant) -> Option<canvas::Action<Message>> {
        if self.frozen {
            return None;
        }
        let Some(p) = self.player else {
            state.bars = [0.0; BARS];
            return None;
        };
        // Звука нет и полоски уже опали: стоим.
        if !self.live && state.bars.iter().all(|&b| b == 0.0) {
            state.position = None;
            return None;
        }
        state
            .bars
            .copy_from_slice(state.spectrum.update(p.samples()));
        state.position = self.live.then(|| p.position());
        Some(canvas::Action::request_redraw_at(now + FRAME))
    }
}

impl canvas::Program<Message> for Timeline<'_> {
    type State = TimelineState;

    fn update(
        &self,
        state: &mut TimelineState,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let at = cursor
            .position_in(bounds)
            .map(|p| (p.x / bounds.width).clamp(0.0, 1.0))
            .filter(|_| self.seekable);
        match event {
            canvas::Event::Window(window::Event::RedrawRequested(now)) => self.tick(state, *now),
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                at.map(|x| canvas::Action::publish(Message::Seek(x)).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                if state.hover != at =>
            {
                state.hover = at;
                Some(canvas::Action::request_redraw())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &TimelineState,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        // Сначала вся полоса — фоном. tiny-skia перерисовывает только изменившиеся
        // области и не всегда захватывает сглаженный край полосок: без заливки над ними
        // остаются пиксели от прошлых кадров.
        f.fill_rectangle(Point::ORIGIN, bounds.size(), self.look.bg);
        let bars_h = h - LINE_HOVER - LINE_GAP;
        // Шаг полосок — целое число пикселей, а вся гребёнка по центру: края чёткие.
        let n = BARS as f32;
        let pitch = ((w + GAP) / n).floor();
        let bar_w = pitch - GAP;
        let x0 = ((w - (n * pitch - GAP)) / 2.0).round();
        let radius = (bar_w / 2.0).min(2.0);
        let bar = |p: &mut canvas::path::Builder, i: usize, height: f32| {
            let top_left = Point::new(x0 + i as f32 * pitch, bars_h - height);
            // Радиус не больше половины высоты: у низкой полоски дуги скруглений иначе
            // наезжают друг на друга, и путь выбрасывает точку над полоской.
            let r = radius.min(height / 2.0);
            p.rounded_rectangle(top_left, Size::new(bar_w, height), r.into());
        };

        // Гребёнка покоя, а поверх — живые полоски. Каждый слой — один путь и одна заливка.
        f.fill(
            &Path::new(|p| (0..BARS).for_each(|i| bar(p, i, REST))),
            self.gradient(w, 0.0, 0.35),
        );
        let live = Path::new(|p| {
            for (i, &v) in state.bars.iter().enumerate() {
                // Степень делает силуэт контрастнее: тихое ниже, громкое выше.
                let height = v.powf(1.3) * bars_h;
                if height > REST + 0.5 {
                    bar(p, i, height);
                }
            }
        });
        f.fill(
            &live,
            self.gradient(w, 0.0, if self.frozen { 0.35 } else { 1.0 }),
        );

        let position = state
            .position
            .filter(|_| self.live)
            .unwrap_or(self.position);
        let progress = if self.duration.is_zero() {
            0.0
        } else {
            (position.as_secs_f32() / self.duration.as_secs_f32()).min(1.0)
        };
        let line_h = if state.hover.is_some() {
            LINE_HOVER
        } else {
            LINE
        };
        let y = h - line_h;
        let line = |a: f32, b: f32| {
            let size = Size::new((b - a).max(0.0), line_h);
            Path::rounded_rectangle(Point::new(a, y), size, (line_h / 2.0).into())
        };
        f.fill(&line(0.0, w), Color::from_rgba(1.0, 1.0, 1.0, 0.12));
        // Под курсором светлым показываем, докуда перемотаем.
        if let Some(x) = state.hover {
            let (a, b) = if x > progress {
                (progress, x)
            } else {
                (x, progress)
            };
            f.fill(&line(a * w, b * w), Color::from_rgba(1.0, 1.0, 1.0, 0.3));
        }
        f.fill(
            &line(0.0, progress * w),
            self.gradient(w, y, if self.frozen { 0.6 } else { 1.0 }),
        );
        vec![f.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _: &TimelineState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.seekable && cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}
