fn main() {
    // `mobile` = Android or iOS (the touch screen / egui overlay code paths)
    println!("cargo:rustc-check-cfg=cfg(mobile)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "android" || os == "ios" {
        println!("cargo:rustc-cfg=mobile");
    }
    built::write_built_file().expect("failed to acquire build-time information");
}
