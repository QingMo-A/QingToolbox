fn main() {
    println!(
        "cargo:rustc-link-search=native={}/../../artifacts/qing-player/build/x64",
        env!("CARGO_MANIFEST_DIR")
    );
    println!("cargo:rustc-link-lib=dylib=libmpv-2");
    println!("cargo:rerun-if-changed=dist");
    println!("cargo:rerun-if-changed=icons/qing-player.ico");
    // Layered child windows require Windows 8+ compatibility in the process manifest.
    println!("cargo:rerun-if-changed=app.manifest");
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows)).unwrap()
}
