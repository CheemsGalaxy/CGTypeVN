fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let manifest_path = std::path::Path::new("cgtypevn.manifest")
            .canonicalize()
            .expect("failed to resolve cgtypevn.manifest");
        println!("cargo:rerun-if-changed=cgtypevn.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
    }
}
