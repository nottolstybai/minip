//! Вшить иконку в .exe на Windows: её показывают Проводник, ярлыки и «Пуск».

fn main() {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    println!("cargo::rerun-if-changed=assets/minip.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/minip.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("иконка: не удалось вшить ресурс");
    }
}
