use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(voxmeld_libav)");
    println!("cargo:rerun-if-changed=csrc/libav_shim.c");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let candidates = [
        manifest_dir
            .join("..")
            .join("sound2wem")
            .join("ffmpeg-master-latest-win64-gpl-shared")
            .join("include"),
        manifest_dir
            .join("..")
            .join("..")
            .join("sound2wem")
            .join("ffmpeg-master-latest-win64-gpl-shared")
            .join("include"),
    ];

    let include_dir = candidates.iter().find(|p| p.join("libavcodec").exists());
    let Some(include_dir) = include_dir else {
        println!("cargo:warning=FFmpeg headers not found; building without in-process libav");
        return;
    };

    cc::Build::new()
        .file("csrc/libav_shim.c")
        .include(include_dir)
        .warnings(false)
        .compile("voxmeld_libav");

    println!("cargo:rustc-cfg=voxmeld_libav");
}
