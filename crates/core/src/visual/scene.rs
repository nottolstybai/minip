//! Что нарисовать: фигуры кадра без привязки к GUI.
//!
//! Источник цвета у всех фигур один — градиент акцентов обложки, растянутый на всю
//! ширину холста: фигура в точке x получает цвет градиента в x. Поэтому у слоя есть
//! только непрозрачность. Слой — это фигуры с одной заливкой: интерфейс рисует его
//! одним путём, это намного дешевле, чем по пути на каждую полоску.

use std::ops::Range;

/// Как рисовать фигуры слоя.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    /// Залить градиентом с этой непрозрачностью.
    Fill { alpha: f32 },
    /// Провести линии толщиной `width`: стыки срезаны, концы круглые — линия не выходит
    /// за свои точки дальше чем на полтолщины.
    Stroke { alpha: f32, width: f32 },
}

/// Фигура. Координаты — в пикселях от левого верхнего угла холста.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Прямоугольник со скруглёнными углами. Радиус больше половины короткой стороны
    /// рисуется как половина: так скругляют и gpui, и CSS.
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
    },
    /// Линия через [`Scene::points`] с этими номерами: ломаная или, если `smooth`,
    /// гладкая кривая по ним как по опорам (см. [`Shape::smooth`]). Бывает только
    /// в слое линий.
    Line { points: Range<usize>, smooth: bool },
    /// Область под линией через [`Scene::points`] с этими номерами, слева направо;
    /// `smooth` — как у [`Shape::Line`]. Снизу она замкнута до нижнего края холста:
    /// рисующий сам опускает её края на высоту холста. Бывает только в слое заливки.
    Area { points: Range<usize>, smooth: bool },
}

impl Shape {
    /// Гладкая кривая по опорам — как `quadraticCurveTo` по серединам в прототипе:
    /// от первой опоры прямо к середине первого отрезка, дальше квадратичными
    /// изгибами: кривая проходит через середины между соседними опорами, а каждая
    /// опора тянет её к себе. От середины последнего отрезка — прямо к последней
    /// опоре. Кривая не выходит из прямоугольника своих опор: если опоры внутри
    /// холста, внутри и она. Рисующему так дешевле: изгиб — одна кривая, а не
    /// десяток отрезков.
    pub const fn smooth(&self) -> bool {
        match self {
            Self::Line { smooth, .. } | Self::Area { smooth, .. } => *smooth,
            Self::Rect { .. } => false,
        }
    }
}

/// Слой: заливка и номера его фигур.
struct Layer {
    paint: Paint,
    shapes: Range<usize>,
}

/// Кадр эффекта. Живёт между кадрами: [`Scene::clear`] оставляет память
/// за собой, и в установившемся режиме кадр ничего не выделяет.
#[derive(Default)]
pub struct Scene {
    layers: Vec<Layer>,
    shapes: Vec<Shape>,
    points: Vec<[f32; 2]>,
}

impl Scene {
    pub fn clear(&mut self) {
        self.layers.clear();
        self.shapes.clear();
        self.points.clear();
    }

    /// Слои по порядку, снизу вверх: заливка и фигуры. Пустые слои пропускаются.
    pub fn layers(&self) -> impl Iterator<Item = (Paint, &[Shape])> {
        self.layers.iter().filter_map(|l| {
            let shapes = self.shapes.get(l.shapes.clone())?;
            (!shapes.is_empty()).then_some((l.paint, shapes))
        })
    }

    /// Точки ломаной [`Shape::Line`] или кривой над областью [`Shape::Area`].
    pub fn points(&self, line: &Range<usize>) -> &[[f32; 2]] {
        self.points.get(line.clone()).unwrap_or_default()
    }

    /// Новый слой заливки поверх прежних.
    pub fn fill(&mut self, alpha: f32) -> Fills<'_> {
        self.layer(Paint::Fill { alpha });
        Fills(self)
    }

    /// Новый слой линий поверх прежних.
    pub fn stroke(&mut self, alpha: f32, width: f32) -> Strokes<'_> {
        self.layer(Paint::Stroke { alpha, width });
        Strokes(self)
    }

    fn layer(&mut self, paint: Paint) {
        let at = self.shapes.len();
        self.layers.push(Layer {
            paint,
            shapes: at..at,
        });
    }

    fn push(&mut self, shape: Shape) {
        self.shapes.push(shape);
        if let Some(l) = self.layers.last_mut() {
            l.shapes.end = self.shapes.len();
        }
    }

    /// Дописать точки фигуры; возвращает их номера.
    fn extend(&mut self, points: impl IntoIterator<Item = [f32; 2]>) -> Range<usize> {
        let start = self.points.len();
        self.points.extend(points);
        start..self.points.len()
    }
}

/// Добавляет фигуры в слой заливки.
pub struct Fills<'a>(&'a mut Scene);

impl Fills<'_> {
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32) {
        self.0.push(Shape::Rect { x, y, w, h, radius });
    }

    /// Круг — это квадрат, скруглённый до конца.
    pub fn circle(&mut self, x: f32, y: f32, r: f32) {
        self.rect(x - r, y - r, 2.0 * r, 2.0 * r, r);
    }

    /// Область под ломаной `points` (слева направо) до нижнего края холста.
    pub fn area(&mut self, points: impl IntoIterator<Item = [f32; 2]>) {
        let points = self.0.extend(points);
        self.0.push(Shape::Area {
            points,
            smooth: false,
        });
    }

    /// Область под гладкой кривой по опорам `points` ([`Shape::smooth`]).
    pub fn smooth_area(&mut self, points: impl IntoIterator<Item = [f32; 2]>) {
        let points = self.0.extend(points);
        self.0.push(Shape::Area {
            points,
            smooth: true,
        });
    }
}

/// Добавляет ломаные в слой линий.
pub struct Strokes<'a>(&'a mut Scene);

impl Strokes<'_> {
    pub fn line(&mut self, points: impl IntoIterator<Item = [f32; 2]>) {
        let points = self.0.extend(points);
        self.0.push(Shape::Line {
            points,
            smooth: false,
        });
    }

    /// Гладкая кривая по опорам `points` ([`Shape::smooth`]).
    pub fn smooth_line(&mut self, points: impl IntoIterator<Item = [f32; 2]>) {
        let points = self.0.extend(points);
        self.0.push(Shape::Line {
            points,
            smooth: true,
        });
    }
}
