fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // Windows reserves 1 MiB for the main thread, which builds and lays out
    // GPUI's element tree; debug builds of a board overflow it. Reserve the
    // 8 MiB that macOS and Linux give their main threads.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=castle=/STACK:{}", 8 * 1024 * 1024);
    }

    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/icon/castle.ico");

    if let Err(err) = embed_resource::compile("app.rc", embed_resource::NONE).manifest_required() {
        panic!("failed to embed Castle's Windows icon: {err}");
    }
}
