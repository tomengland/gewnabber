fn main() {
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
