//! Puts the app icon into the Windows program.
fn main() {
    println!("cargo:rerun-if-changed=resources/sespstudio.rc");
    println!("cargo:rerun-if-changed=resources/sespstudio.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("resources/sespstudio.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("the app icon could not be added to the program");
    }
}
