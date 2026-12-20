fn main() {
    tauri_build::build();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target_dir = out.ancestors().nth(3).unwrap().to_path_buf();
    let src = std::path::Path::new("../vendor/libmpv-2.dll");
    let dst = target_dir.join("libmpv-2.dll");
    if src.exists() && !dst.exists() {
        std::fs::copy(src, &dst).expect("copy libmpv-2.dll");
    }
    println!("cargo:rerun-if-changed=../vendor/libmpv-2.dll");
}
