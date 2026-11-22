use std::{env, fs, path::PathBuf};
fn main() {
    let root = "vendor/soxr-0.1.3";
    println!("cargo:rerun-if-changed={root}");
    println!("cargo:rerun-if-changed=bridge.c");
    let windows = env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows";
    let dst = cmake::Config::new(root)
        .define("BUILD_SHARED_LIBS", if windows { "ON" } else { "OFF" })
        .define("BUILD_SHARED_RUNTIME", "OFF")
        .define("BUILD_TESTS", "OFF")
        .define("BUILD_EXAMPLES", "OFF")
        .define("WITH_OPENMP", "OFF")
        .define("WITH_LSR_BINDINGS", "OFF")
        .define("WITH_DEV_TRACE", "OFF")
        .profile("Release")
        .build();
    let mut bridge = cc::Build::new();
    bridge.include(format!("{root}/src")).file("bridge.c");
    if !windows {
        bridge.define("SOXR_STATIC", None);
    }
    bridge.compile("soul_soxr_bridge");
    println!(
        "cargo:rustc-link-search=native={}",
        dst.join("lib").display()
    );
    println!(
        "cargo:rustc-link-lib={}soxr",
        if windows { "dylib=" } else { "static=" }
    );
    if windows {
        // Cargo test executables live in deps; applications live one level up.
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        let profile_dir = out.ancestors().nth(3).expect("Cargo output layout");
        for dir in [profile_dir.to_path_buf(), profile_dir.join("deps")] {
            fs::create_dir_all(&dir).unwrap();
            fs::copy(dst.join("bin/soxr.dll"), dir.join("soxr.dll")).unwrap();
        }
    } else {
        println!("cargo:rustc-link-lib=m");
    }
}
