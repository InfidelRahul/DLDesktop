use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=DL_XKBCOMMON_LIB_DIR");
    if let Ok(dir) = env::var("DL_XKBCOMMON_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
        return;
    }
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" {
        if let Ok(manifest) = env::var("CARGO_MANIFEST_DIR") {
            let candidate = PathBuf::from(manifest).join("../../target/android-deps/lib");
            if candidate.join("libxkbcommon.a").is_file() {
                println!("cargo:rustc-link-search=native={}", candidate.display());
            }
        }
    }
}
