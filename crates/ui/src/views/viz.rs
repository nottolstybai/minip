//! Визуализатор и шкала трека под ним.
//!
//! Единственная часть карточки, которая рисует кадры сама. Кадры идут от развёртки
//! монитора (`on_next_frame`), а не от таймера: у спрятанного окна они встают сами.
//! Пока рисовать нечего — пауза, тишина — следующий кадр не заказывается вовсе.
//!
//! Клик по картинке выше шкалы трека — следующий эффект: визуализатор только
//! сообщает о нём ([`NextEffect`]), а сменить, запомнить и сказать — дело карточки.

use std::time::{Duration, Instant};

use gpui_kit::*;
use minip_core::controller::{Changes, Command, Playback};
use minip_core::visual::{Analysis, Effect, EffectKind, Paint, Scene, Shape};

use crate::host::{Changed, Host};
use crate::look::{Look, SEEK_ZONE, TRACK, VIZ_HEIGHT, VIZ_INSET, WIDTH};

/// Полосок спектра; эквалайзер складывает их по две в столбик.
const BARS: usize = 52;
/// Холст эффекта — над шкалой трека. Карточка не меняет размер, поэтому он известен
/// заранее.
const W: f32 = WIDTH - 2.0 * VIZ_INSET;
const H: f32 = VIZ_HEIGHT - SEEK_ZONE;
/// Высота под текстом песни: только шкала трека, без эффекта.
pub const BARE: f32 = SEEK_ZONE;
/// Сверху визуализатор растворяется в фоне под шапкой: точки проявляются полностью
/// на такой высоте от верха.
const FADE: f32 = 0.45 * VIZ_HEIGHT;
/// Точку с непрозрачностью ниже этой глаз не видит.
const FAINT: f32 = 0.02;
/// Толщина шкалы трека; под мышью она толще.
const BAR: f32 = 3.0;
const BAR_HOVER: f32 = 5.0;
/// Непрозрачность сыгранной части шкалы на паузе.
const BAR_FROZEN: f32 = 0.6;
/// Под мышью: докуда перемотает клик.
const HOVER: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.3,
};
/// Во сколько раз гаснет картинка под списком.
const DIM: f32 = 0.18;

/// Подсказка о смене эффекта: «Визуализатор: силуэт». Подсказка берёт строку,
/// которая живёт всю работу программы, поэтому строки готовые.
pub fn announce(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::Equalizer => "Визуализатор: эквалайзер",
        EffectKind::Silhouette => "Визуализатор: силуэт",
        EffectKind::Scope => "Визуализатор: осциллограф",
    }
}

/// Трек дошёл до новой секунды: пора обновить время на карточке.
pub struct Second;

/// Нарисован кадр визуализатора. На этих же кадрах движется длинное название:
/// своих кадров ему не нужно, и на паузе оно стоит вместе с визуализатором.
pub struct Frame;

/// По картинке кликнули: пора следующий эффект.
pub struct NextEffect;

pub struct Viz {
    host: Entity<Host>,
    analysis: Analysis,
    kind: EffectKind,
    effect: Box<dyn Effect>,
    /// Фигуры последнего кадра. Буфер живёт между кадрами.
    scene: Scene,
    /// Пауза: картинка застыла и приглушена.
    frozen: bool,
    /// Трек играет или на паузе: шкалу можно перематывать.
    seekable: bool,
    /// Поверх лежит список: картинка приглушена, шкала не перематывает.
    dim: bool,
    /// Под текстом песни: только шкала трека, эффект не считается и не рисуется,
    /// сцена пуста.
    bare: bool,
    /// Докуда закрашена шкала, в пикселях: без эффекта кадр нужен, только когда
    /// она сдвинулась.
    bar_px: i32,
    /// Мышь над шкалой трека: докуда перемотает клик (0..1).
    hover: Option<f32>,
    /// Сколько трека сыграно, 0..1.
    progress: f32,
    duration: Duration,
    /// Секунда трека, о которой уже сообщили ([`Second`]).
    second: u64,
    /// Следующий кадр уже заказан.
    scheduled: bool,
    /// Номер цепочки кадров: обратный вызов прежней цепочки ничего не делает.
    chain: u64,
    last_frame: Option<Instant>,
    /// Меньше этого с прошлого кадра — пропускаем кадр монитора.
    gap: Duration,
    /// Счётчик для замеров (`--fps`).
    meter: Option<Meter>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Second> for Viz {}
impl EventEmitter<Frame> for Viz {}
impl EventEmitter<NextEffect> for Viz {}

impl Viz {
    pub fn new(
        host: Entity<Host>,
        kind: EffectKind,
        meter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let changed = cx.subscribe_in(&host, window, |this, _, event: &Changed, window, cx| {
            this.changed(event.0, window, cx)
        });
        // Точки красятся цветами обложки: сменились цвета — перерисовать.
        let look = cx.observe_global::<Look>(|_, cx| cx.notify());
        let mut this = Self {
            host,
            analysis: Analysis::new(BARS),
            kind,
            effect: kind.build(),
            scene: Scene::default(),
            frozen: false,
            seekable: false,
            dim: false,
            bare: false,
            bar_px: -1,
            hover: None,
            progress: 0.0,
            duration: Duration::ZERO,
            second: 0,
            scheduled: false,
            chain: 0,
            last_frame: None,
            gap: frame_gap(None),
            meter: meter.then(Meter::new),
            _subscriptions: [changed, look],
        };
        this.sync(cx);
        this.compose();
        this
    }

    /// Какой эффект показан.
    pub fn effect(&self) -> EffectKind {
        self.kind
    }

    /// Сменить эффект: его анимация начинается с чистого листа. Картинка
    /// пересобирается сразу — на паузе кадров нет, а показать новый эффект надо.
    pub fn set_effect(&mut self, kind: EffectKind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.effect = kind.build();
        self.compose();
        cx.notify();
    }

    /// Приглушить картинку под списком или вернуть как была.
    pub fn set_dim(&mut self, dim: bool, cx: &mut Context<Self>) {
        if self.dim != dim {
            self.dim = dim;
            self.hover = None;
            cx.notify();
        }
    }

    /// Под текстом песни остаётся только шкала трека; или вернуть эффект.
    pub fn set_bare(&mut self, bare: bool, cx: &mut Context<Self>) {
        if self.bare != bare {
            self.bare = bare;
            self.bar_px = -1;
            self.hover = None;
            self.compose();
            cx.notify();
        }
    }

    /// Окно снова показали: начать кадры заново. Если отложенный кадр потерялся,
    /// цепочка иначе ждала бы его вечно; прежняя, если жива, тихо закончится.
    pub fn wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chain = self.chain.wrapping_add(1);
        self.scheduled = false;
        self.schedule(window, cx);
    }

    /// Мышь над шкалой: шкала толще и светлым — докуда перемотает клик.
    fn set_hover(&mut self, hover: Option<f32>, cx: &mut Context<Self>) {
        // По пикселю шкалы: не перерисовывать на каждое движение мыши внутри него.
        let hover = hover.map(|h| (h * W).round() / W);
        if self.hover != hover {
            self.hover = hover;
            cx.notify();
        }
    }

    fn height(&self) -> f32 {
        if self.bare { BARE } else { VIZ_HEIGHT }
    }

    fn changed(&mut self, changed: Changes, window: &mut Window, cx: &mut Context<Self>) {
        let mine = Changes::PLAYBACK | Changes::QUEUE | Changes::DEVICE | Changes::AUTH;
        if !changed.intersects(mine) {
            return;
        }
        self.sync(cx);
        // Пауза приглушает картинку, а кадров на паузе нет: пересобрать сейчас.
        self.compose();
        cx.notify();
        // Монитор могли сменить, пока кадры стояли.
        self.gap = frame_gap(window.display(cx).and_then(|d| d.refresh_interval()));
        self.schedule(window, cx);
    }

    /// Прочитать у плеера то, что рисуется не из звука.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let ctl = self.host.read(cx).ctl();
        let playback = ctl.playback();
        self.frozen = playback == Playback::Paused;
        self.seekable = matches!(playback, Playback::Playing | Playback::Paused);
        self.duration = ctl
            .current()
            .map_or(Duration::ZERO, |t| Duration::from_millis(t.duration_ms));
        let position = ctl.position();
        self.progress = if self.duration.is_zero() {
            0.0
        } else {
            (position.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        let second = position.as_secs();
        if second != self.second {
            self.second = second;
            cx.emit(Second);
        }
    }

    /// Нужны ли кадры: трек играет или картинка ещё опадает после него.
    fn wants_frames(&self, cx: &App) -> bool {
        match self.host.read(cx).ctl().playback() {
            Playback::Playing => true,
            // На паузе картинка застыла.
            Playback::Paused => false,
            Playback::Idle | Playback::Loading => {
                !self.bare && !(self.analysis.silent() && self.effect.settled())
            }
        }
    }

    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.scheduled {
            self.scheduled = true;
            let chain = self.chain;
            cx.on_next_frame(window, move |this, window, cx| this.tick(chain, window, cx));
        }
    }

    /// Кадр монитора. Рисуем не каждый: на 240 Гц — каждый четвёртый.
    fn tick(&mut self, chain: u64, window: &mut Window, cx: &mut Context<Self>) {
        if chain != self.chain {
            return;
        }
        self.scheduled = false;
        if !self.wants_frames(cx) {
            return;
        }
        let now = Instant::now();
        let due = self
            .last_frame
            .is_none_or(|t| now.saturating_duration_since(t) >= self.gap);
        if due {
            self.last_frame = Some(now);
            if self.bare {
                self.bare_frame(cx);
            } else {
                self.effect_frame(now, cx);
            }
        }
        if let Some(meter) = &mut self.meter {
            meter.count(due.then(|| now.elapsed()));
        }
        self.schedule(window, cx);
    }

    /// Кадр без эффекта: разбор звука не нужен, а перерисовка — только когда шкала
    /// сдвинулась на пиксель. Кадры всё равно идут: на них едет текст песни.
    fn bare_frame(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        cx.emit(Frame);
        let bar_px = (self.progress * W).round() as i32;
        if bar_px != self.bar_px {
            self.bar_px = bar_px;
            cx.notify();
        }
    }

    /// Кадр эффекта: разобрать звук, сдвинуть анимацию и собрать фигуры.
    fn effect_frame(&mut self, now: Instant, cx: &mut Context<Self>) {
        let dt = self
            .analysis
            .update(self.host.read(cx).ctl().samples(), now);
        self.effect.update(&self.analysis, dt);
        self.compose();
        self.sync(cx);
        cx.emit(Frame);
        cx.notify();
    }

    /// Собрать фигуры кадра из того, что сейчас слышно.
    fn compose(&mut self) {
        self.scene.clear();
        if self.bare {
            return;
        }
        self.effect
            .draw(&self.analysis, W, H, self.frozen, &mut self.scene);
    }

    fn paint(&self, bounds: Bounds<Pixels>, look: &Look, window: &mut Window) {
        let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let dim = if self.dim { DIM } else { 1.0 };
        for (paint, shapes) in self.scene.layers() {
            match paint {
                Paint::Fill { alpha } => {
                    paint_dots(shapes, alpha * dim, x0, y0, look, window);
                    paint_path(alpha * dim, look, window, || {
                        areas(&self.scene, shapes, x0, y0, H)
                    });
                }
                Paint::Stroke { alpha, width } => {
                    paint_path(alpha * dim, look, window, || {
                        lines(&self.scene, shapes, x0, y0, width)
                    });
                }
            }
        }
        self.paint_bar(x0, y0, dim, look, window);
    }

    /// Шкала трека — нижний край визуализатора.
    fn paint_bar(&self, x0: f32, y0: f32, dim: f32, look: &Look, window: &mut Window) {
        let bar = if self.hover.is_some() { BAR_HOVER } else { BAR };
        let y = y0 + self.height() - bar;
        // Часть шкалы от доли `from` до доли `to`.
        let span = |from: f32, to: f32| {
            Bounds::new(
                point(px(x0 + W * from), px(y)),
                size(px(W * (to - from)), px(bar)),
            )
        };
        let rail = Rgba {
            a: TRACK.a * dim,
            ..TRACK
        };
        window.paint_quad(fill(span(0.0, 1.0), rail).corner_radii(px(bar / 2.0)));
        // Светлым — от места, где трек сейчас, до места под мышью.
        if let Some(at) = self.hover {
            let hover = span(at.min(self.progress), at.max(self.progress));
            window.paint_quad(fill(hover, HOVER).corner_radii(px(bar / 2.0)));
        }
        // Сыгранная часть — тот же градиент, что у точек. gpui умеет переход только
        // между двумя цветами, поэтому градиент рисуется по отрезкам между его точками.
        let alpha = if self.frozen { BAR_FROZEN } else { 1.0 } * dim;
        for (from, to, left, right) in look.segments(self.progress, alpha) {
            let color = linear_gradient(
                90.,
                linear_color_stop(left, 0.),
                linear_color_stop(right, 1.),
            );
            window.paint_quad(fill(span(from, to), color));
        }
    }
}

impl Render for Viz {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let seek = (self.seekable && !self.dim).then(|| (self.host.clone(), self.duration));
        // Под списком визуализатор мышь не ловит.
        let catches = !self.dim;
        canvas(
            // Картинка и полоса у шкалы трека под ней ловят мышь каждая своё.
            move |bounds, window, _| {
                catches.then(|| {
                    let split = bounds.bottom() - px(SEEK_ZONE);
                    let art = Bounds::new(
                        bounds.origin,
                        size(bounds.size.width, split - bounds.origin.y),
                    );
                    let zone = Bounds::new(
                        point(bounds.origin.x, split),
                        size(bounds.size.width, px(SEEK_ZONE)),
                    );
                    (
                        window.insert_hitbox(art, HitboxBehavior::Normal),
                        window.insert_hitbox(zone, HitboxBehavior::Normal),
                    )
                })
            },
            move |bounds, zones, window, cx| {
                this.read(cx).paint(bounds, cx.global::<Look>(), window);
                let Some((art, zone)) = zones else {
                    return;
                };
                listen_art(this.clone(), art, window);
                if let Some((host, duration)) = seek {
                    listen_seek(this, host, duration, zone, window);
                }
            },
        )
        .size_full()
    }
}

/// Сколько кадров монитора пришло и сколько из них нарисовано за секунду.
struct Meter {
    since: Instant,
    ticks: u32,
    frames: u32,
    /// Сколько заняла наша часть кадров: разбор звука и сборка фигур.
    work: Duration,
}

impl Meter {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            ticks: 0,
            frames: 0,
            work: Duration::ZERO,
        }
    }

    /// Кадр монитора; `work` — сколько заняла подготовка кадра, если его рисуем.
    fn count(&mut self, work: Option<Duration>) {
        self.ticks += 1;
        if let Some(work) = work {
            self.frames += 1;
            self.work += work;
        }
        if self.since.elapsed() >= Duration::from_secs(1) {
            eprintln!(
                "fps: monitor={} drawn={} step_us={}",
                self.ticks,
                self.frames,
                self.work.as_micros() / u128::from(self.frames.max(1))
            );
            *self = Self::new();
        }
    }
}

/// Клик по картинке — следующий эффект. Сменит его карточка.
fn listen_art(viz: Entity<Viz>, art: Hitbox, window: &mut Window) {
    window.set_cursor_style(CursorStyle::PointingHand, &art);
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && art.is_hovered(window)
        {
            viz.update(cx, |_, cx| cx.emit(NextEffect));
        }
    });
}

/// Шкала трека: мышь над ней показывает, докуда перемотает клик, клик перематывает.
fn listen_seek(
    viz: Entity<Viz>,
    host: Entity<Host>,
    duration: Duration,
    zone: Hitbox,
    window: &mut Window,
) {
    window.set_cursor_style(CursorStyle::PointingHand, &zone);
    let over = zone.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let at = over
            .is_hovered(window)
            .then(|| fraction(&over, event.position.x));
        viz.update(cx, |viz, cx| viz.set_hover(at, cx));
    });
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && zone.is_hovered(window)
        {
            let to = duration.mul_f32(fraction(&zone, event.position.x));
            host.update(cx, |host, cx| host.command(Command::SeekTo(to), cx));
        }
    });
}

/// Где `x` на ширине `zone`: 0 — левый край, 1 — правый.
fn fraction(zone: &Hitbox, x: Pixels) -> f32 {
    (f32::from(x - zone.bounds.origin.x) / f32::from(zone.bounds.size.width)).clamp(0.0, 1.0)
}

/// Прямоугольники и точки слоя заливки. Сверху они растворяются в фоне (см. [`FADE`]).
fn paint_dots(shapes: &[Shape], alpha: f32, x0: f32, y0: f32, look: &Look, window: &mut Window) {
    if !shapes.iter().any(|s| matches!(s, Shape::Rect { .. })) {
        return;
    }
    // Слой сцены — один слой gpui. Иначе gpui для каждой фигуры отдельно ищет
    // её место в порядке наложения, и на сотнях точек это съедает почти всё
    // время кадра. Фигуры одного слоя друг друга не перекрывают.
    window.paint_layer(|window| {
        for shape in shapes {
            let Shape::Rect { x, y, w, h, radius } = *shape else {
                continue;
            };
            let a = alpha * ((y + h / 2.0) / FADE).min(1.0);
            // Верхние ряды негорящих точек растворены до невидимости: не рисуем.
            if a < FAINT {
                continue;
            }
            let color = look.at((x + w / 2.0) / W, a);
            let dot = Bounds::new(point(px(x0 + x), px(y0 + y)), size(px(w), px(h)));
            // Круг — прозрачный квадрат с рамкой шириной в радиус: рамка закрашивает
            // его целиком, пока радиус — половина короткой стороны (так у всех
            // прямоугольников эффектов). Залитый скруглённый квадрат gpui режет на пять
            // (середину и четыре полосы с краями), а у такого середины нет, и он
            // остаётся одной фигурой: точки эквалайзера втрое дешевле, 80 → 27 мкс
            // на кадр.
            window.paint_quad(
                fill(dot, Hsla::transparent_black())
                    .corner_radii(px(radius))
                    .border_widths(px(radius))
                    .border_color(color),
            );
        }
    });
}

/// Нарисовать путь слоя градиентом акцентов. Почти прозрачный слой (под списком —
/// дальние заливки силуэта) не стоит и строить. Верх путей, в отличие от точек,
/// не растворяется: линия тонкая и держится низко.
///
/// Путь gpui выделяет память на каждой отрисовке; на шести путях за кадр это
/// терпимо.
fn paint_path(alpha: f32, look: &Look, window: &mut Window, build: impl FnOnce() -> Option<Path>) {
    if alpha < FAINT {
        return;
    }
    if let Some(path) = build() {
        window.paint_path(path, gradient(look, alpha));
    }
}

/// Градиент акцентов на всю ширину пути. В градиенте gpui только две точки: для
/// линий и заливок хватает крайних цветов.
fn gradient(look: &Look, alpha: f32) -> Background {
    linear_gradient(
        90.,
        linear_color_stop(look.at(0., alpha), 0.),
        linear_color_stop(look.at(1., alpha), 1.),
    )
}

/// Линии слоя — одним путём. None — линий в слое нет.
fn lines(scene: &Scene, shapes: &[Shape], x0: f32, y0: f32, width: f32) -> Option<Path> {
    let mut path = PathBuilder::stroke(px(width));
    // Как обещает сцена: стыки срезаны, концы круглые — линия не выходит за свои
    // точки дальше чем на полтолщины.
    if let PathStyle::Stroke(options) = &mut path.style {
        options.line_cap = LineCap::Round;
        options.line_join = LineJoin::Bevel;
    }
    let at = |[x, y]: [f32; 2]| point(px(x0 + x), px(y0 + y));
    let mut any = false;
    for shape in shapes {
        let Shape::Line { points, smooth } = shape else {
            continue;
        };
        any |= trace(&mut path, scene.points(points), *smooth, at);
    }
    any.then(|| path.build().ok()).flatten()
}

/// Области слоя заливки — одним путём: каждая — кривая, замкнутая вниз до нижнего
/// края холста высотой `h`. None — областей в слое нет.
fn areas(scene: &Scene, shapes: &[Shape], x0: f32, y0: f32, h: f32) -> Option<Path> {
    // Области одного слоя могут перекрыться: пусть сложатся, а не вычтутся.
    let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }));
    let at = |[x, y]: [f32; 2]| point(px(x0 + x), px(y0 + y));
    let mut any = false;
    for shape in shapes {
        let Shape::Area { points, smooth } = shape else {
            continue;
        };
        let points = scene.points(points);
        let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
            continue;
        };
        trace(&mut path, points, *smooth, at);
        path.line_to(at([last[0], h]));
        path.line_to(at([first[0], h]));
        path.close();
        any = true;
    }
    any.then(|| path.build().ok()).flatten()
}

/// Провести путь по точкам фигуры: ломаной или гладкой кривой по ним как по опорам
/// ([`Shape::smooth`]). Гладкая — одна квадратичная кривая на изгиб: путь gpui
/// стоит тем больше, чем больше в нём кривых, а ломаной на ту же плавность нужно
/// в несколько раз больше отрезков. false — точек нет.
fn trace(
    path: &mut PathBuilder,
    points: &[[f32; 2]],
    smooth: bool,
    at: impl Fn([f32; 2]) -> Point<Pixels>,
) -> bool {
    let Some((&first, rest)) = points.split_first() else {
        return false;
    };
    path.move_to(at(first));
    if !smooth || points.len() < 3 {
        for &p in rest {
            path.line_to(at(p));
        }
        return true;
    }
    let mid = |[ax, ay]: [f32; 2], [bx, by]: [f32; 2]| [(ax + bx) / 2.0, (ay + by) / 2.0];
    path.line_to(at(mid(points[0], points[1])));
    for pair in points[1..].windows(2) {
        path.curve_to(at(mid(pair[0], pair[1])), at(pair[0]));
    }
    path.line_to(at(points[points.len() - 1]));
    true
}

/// Сколько должно пройти с прошлого кадра, чтобы рисовать новый.
///
/// Кадры приходят от монитора, с его частотой. Рисуем каждый n-й, выбирая n так,
/// чтобы вышло ближе всего к 60 в секунду: 60 Гц — каждый, 120 — второй, 240 —
/// четвёртый. Порог — на полкадра монитора раньше, чтобы дрожание развёртки
/// не превращало «каждый четвёртый» в «то третий, то пятый».
fn frame_gap(vblank: Option<Duration>) -> Duration {
    const TARGET: f32 = 1.0 / 60.0;
    // Частота неизвестна (или кадр короче 0,5 мс — так монитор не умеет): порог,
    // который подходит и 60, и 120, и 240 Гц.
    let Some(v) = vblank.map(|d| d.as_secs_f32()).filter(|v| *v > 0.0005) else {
        return Duration::from_secs_f32(TARGET * 0.875);
    };
    let n = (TARGET / v).round().max(1.0);
    Duration::from_secs_f32((n - 0.5) * v)
}

#[cfg(test)]
mod tests {
    // Не `use super::*`: вместе с gpui оттуда пришёл бы его макрос `test`
    // и заслонил обычный.
    use std::time::Duration;

    use minip_core::visual::EffectKind;

    use super::{announce, frame_gap};

    #[test]
    fn the_toast_names_the_effect() {
        for kind in EffectKind::ALL {
            let expected = format!("Визуализатор: {}", kind.label().to_lowercase());
            assert_eq!(announce(kind), expected);
        }
    }

    /// Сколько кадров в секунду выйдет на мониторе с такой частотой.
    fn fps(hz: f32) -> f32 {
        let v = 1.0 / hz;
        let gap = frame_gap(Some(Duration::from_secs_f32(v))).as_secs_f32();
        // Рисуем на первом кадре монитора не раньше порога.
        hz / (gap / v).ceil()
    }

    #[test]
    fn frames_stay_near_sixty_on_any_monitor() {
        for (hz, expected) in [
            (60.0, 60.0),
            (75.0, 75.0),
            (120.0, 60.0),
            (144.0, 72.0),
            (165.0, 55.0),
            (240.0, 60.0),
        ] {
            assert!((fps(hz) - expected).abs() < 0.5, "{hz} Гц: {}", fps(hz));
        }
    }

    #[test]
    fn vblank_jitter_does_not_change_which_frame_is_drawn() {
        // 240 Гц: кадр монитора каждые 4,17 мс, рисуем четвёртый (16,7 мс). Третий
        // (12,5 мс) не проходит и с запасом на дрожание, четвёртый проходит.
        let gap = frame_gap(Some(Duration::from_secs_f32(1.0 / 240.0))).as_secs_f32();
        assert!(gap > 0.0125 + 0.0015 && gap < 0.0167 - 0.0015, "{gap}");
    }

    #[test]
    fn an_unknown_rate_still_draws_about_sixty() {
        let gap = frame_gap(None).as_secs_f32();
        assert!(gap > 0.0125 && gap < 0.0167);
    }
}
