fn main() {
    println!("cargo:rerun-if-changed=lang");
    println!("cargo:rerun-if-env-changed=KASSA_VERSION");
    // The interface test finds elements by their label; releases do not need this.
    if std::env::var("PROFILE").as_deref() == Ok("debug") {
        std::env::set_var("SLINT_EMIT_DEBUG_INFO", "1");
    }
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations("lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/app.slint", config).expect("ui/app.slint");

    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let version = std::env::var("KASSA_VERSION").unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").unwrap());
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "KassaSystem")
            .set("FileDescription", "KassaSystem")
            .set("ProductVersion", &version)
            .set("FileVersion", &version)
            .compile()
            .expect("Windows resources");
    }
}
