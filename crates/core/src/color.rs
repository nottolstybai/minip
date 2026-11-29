//! Цветовые пространства: sRGB (0..1) ⇄ HSV/HSL. Без зависимостей от GUI.

/// Оттенок (0..360), насыщенность и яркость HSV.
pub fn hsv([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let s = if max > 0.0 { d / max } else { 0.0 };
    (hue(r, g, b, max, d), s, max)
}

/// Оттенок (0..360), насыщенность и светлота HSL.
pub fn hsl([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) / 2.0;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    (hue(r, g, b, max, d), s, l)
}

/// Из HSL в sRGB. Оттенок — в градусах, любой: приводится к 0..360.
pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// Смешать два цвета в HSL по короткой дуге оттенка: между дополнительными цветами
/// (жёлтый и синий) получается зелёный, а не серый, как при смешивании в RGB.
pub fn mix_hsl(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let (h1, s1, l1) = hsl(a);
    let (h2, s2, l2) = hsl(b);
    let dh = (h2 - h1 + 540.0).rem_euclid(360.0) - 180.0;
    hsl_to_rgb(h1 + dh * t, s1 + (s2 - s1) * t, l1 + (l2 - l1) * t)
}

/// Оттенок (0..360) по каналам, их максимуму `max` и размаху `d`.
fn hue(r: f32, g: f32, b: f32, max: f32, d: f32) -> f32 {
    if d == 0.0 {
        return 0.0;
    }
    let h = if max == r {
        (g - b) / d % 6.0
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0).rem_euclid(360.0)
}
