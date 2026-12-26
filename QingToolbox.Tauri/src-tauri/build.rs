fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=native");
        cc::Build::new().cpp(true).file("native/desktop.cpp").flag_if_supported("/std:c++17").compile("desktop_avc");
        println!("cargo:rustc-link-lib=d3d11");
        println!("cargo:rustc-link-lib=dxgi");
    }
    tauri_build::build()
}
