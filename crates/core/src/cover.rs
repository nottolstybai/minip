//! Обложка трека и цвета для интерфейса, взятые из неё.

use crate::{Error, Result};

/// Цвета из обложки (sRGB).
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    /// 1–3 ярких цвета для визуализатора, от самого заметного на обложке.
    /// Уже осветлены так, чтобы читаться на тёмном фоне.
    pub accents: Vec<[u8; 3]>,
    /// Очень тёмный оттенок обложки для фона панели.
    pub background: [u8; 3],
}

/// Обложка, раскодированная в RGBA, и её палитра.
#[derive(Debug, Clone)]
pub struct Cover {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub palette: Palette,
}

/// Скачать обложку и посчитать палитру. Блокирует: звать в фоне.
pub fn load(url: &str) -> Result<Cover> {
    let mut resp = crate::http::agent().get(url).call()?;
    if !resp.status().is_success() {
        return Err(Error::server(format!(
            "обложка: HTTP {}",
            resp.status().as_u16()
        )));
    }
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| Error::server(format!("обложка: {e}")))?
        .into_rgba8();
    let palette = palette(&img);
    Ok(Cover {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
        palette,
    })
}

/// Сколько корзин по оттенку: по 30°.
const HUE_BINS: usize = 12;

fn palette(rgba: &[u8]) -> Palette {
    // (вес, сумма цветов с весом) по корзинам оттенка. Вес — насыщенность × яркость,
    // так серые и тёмные пиксели почти не влияют на выбор.
    let mut bins = [(0.0f32, [0.0f32; 3]); HUE_BINS];
    let mut average = [0.0f32; 3];
    let mut samples = 0.0f32;
    // Каждый 7-й пиксель: для обложки 200×200 это ~5700 точек, хватает с запасом.
    for px in rgba.as_chunks::<4>().0.iter().step_by(7) {
        let rgb = [
            px[0] as f32 / 255.0,
            px[1] as f32 / 255.0,
            px[2] as f32 / 255.0,
        ];
        for (a, c) in average.iter_mut().zip(rgb) {
            *a += c;
        }
        samples += 1.0;
        let (h, s, v) = hsv(rgb);
        if s < 0.25 || v < 0.25 {
            continue;
        }
        let w = s * v;
        let bin = &mut bins[(h / 360.0 * HUE_BINS as f32) as usize % HUE_BINS];
        bin.0 += w;
        for (sum, c) in bin.1.iter_mut().zip(rgb) {
            *sum += c * w;
        }
    }
    let average = average.map(|c| c / samples.max(1.0));

    // До трёх самых весомых корзин, не соседних друг с другом и не меньше 10% от главной.
    let mut order: Vec<usize> = (0..HUE_BINS).filter(|&i| bins[i].0 > 0.0).collect();
    order.sort_by(|&a, &b| bins[b].0.total_cmp(&bins[a].0));
    let mut picked: Vec<usize> = Vec::with_capacity(3);
    for i in order {
        let near = |p: &usize| {
            let d = i.abs_diff(*p);
            d.min(HUE_BINS - d) <= 1
        };
        if picked.len() == 3
            || bins[i].0 < bins[picked.first().copied().unwrap_or(i)].0 * 0.1
            || picked.iter().any(near)
        {
            continue;
        }
        picked.push(i);
    }

    let accents: Vec<[u8; 3]> = if picked.is_empty() {
        // Обложка без ярких цветов: светлый оттенок её среднего цвета.
        vec![adjust(average, 0.0..=0.1, 0.78..=0.78)]
    } else {
        picked
            .iter()
            .map(|&i| adjust(bins[i].1.map(|c| c / bins[i].0), 0.55..=1.0, 0.6..=0.72))
            .collect()
    };
    // Фон берёт оттенок главного цвета, а не среднего: среднее у ярких обложек грязное.
    let base = picked
        .first()
        .map_or(average, |&i| bins[i].1.map(|c| c / bins[i].0));
    Palette {
        accents,
        background: adjust(base, 0.0..=0.3, 0.1..=0.1),
    }
}

/// Привести цвет к нужным насыщенности и светлоте (HSL), сохранив оттенок.
fn adjust(
    rgb: [f32; 3],
    s: std::ops::RangeInclusive<f32>,
    l: std::ops::RangeInclusive<f32>,
) -> [u8; 3] {
    let (h, sat, light) = hsl(rgb);
    hsl_to_rgb(
        h,
        sat.clamp(*s.start(), *s.end()),
        light.clamp(*l.start(), *l.end()),
    )
    .map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn hsv([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let s = if max > 0.0 { d / max } else { 0.0 };
    (hue(r, g, b, max, d), s, max)
}

fn hsl([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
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

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn image(pixels: &[[u8; 3]]) -> Vec<u8> {
        pixels
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect()
    }

    fn hue_of(c: [u8; 3]) -> f32 {
        hsv(c.map(|x| x as f32 / 255.0)).0
    }

    #[test]
    fn picks_main_hues_and_keeps_them_readable() {
        // 60% красного, 30% синего, 10% тёмно-серого.
        let mut px = vec![[200, 30, 30]; 600];
        px.extend(vec![[30, 40, 190]; 300]);
        px.extend(vec![[40, 40, 40]; 100]);
        let p = palette(&image(&px));
        assert_eq!(p.accents.len(), 2, "{p:?}");
        assert!(
            hue_of(p.accents[0]) < 15.0 || hue_of(p.accents[0]) > 345.0,
            "первый красный: {p:?}"
        );
        assert!(
            (220.0..=250.0).contains(&hue_of(p.accents[1])),
            "второй синий: {p:?}"
        );
        // Акценты светлые, фон тёмный.
        for a in &p.accents {
            assert!(hsl(a.map(|x| x as f32 / 255.0)).2 >= 0.59, "{a:?}");
        }
        assert!(p.background.iter().all(|&c| c < 50), "{:?}", p.background);
    }

    #[test]
    fn grey_cover_gets_one_neutral_accent() {
        let p = palette(&image(&vec![[90, 90, 95]; 500]));
        assert_eq!(p.accents.len(), 1);
        let (_, s, l) = hsl(p.accents[0].map(|x| x as f32 / 255.0));
        assert!(s <= 0.11 && l > 0.7, "{p:?}");
    }
}
