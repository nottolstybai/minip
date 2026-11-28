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
    /// рисуется как половина: так скругляют и iced, и CSS.
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
    },
    /// Ломаная: [`Scene::points`] с этими номерами.
    Line { points: Range<usize> },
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

    /// Точки ломаной [`Shape::Line`].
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
}

/// Добавляет ломаные в слой линий.
pub struct Strokes<'a>(&'a mut Scene);

impl Strokes<'_> {
    pub fn line(&mut self, points: impl IntoIterator<Item = [f32; 2]>) {
        let scene = &mut *self.0;
        let start = scene.points.len();
        scene.points.extend(points);
        let end = scene.points.len();
        scene.push(Shape::Line { points: start..end });
    }
}
