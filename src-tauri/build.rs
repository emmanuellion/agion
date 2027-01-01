fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    println!("cargo:rustc-env=AGION_TARGET={target}");
    let mut attributes = tauri_build::Attributes::new();
    if std::env::var_os("CARGO_FEATURE_SERVER").is_some() {
        // Neither the window's permissions nor what its installers carry.
        // `generate_context!` reads the same variable, when the crate compiles.
        let config = r#"{"bundle":{"externalBin":[],"resources":[]},"app":{"security":{"capabilities":[]}}}"#;
        std::env::set_var("TAURI_CONFIG", config);
        println!("cargo:rustc-env=TAURI_CONFIG={config}");
        attributes = attributes.capabilities_path_pattern("./server/none/*.json");
    }
    tauri_build::try_build(attributes).expect("tauri-build");
}
