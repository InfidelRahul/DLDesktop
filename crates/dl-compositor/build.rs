// SPDX-License-Identifier: MIT OR Apache-2.0
use std::env;

fn main() {
    println!("cargo:rerun-if-env-changed=DL_XKBCOMMON_LIB_DIR");
    if let Ok(dir) = env::var("DL_XKBCOMMON_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    }
}
