use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=csrc/fbink_shim.c");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "linux" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let fbink_dir = manifest_dir.join("../../vendor/fbink");

    println!(
        "cargo:rerun-if-changed={}",
        fbink_dir.join("fbink.c").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        fbink_dir.join("fbink.h").display()
    );

    let mut build = cc::Build::new();
    build
        .opt_level(3)
        .file(fbink_dir.join("fbink.c"))
        .file(fbink_dir.join("cutef8/utf8.c"))
        .file(fbink_dir.join("cutef8/dfa.c"))
        .file(fbink_dir.join("qimagescale/qimagescale.c"))
        .file(fbink_dir.join("i2c-tools/lib/smbus.c"))
        .file(manifest_dir.join("csrc/fbink_shim.c"))
        .include(&fbink_dir)
        .include(fbink_dir.join("stb"))
        .include(fbink_dir.join("i2c-tools/include"))
        .define("FBINK_FOR_KOBO", None)
        .define("FBINK_MINIMAL", None)
        .define("FBINK_WITH_DRAW", None)
        .define("FBINK_WITH_IMAGE", None)
        .define("FBINK_VERSION", Some("\"eidolon-0.1\""))
        .define("_GNU_SOURCE", None)
        .flag_if_supported("-std=gnu11")
        .flag_if_supported("-Wno-unused-parameter")
        .flag_if_supported("-Wno-unused-function")
        .flag_if_supported("-Wno-sign-compare")
        .flag_if_supported("-Wno-missing-field-initializers")
        .flag_if_supported("-Wno-type-limits")
        .warnings(false)
        .compile("fbink_eidolon");

    println!("cargo:rustc-link-lib=m");
}
