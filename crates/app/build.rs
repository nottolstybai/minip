//! Вшить иконку в .exe на Windows: её показывают Проводник, ярлыки и «Пуск».

fn main() {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    println!("cargo::rerun-if-changed=assets/yminip.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Из WSL это делает x86_64-w64-mingw32-windres из mingw-w64.
        embed_resource::compile("assets/yminip.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("иконка: не удалось вшить ресурс");
    }
}
