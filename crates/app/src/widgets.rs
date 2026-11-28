//! Свои виджеты на canvas: иконки и спектр-шкала.

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::look::Look;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Prev,
    Play,
    Pause,
    Next,
    Wave,
    Search,
}

/// Иконка, нарисованная линиями: не зависит от того, есть ли нужный символ в шрифте.
pub struct IconPaint {
    pub icon: Icon,
    pub color: Color,
}

impl canvas::Program<Message> for IconPaint {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        // Рисуем в квадрате 24×24 и масштабируем под размер виджета.
        f.scale(bounds.width.min(bounds.height) / 24.0);
        let stroke = Stroke::default()
            .with_width(1.8)
            .with_color(self.color)
            .with_line_cap(LineCap::Round);
        let tri = |f: &mut Frame, x0: f32, x1: f32| {
            f.fill(
                &Path::new(|p| {
                    p.move_to(Point::new(x0, 5.5));
                    p.line_to(Point::new(x1, 12.0));
                    p.line_to(Point::new(x0, 18.5));
                    p.close();
                }),
                self.color,
            )
        };
        let bar = |f: &mut Frame, x: f32| {
            f.fill(
                &Path::rounded_rectangle(Point::new(x, 5.5), Size::new(2.4, 13.0), 1.2.into()),
                self.color,
            )
        };
        match self.icon {
            Icon::Play => tri(&mut f, 7.0, 19.0),
            Icon::Pause => {
                bar(&mut f, 7.5);
                bar(&mut f, 14.1);
            }
            Icon::Next => {
                tri(&mut f, 6.0, 15.5);
                bar(&mut f, 15.6);
            }
            // Зеркало «вперёд»: треугольник смотрит влево.
            Icon::Prev => {
                tri(&mut f, 18.0, 8.5);
                bar(&mut f, 6.0);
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
                f.stroke(&Path::circle(Point::new(10.5, 10.5), 5.5), stroke);
                f.stroke(
                    &Path::line(Point::new(14.6, 14.6), Point::new(19.5, 19.5)),
                    stroke,
                );
            }
        }
        vec![f.into_geometry()]
    }
}

/// Спектр и под ним шкала трека. Полоски всегда в цветах обложки, сыгранную часть
/// показывает тонкая линия под ними. Клик в любом месте перематывает.
pub struct Timeline<'a> {
    pub bars: &'a [f32],
    /// Сколько трека сыграно, 0..1.
    pub progress: f32,
    pub look: &'a Look,
    pub seekable: bool,
}

const GAP: f32 = 3.0;
/// Толщина шкалы и отступ от полосок до неё.
const LINE: f32 = 3.0;
const LINE_GAP: f32 = 4.0;

impl Timeline<'_> {
    /// Градиент акцентов по всей ширине: полоски и шкала в одной точке одного цвета.
    fn gradient(&self, width: f32, y: f32) -> canvas::Fill {
        let mut g = canvas::gradient::Linear::new(Point::new(0.0, y), Point::new(width, y));
        let n = self.look.accents.len();
        for (i, &c) in self.look.accents.iter().enumerate() {
            g = g.add_stop(
                if n == 1 {
                    0.0
                } else {
                    i as f32 / (n - 1) as f32
                },
                c,
            );
        }
        g.into()
    }
}

impl canvas::Program<Message> for Timeline<'_> {
    /// Где курсор, 0..1, если он над шкалой.
    type State = Option<f32>;

    fn update(
        &self,
        hover: &mut Option<f32>,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let at = cursor
            .position_in(bounds)
            .map(|p| (p.x / bounds.width).clamp(0.0, 1.0))
            .filter(|_| self.seekable);
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                at.map(|x| canvas::Action::publish(Message::Seek(x)).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                if *hover != at =>
            {
                *hover = at;
                Some(canvas::Action::request_redraw())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        hover: &Option<f32>,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let bars_h = bounds.height - LINE - LINE_GAP;
        let n = self.bars.len().max(1);
        let bar_w = (w - GAP * (n as f32 - 1.0)) / n as f32;

        // Все полоски одним путём и одной заливкой: одна геометрия на кадр, а не 56.
        let bars = Path::new(|p| {
            for (i, &v) in self.bars.iter().enumerate() {
                let h = v * bars_h;
                if h >= 0.5 {
                    p.rounded_rectangle(
                        Point::new(i as f32 * (bar_w + GAP), bars_h - h),
                        Size::new(bar_w, h),
                        (bar_w / 2.0).min(2.0).into(),
                    );
                }
            }
        });
        f.fill(&bars, self.gradient(w, 0.0));

        let y = bounds.height - LINE;
        let line = |x0: f32, x1: f32| {
            Path::rounded_rectangle(
                Point::new(x0, y),
                Size::new((x1 - x0).max(0.0), LINE),
                (LINE / 2.0).into(),
            )
        };
        f.fill(&line(0.0, w), Color::from_rgba(1.0, 1.0, 1.0, 0.12));
        // Под курсором светлым показываем, докуда перемотаем.
        if let Some(x) = *hover {
            let (a, b) = if x > self.progress {
                (self.progress, x)
            } else {
                (x, self.progress)
            };
            f.fill(&line(a * w, b * w), Color::from_rgba(1.0, 1.0, 1.0, 0.3));
        }
        f.fill(&line(0.0, self.progress * w), self.gradient(w, y));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _: &Option<f32>,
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
