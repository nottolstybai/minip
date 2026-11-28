//! Записать crates/app/assets/icon.ico из `brand::icon`: все размеры, которые
//! Windows берёт для Проводника, ярлыков, «Пуска» и панели задач.
//!
//! cargo run -p yminip-core --example make-icon   (на Linux/macOS)
//! cargo wrun -p yminip-core --example make-icon  (из WSL)

use image::ExtendedColorType;
use image::codecs::ico::{IcoEncoder, IcoFrame};

fn main() {
    let frames: Vec<IcoFrame> = [16, 20, 24, 32, 40, 48, 64, 128, 256]
        .into_iter()
        .map(|s| {
            IcoFrame::as_png(&yminip_core::brand::icon(s), s, s, ExtendedColorType::Rgba8)
                .expect("png")
        })
        .collect();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../app/assets/icon.ico");
    let file = std::fs::File::create(path).expect("icon.ico");
    IcoEncoder::new(file).encode_images(&frames).expect("ico");
    println!("{path}");
}
