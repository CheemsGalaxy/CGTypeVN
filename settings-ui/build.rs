fn main() {
    slint_build::compile("ui/settings.slint").expect("failed to compile slint settings ui");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let manifest_path = std::path::Path::new("cgtypevn-settings.manifest")
            .canonicalize()
            .expect("failed to resolve cgtypevn-settings.manifest");
        println!("cargo:rerun-if-changed=cgtypevn-settings.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
    }
}
