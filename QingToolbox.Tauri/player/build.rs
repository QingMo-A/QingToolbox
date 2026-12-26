fn main() {
    println!(
        "cargo:rustc-link-search=native={}/../../artifacts/qing-player/build/x64",
        env!("CARGO_MANIFEST_DIR")
    );
    println!("cargo:rustc-link-lib=dylib=libmpv-2");
    println!("cargo:rerun-if-changed=dist");
    println!("cargo:rerun-if-changed=icons/qing-player.ico");
    tauri_build::build()
}
