fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=packaging/status_item.m");
        cc::Build::new()
            .file("packaging/status_item.m")
            .flag("-fobjc-arc")
            .compile("gewnabber_status");
        println!("cargo:rustc-link-lib=framework=AppKit");
    }
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=packaging/gewnabber.ico");
        winresource::WindowsResource::new()
            .set_icon("packaging/gewnabber.ico")
            .compile()
            .expect("embed the application icon");
    }
    if std::env::var("TARGET").is_ok_and(|target| target.ends_with("windows-msvc")) {
        let manifest =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/windows.manifest");
        println!("cargo:rerun-if-changed=packaging/windows.manifest");
        println!("cargo:rustc-link-arg-bin=gewnabber=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=gewnabber=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
