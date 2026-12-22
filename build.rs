// Embeds icon, manifest (PerMonitorV2, Windows 10/11) and version info with llvm-mingw windres,
// using the windres of the target architecture (ARM64 or x64).
fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/flashcal.ico");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if os != "windows" || env != "gnu" { panic!("FlashCal builds for the *-pc-windows-gnullvm targets only (got {arch}-{os}-{env})"); }
    let windres = match arch.as_str() {
        "x86_64" => "x86_64-w64-mingw32-windres",
        "aarch64" => "aarch64-w64-mingw32-windres",
        other => panic!("FlashCal builds for aarch64 and x86_64 only (got {other})"),
    };
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.res.o");
    let st = std::process::Command::new(windres)
        .args(["-I", "assets", "-O", "coff", "-i", "assets/app.rc", "-o"])
        .arg(&out)
        .status();
    match st {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", out.display()),
        failure => {
            let reason = match failure {
                Ok(status) => status.to_string(),
                Err(error) => error.to_string(),
            };
            let msg = format!("{windres} failed ({reason}): the icon, PerMonitorV2 manifest and version info would be missing. Check llvm-mingw on PATH and assets/app.rc.");
            if std::env::var("PROFILE").as_deref() == Ok("release") {
                panic!("{msg}");
            }
            println!("cargo:warning={msg}");
        }
    }
}
