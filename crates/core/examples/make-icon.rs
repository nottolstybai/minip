//! Записать иконки приложения из `brand::icon`:
//! - crates/ui/assets/icon.ico — все размеры, которые Windows берёт для Проводника,
//!   ярлыков, «Пуска» и панели задач;
//! - crates/ui/assets/icon.icns — для minip.app на macOS (scripts/macos-app.sh);
//! - docs/icon.png — для README.
//!
//! cargo run -p minip-core --example make-icon

use std::io::Cursor;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};

const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/assets");
const DOCS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs");
const ICO_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn main() {
    let frames: Vec<IcoFrame> = ICO_SIZES
        .into_iter()
        .map(|s| {
            IcoFrame::as_png(&minip_core::brand::icon(s), s, s, ExtendedColorType::Rgba8)
                .expect("png")
        })
        .collect();
    let ico = format!("{ASSETS}/icon.ico");
    let file = std::fs::File::create(&ico).expect("icon.ico");
    IcoEncoder::new(file).encode_images(&frames).expect("ico");
    println!("{ico}");

    let icns = format!("{ASSETS}/icon.icns");
    std::fs::write(&icns, icns_file()).expect("icon.icns");
    println!("{icns}");

    let readme = format!("{DOCS}/icon.png");
    std::fs::write(&readme, png(&minip_core::brand::icon(128), 128)).expect("icon.png");
    println!("{readme}");
}

/// Файл .icns: заголовок и PNG всех размеров, которые берут Finder, Dock и «Сейчас
/// играет». Тип записи говорит размер: `ic11` — 16 точек на Retina (32 пикселя) и т. д.
fn icns_file() -> Vec<u8> {
    let entries = [
        (b"icp4", 16),
        (b"icp5", 32),
        (b"ic11", 32),
        (b"ic12", 64),
        (b"ic07", 128),
        (b"ic13", 256),
        (b"ic08", 256),
        (b"ic14", 512),
        (b"ic09", 512),
        (b"ic10", 1024),
    ];
    let mut body = Vec::new();
    for (kind, size) in entries {
        let png = png(&mac_icon(size), size);
        body.extend_from_slice(kind);
        body.extend_from_slice(&(png.len() as u32 + 8).to_be_bytes());
        body.extend_from_slice(&png);
    }
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// Иконка по сетке macOS: квадрат занимает 824 из 1024 точек по центру, иначе в Dock
/// и Finder она крупнее соседних.
fn mac_icon(size: u32) -> Vec<u8> {
    let inner = (size * 824).div_ceil(1024);
    let at = (size - inner) / 2;
    let src = minip_core::brand::icon(inner);
    let mut out = vec![0; (size * size * 4) as usize];
    for y in 0..inner {
        let from = (y * inner * 4) as usize;
        let to = (((y + at) * size + at) * 4) as usize;
        let len = (inner * 4) as usize;
        out[to..to + len].copy_from_slice(&src[from..from + len]);
    }
    out
}

fn png(rgba: &[u8], size: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    PngEncoder::new(&mut out)
        .write_image(rgba, size, size, ExtendedColorType::Rgba8)
        .expect("png");
    out.into_inner()
}
