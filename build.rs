fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/finder/progress.m")
            .file("src/macos.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("finder_progress");
        println!("cargo:rustc-link-lib=framework=AppKit");
    }
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=frontend/dist");
    println!("cargo:rerun-if-changed=Cargo.lock");
    let built_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("시스템 시각을 확인해 주세요.")
        .as_secs();
    println!("cargo:rustc-env=ZIPLIT_BUILT_AT={built_at}");
    println!("cargo:rerun-if-changed=package/ziplit.manifest");
    println!("cargo:rerun-if-changed=package/Assets/ZipLit.ico");
    let windows = tauri_build::WindowsAttributes::new()
        .window_icon_path("package/Assets/ZipLit.ico")
        .app_manifest(include_str!("package/ziplit.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("ZipLit의 Windows 리소스를 만들 수 없어요.");
}
