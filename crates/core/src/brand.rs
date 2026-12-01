//! Иконка приложения. Один рисунок для трея, окна и файла .exe: файлы значков
//! (`crates/ui/assets/icon.ico`, `icon.icns`, `docs/icon.png`) пишет из него пример
//! `make-icon`. В строке меню macOS — его шаблон: одни точки.
//!
//! «Матрица»: тёмный скруглённый квадрат, на нём столбики из янтарных точек
//! разной высоты, над ними — погасшие точки. Это эквалайзер карточки.

/// Цвет точек и фона: янтарь и тёплый тёмный, как фон карточки без обложки.
const AMBER: [f32; 3] = [0xf2 as f32, 0xc1 as f32, 0x4e as f32];
const DARK: [f32; 3] = [0x1f as f32, 0x1b as f32, 0x18 as f32];
/// Радиус скругления квадрата в долях стороны.
const RADIUS: f32 = 30.0 / 128.0;
/// Центры столбиков и рядов (снизу вверх) в долях стороны.
const COLUMNS: [f32; 4] = [34.0 / 128.0, 54.0 / 128.0, 74.0 / 128.0, 94.0 / 128.0];
const ROWS: [f32; 4] = [92.0 / 128.0, 74.0 / 128.0, 56.0 / 128.0, 38.0 / 128.0];
/// Сколько точек горит в каждом столбике.
const LIT: [usize; 4] = [2, 4, 3, 1];
/// Радиус точки в долях стороны. В крошечной иконке точка не меньше чем
/// `DOT_MIN_PX` пикселей в радиусе, иначе в трее она растворяется.
const DOT: f32 = 7.0 / 128.0;
const DOT_MIN_PX: f32 = 1.1;
/// Непрозрачность погасших точек.
const UNLIT: f32 = 0.22;
/// Сглаживание: каждый пиксель — среднее 4×4 точек.
const SS: u32 = 4;
/// Шаблон — середина иконки шириной в эту долю её стороны: без квадрата точки
/// занимают почти весь значок.
const TEMPLATE_VIEW: f32 = 0.64;

/// Иконка `size`×`size` в RGBA.
pub fn icon(size: u32) -> Vec<u8> {
    let dot = DOT.max(DOT_MIN_PX / size as f32);
    render(size, |px, py| {
        if !in_square(px, py) {
            return (DARK, 0.0);
        }
        let k = glow(px, py, dot);
        (
            std::array::from_fn(|c| DARK[c] + (AMBER[c] - DARK[c]) * k),
            1.0,
        )
    })
}

/// Значок для строки меню macOS: те же точки, чёрные на прозрачном, без квадрата.
/// Система берёт от него только непрозрачность и красит под светлую или тёмную
/// строку меню.
pub fn template(size: u32) -> Vec<u8> {
    let dot = DOT.max(DOT_MIN_PX * TEMPLATE_VIEW / size as f32);
    let at = |p: f32| 0.5 + (p - 0.5) * TEMPLATE_VIEW;
    render(size, |px, py| ([0.0; 3], glow(at(px), at(py), dot)))
}

/// Картинка `size`×`size` в RGBA. `paint` даёт цвет и непрозрачность точки
/// (координаты в долях стороны).
fn render(size: u32, paint: impl Fn(f32, f32) -> ([f32; 3], f32)) -> Vec<u8> {
    let s = size as f32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut cover = 0.0f32;
            let mut color = [0.0f32; 3];
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = (x as f32 + (sx as f32 + 0.5) / SS as f32) / s;
                    let py = (y as f32 + (sy as f32 + 0.5) / SS as f32) / s;
                    let (c, a) = paint(px, py);
                    cover += a;
                    for i in 0..3 {
                        color[i] += c[i] * a;
                    }
                }
            }
            for c in color {
                rgba.push(if cover > 0.0 {
                    (c / cover).round() as u8
                } else {
                    0
                });
            }
            rgba.push((cover / (SS * SS) as f32 * 255.0).round() as u8);
        }
    }
    rgba
}

/// Насколько янтарна точка (px, py): 1 — горящая точка, `UNLIT` — погасшая, 0 — фон.
fn glow(px: f32, py: f32, dot: f32) -> f32 {
    for (col, &cx) in COLUMNS.iter().enumerate() {
        for (row, &cy) in ROWS.iter().enumerate() {
            if (px - cx).hypot(py - cy) <= dot {
                return if row < LIT[col] { 1.0 } else { UNLIT };
            }
        }
    }
    0.0
}

/// Внутри ли скруглённого квадрата во всю сторону.
fn in_square(px: f32, py: f32) -> bool {
    let (dx, dy) = (
        (px - 0.5).abs() - (0.5 - RADIUS),
        (py - 0.5).abs() - (0.5 - RADIUS),
    );
    dx.max(0.0).hypot(dy.max(0.0)) <= RADIUS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Цвет пикселя (x, y) иконки `size`.
    fn at(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    #[test]
    fn lit_dots_are_amber_unlit_dim_and_corners_clear() {
        let size = 128;
        let img = icon(size);
        assert_eq!(img.len(), (size * size * 4) as usize);
        // Угол за скруглением прозрачен, середина фона — тёмная и непрозрачная.
        assert_eq!(at(&img, size, 0, 0)[3], 0);
        assert_eq!(at(&img, size, 64, 112), [0x1f, 0x1b, 0x18, 255]);
        // Нижняя точка первого столбика горит, верхняя — погасла.
        let lit = at(&img, size, 34, 92);
        assert_eq!(&lit[..3], &[0xf2, 0xc1, 0x4e]);
        let unlit = at(&img, size, 34, 38);
        assert!(unlit[0] > 0x1f && unlit[0] < 0x60, "погасшая: {unlit:?}");
    }

    #[test]
    fn the_menu_bar_template_is_dots_alone() {
        let size = 36;
        let img = template(size);
        // Квадрата нет: вокруг точек прозрачно.
        assert_eq!(at(&img, size, 0, 0)[3], 0);
        assert_eq!(at(&img, size, 18, 35)[3], 0);
        // От шаблона система берёт только непрозрачность: горящая точка — сплошная,
        // погасшая — бледная.
        assert!(at(&img, size, 5, 30)[3] > 200);
        let unlit = at(&img, size, 5, 7)[3];
        assert!((30..90).contains(&unlit), "погасшая: {unlit}");
    }

    #[test]
    fn a_tray_icon_keeps_its_dots_visible() {
        // В 16 пикселях горящая точка всё ещё заметно светлее фона.
        let size = 16;
        let img = icon(size);
        let lit = at(&img, size, 6, 9);
        assert!(lit[0] > 0x90, "точка в трее растворилась: {lit:?}");
    }
}
