//! Обложка трека и цвета для интерфейса, взятые из неё.

use crate::color::{hsl, hsl_to_rgb, hsv};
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
/// Берём каждый такой пиксель: у обложки 200×200 это ~5700 точек, хватает с запасом.
const PIXEL_STEP: usize = 7;
const MAX_ACCENTS: usize = 3;

/// Контраст акцента с фоном по WCAG. Светлота HSL не равна видимой яркости: при одной
/// и той же светлоте синий тонет в тёмном фоне (2,7:1), а жёлтый слепит (15:1).
const CONTRAST: std::ops::RangeInclusive<f32> = 6.0..=12.5;

/// Пиксели одного оттенка: сумма весов и сумма цветов с весом.
#[derive(Clone, Copy, Default)]
struct Bin {
    weight: f32,
    sum: [f32; 3],
}

impl Bin {
    /// Средний цвет корзины с учётом весов.
    fn color(&self) -> [f32; 3] {
        self.sum.map(|c| c / self.weight)
    }
}

fn palette(rgba: &[u8]) -> Palette {
    let (bins, average) = hue_bins(rgba);
    let picked = main_hues(&bins);
    // Фон берёт оттенок главного цвета, а не среднего: среднее у ярких обложек грязное.
    let base = picked.first().map_or(average, |&i| bins[i].color());
    let background = adjust(base, 0.0..=0.3, 0.1..=0.1);
    let accents: Vec<[u8; 3]> = if picked.is_empty() {
        // Обложка без ярких цветов: светлый оттенок её среднего цвета.
        vec![adjust(average, 0.0..=0.1, 0.78..=0.78)]
    } else {
        picked
            .iter()
            .map(|&i| adjust(bins[i].color(), 0.55..=1.0, 0.6..=0.72))
            .collect()
    };
    let accents = accents
        .into_iter()
        .map(|a| readable(a, background))
        .collect();
    Palette {
        accents,
        background,
    }
}

/// Корзины по оттенку и средний цвет обложки. Вес пикселя — насыщенность × яркость:
/// так серые и тёмные пиксели почти не влияют на выбор.
fn hue_bins(rgba: &[u8]) -> ([Bin; HUE_BINS], [f32; 3]) {
    let mut bins = [Bin::default(); HUE_BINS];
    let mut average = [0.0f32; 3];
    let mut samples = 0.0f32;
    for px in rgba.as_chunks::<4>().0.iter().step_by(PIXEL_STEP) {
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
        bin.weight += w;
        for (sum, c) in bin.sum.iter_mut().zip(rgb) {
            *sum += c * w;
        }
    }
    (bins, average.map(|c| c / samples.max(1.0)))
}

/// До [`MAX_ACCENTS`] самых весомых корзин, не соседних друг с другом и не меньше 10%
/// от главной; от главной к менее заметным.
fn main_hues(bins: &[Bin; HUE_BINS]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..HUE_BINS).filter(|&i| bins[i].weight > 0.0).collect();
    order.sort_by(|&a, &b| bins[b].weight.total_cmp(&bins[a].weight));
    let mut picked: Vec<usize> = Vec::with_capacity(MAX_ACCENTS);
    for i in order {
        let near = |p: &usize| {
            let d = i.abs_diff(*p);
            d.min(HUE_BINS - d) <= 1
        };
        if picked.len() == MAX_ACCENTS
            || bins[i].weight < bins[picked.first().copied().unwrap_or(i)].weight * 0.1
            || picked.iter().any(near)
        {
            continue;
        }
        picked.push(i);
    }
    picked
}

/// Двигать светлоту акцента, пока контраст с фоном не попадёт в [`CONTRAST`].
/// Оттенок и насыщенность не меняются.
fn readable(accent: [u8; 3], background: [u8; 3]) -> [u8; 3] {
    let bg = luminance(background);
    let (h, s, mut l) = hsl(accent.map(|c| c as f32 / 255.0));
    let mut out = accent;
    for _ in 0..50 {
        let ratio = contrast(luminance(out), bg);
        if ratio < *CONTRAST.start() && l < 0.98 {
            l += 0.02;
        } else if ratio > *CONTRAST.end() && l > 0.3 {
            l -= 0.02;
        } else {
            break;
        }
        out = to_bytes(hsl_to_rgb(h, s, l));
    }
    out
}

/// Относительная яркость по WCAG 2.
fn luminance(c: [u8; 3]) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Привести цвет к нужным насыщенности и светлоте (HSL), сохранив оттенок.
fn adjust(
    rgb: [f32; 3],
    s: std::ops::RangeInclusive<f32>,
    l: std::ops::RangeInclusive<f32>,
) -> [u8; 3] {
    let (h, sat, light) = hsl(rgb);
    to_bytes(hsl_to_rgb(
        h,
        sat.clamp(*s.start(), *s.end()),
        light.clamp(*l.start(), *l.end()),
    ))
}

/// Цвет 0..1 в байты 0..255.
fn to_bytes(rgb: [f32; 3]) -> [u8; 3] {
    rgb.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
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
        assert!(p.background.iter().all(|&c| c < 50), "{:?}", p.background);
    }

    #[test]
    fn accents_are_readable_on_any_hue() {
        // Чистые цвета: у них светлота одна, а видимая яркость отличается в разы.
        for c in [
            [255, 0, 0],
            [255, 255, 0],
            [0, 255, 0],
            [0, 255, 255],
            [0, 0, 255],
            [255, 0, 255],
        ] {
            let p = palette(&image(&vec![c; 100]));
            let ratio = contrast(luminance(p.accents[0]), luminance(p.background));
            assert!(CONTRAST.contains(&ratio), "{c:?} → {p:?}: {ratio:.2}");
        }
    }

    #[test]
    fn grey_cover_gets_one_neutral_accent() {
        let p = palette(&image(&vec![[90, 90, 95]; 500]));
        assert_eq!(p.accents.len(), 1);
        let (_, s, _) = hsl(p.accents[0].map(|x| x as f32 / 255.0));
        assert!(s <= 0.11, "{p:?}");
    }
}
