use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/menubar.m");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("unsupported macOS architecture: {other}"),
    };
    let minimum = env::var("MACOSX_DEPLOYMENT_TARGET")
        .unwrap_or_else(|_| if arch == "arm64" { "11.0" } else { "10.13" }.into());
    let status = Command::new("xcrun")
        .args([
            "clang",
            "-arch",
            arch,
            "-fobjc-arc",
            "-fblocks",
            "-Wall",
            "-Wextra",
            "-Werror",
        ])
        .arg(format!("-mmacosx-version-min={minimum}"))
        .args(["-c", "src/menubar.m", "-o"])
        .arg(out.join("menubar.o"))
        .status()
        .expect("macOS builds require Xcode Command Line Tools (xcode-select --install)");
    assert!(status.success(), "compiling the native menu bar failed");
    let status = Command::new("xcrun")
        .args(["ar", "crs"])
        .arg(out.join("libmamo_menubar.a"))
        .arg(out.join("menubar.o"))
        .status()
        .expect("could not run ar");
    assert!(status.success(), "archiving the native menu bar failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=mamo_menubar");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=objc");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
}
