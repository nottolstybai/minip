//! Свои виджеты на canvas: иконки и визуализатор со шкалой трека.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke, gradient};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse, window};
use minip_core::audio::Player;
use minip_core::visual::{Analysis, Effect, EffectKind, Paint, Scene, Shape};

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

/// Визуализатор и под ним шкала трека. Визуализатор рисует текущий эффект в цветах
/// обложки, сыгранную часть показывает линия под ним. Клик по визуализатору
/// переключает эффект, клик по шкале перематывает.
///
/// Пока звук идёт, виджет анимирует себя сам: на каждой перерисовке берёт семплы и
/// позицию прямо у плеера и заказывает следующую через 1/60 секунды. Сообщений
/// приложению при этом нет, поэтому окно не пересобирается и не раскладывается
/// заново 60 раз в секунду — только рисуется, и то лишь эта полоса.
pub struct Timeline<'a> {
    pub player: Option<&'a Player>,
    pub look: &'a Look,
    /// Какой эффект рисовать.
    pub effect: EffectKind,
    /// Звук идёт: визуализатор живой, позиция — от плеера на каждом кадре.
    pub live: bool,
    /// Пауза: визуализатор застыл и приглушён.
    pub frozen: bool,
    /// Позиция, когда звук не идёт (пауза, конец очереди).
    pub position: Duration,
    pub duration: Duration,
    pub seekable: bool,
}

/// Состояние виджета между кадрами.
pub struct TimelineState {
    analysis: Analysis,
    /// Эффект и какого он вида: вид сменили — эффект собирается заново.
    kind: EffectKind,
    effect: Box<dyn Effect>,
    /// Фигуры кадра. Буфер переживает кадры, чтобы не выделять память на каждом;
    /// RefCell — потому что iced рисует по неизменяемому состоянию.
    scene: RefCell<Scene>,
    /// Позиция с прошлого кадра, пока звук идёт.
    position: Option<Duration>,
    /// Где курсор, 0..1, если он над шкалой.
    hover: Option<f32>,
}

impl Default for TimelineState {
    fn default() -> Self {
        let kind = EffectKind::default();
        Self {
            analysis: Analysis::new(BARS),
            kind,
            effect: kind.build(),
            scene: RefCell::default(),
            position: None,
            hover: None,
        }
    }
}

/// Частота кадров визуализатора. Не частота монитора: звук обновляет спектр
/// ~100 раз в секунду, а 240 кадров на 240-герцовом мониторе стоили вчетверо больше
/// процессора. Сглаживание считается по времени, на любой частоте одинаково.
const FRAME: Duration = Duration::from_micros(1_000_000 / 60);
/// Шкала: обычная толщина, толщина под курсором и отступ от визуализатора.
const LINE: f32 = 3.0;
const LINE_HOVER: f32 = 5.0;
const LINE_GAP: f32 = 5.0;
/// Полоса внизу виджета, где клик перематывает: шкала и отступ над ней.
const SEEK_ZONE: f32 = LINE_HOVER + LINE_GAP;

impl Timeline<'_> {
    /// Градиент акцентов по всей ширине: эффект и шкала в одной точке одного цвета.
    fn gradient(&self, width: f32, y: f32, alpha: f32) -> canvas::Gradient {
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
        // Без плеера звука нет вовсе: всё опадает, как после конца трека.
        let ring = self.player.map(Player::samples);
        let live = self.live && ring.is_some();
        // Звука нет и всё уже затихло: стоим.
        if !live && state.analysis.silent() && state.effect.settled() {
            state.position = None;
            return None;
        }
        let dt = state.analysis.update(ring, now);
        state.effect.update(&state.analysis, dt);
        state.position = self.player.filter(|_| live).map(Player::position);
        Some(canvas::Action::request_redraw_at(now + FRAME))
    }
}

impl TimelineState {
    /// Взять эффект, который выбран сейчас. Анимация нового начинается с чистого листа.
    fn switch(&mut self, kind: EffectKind) {
        if self.kind != kind {
            self.kind = kind;
            self.effect = kind.build();
        }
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
        let over = cursor.position_in(bounds);
        // Внизу — шкала: там клик перематывает, выше — переключает эффект.
        let on_line = over.is_some_and(|p| p.y >= bounds.height - SEEK_ZONE);
        let at = over
            .filter(|_| on_line && self.seekable)
            .map(|p| (p.x / bounds.width).clamp(0.0, 1.0));
        match event {
            // Перерисовке всегда предшествует это событие: тут эффект и сменяется,
            // кто бы его ни выбрал — клик, клавиша или настройки.
            canvas::Event::Window(window::Event::RedrawRequested(now)) => {
                state.switch(self.effect);
                self.tick(state, *now)
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                match (at, over) {
                    (Some(x), _) => Some(canvas::Action::publish(Message::Seek(x)).and_capture()),
                    (None, Some(_)) if !on_line => {
                        Some(canvas::Action::publish(Message::NextEffect).and_capture())
                    }
                    _ => None,
                }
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
        // области и не всегда захватывает сглаженный край фигур: без заливки над ними
        // остаются пиксели от прошлых кадров.
        f.fill_rectangle(Point::ORIGIN, bounds.size(), self.look.bg);

        let mut scene = state.scene.borrow_mut();
        scene.clear();
        state
            .effect
            .draw(&state.analysis, w, h - SEEK_ZONE, self.frozen, &mut scene);
        for (paint, shapes) in scene.layers() {
            // Слой — один путь и одна заливка.
            let path = Path::new(|p| {
                shapes
                    .iter()
                    .for_each(|s| trace(p, &scene, s, h - SEEK_ZONE))
            });
            match paint {
                Paint::Fill { alpha } => f.fill(&path, self.gradient(w, 0.0, alpha)),
                Paint::Stroke { alpha, width } => f.stroke(
                    &path,
                    Stroke {
                        style: self.gradient(w, 0.0, alpha).into(),
                        width,
                        line_cap: LineCap::Round,
                        // Срез, а не скругление: tiny-skia строит контур линии заново каждый
                        // кадр, и дуга на каждом из 127 стыков — заметная доля кадра.
                        line_join: LineJoin::Bevel,
                        ..Stroke::default()
                    },
                ),
            }
        }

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
        // Визуализатор кликабелен всегда, шкала — когда есть что перематывать.
        let clickable = cursor
            .position_in(bounds)
            .is_some_and(|p| p.y < bounds.height - SEEK_ZONE || self.seekable);
        if clickable {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

/// Добавить фигуру эффекта к пути. `bottom` — нижний край холста эффекта: до него
/// опускается область под кривой.
fn trace(p: &mut canvas::path::Builder, scene: &Scene, shape: &Shape, bottom: f32) {
    match shape {
        Shape::Rect { x, y, w, h, radius } => {
            p.rounded_rectangle(Point::new(*x, *y), Size::new(*w, *h), (*radius).into());
        }
        Shape::Line { points } => {
            let mut points = scene.points(points).iter();
            if let Some(&[x, y]) = points.next() {
                p.move_to(Point::new(x, y));
                for &[x, y] in points {
                    p.line_to(Point::new(x, y));
                }
            }
        }
        Shape::Area { points } => {
            let points = scene.points(points);
            if let (Some(&[x0, y0]), Some(&[x1, _])) = (points.first(), points.last()) {
                p.move_to(Point::new(x0, y0));
                for &[x, y] in &points[1..] {
                    p.line_to(Point::new(x, y));
                }
                p.line_to(Point::new(x1, bottom));
                p.line_to(Point::new(x0, bottom));
                p.close();
            }
        }
    }
}
