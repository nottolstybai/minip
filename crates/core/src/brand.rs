//! Иконка приложения. Один рисунок для трея, окна и файла .exe (assets/icon.ico
//! генерируется из него же примером `make-icon`).

const AMBER: [f32; 3] = [0xf2 as f32, 0xc1 as f32, 0x4e as f32];
const DARK: [f32; 3] = [0x18 as f32, 0x19 as f32, 0x1d as f32];
/// Полоски эквалайзера в долях стороны: (левый край, высота).
const BARS: [(f32, f32); 3] = [(0.25, 0.31), (0.453, 0.56), (0.656, 0.38)];
const BAR_W: f32 = 0.094;
const RADIUS: f32 = 0.25;
/// Сглаживание: каждый пиксель — среднее 4×4 точек.
const SS: u32 = 4;

/// Иконка `size`×`size` в RGBA: янтарный скруглённый квадрат с тремя тёмными
/// полосками эквалайзера — как визуализатор плеера.
pub fn icon(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut cover, mut dark) = (0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    // Точка в долях стороны.
                    let px = (x as f32 + (sx as f32 + 0.5) / SS as f32) / s;
                    let py = (y as f32 + (sy as f32 + 0.5) / SS as f32) / s;
                    if !in_square(px, py) {
                        continue;
                    }
                    cover += 1.0;
                    if BARS.iter().any(|&(bx, h)| in_bar(px, py, bx, h)) {
                        dark += 1.0;
                    }
                }
            }
            let n = (SS * SS) as f32;
            let k = if cover > 0.0 { dark / cover } else { 0.0 };
            for c in 0..3 {
                rgba.push((AMBER[c] + (DARK[c] - AMBER[c]) * k).round() as u8);
            }
            rgba.push((cover / n * 255.0).round() as u8);
        }
    }
    rgba
}

/// Внутри ли полоски-капсулы (концы скруглены, как у полосок визуализатора).
fn in_bar(px: f32, py: f32, left: f32, height: f32) -> bool {
    let r = BAR_W / 2.0;
    let cx = left + r;
    // Расстояние до центрального отрезка капсулы.
    let dy = ((py - 0.5).abs() - (height / 2.0 - r)).max(0.0);
    (px - cx).hypot(dy) <= r
}

/// Внутри ли скруглённого квадрата во всю сторону.
fn in_square(px: f32, py: f32) -> bool {
    let (dx, dy) = (
        (px - 0.5).abs() - (0.5 - RADIUS),
        (py - 0.5).abs() - (0.5 - RADIUS),
    );
    dx.max(0.0).hypot(dy.max(0.0)) <= RADIUS
}
