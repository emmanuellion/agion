fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    println!("cargo:rustc-env=AGION_TARGET={target}");
    tauri_build::build()
}
