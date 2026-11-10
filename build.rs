//! Puts the Eza logo (assets/logo/eza.ico) into eza.exe, so it shows in Explorer, on the taskbar
//! and on every program `eza build` makes. Only on Windows; when the resource compiler that comes
//! with the toolchain can't be found, eza.exe is still built, just without its icon.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/logo/eza.ico");
    println!("cargo:rerun-if-changed=assets/logo/eza.rc");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = PathBuf::from("assets/logo/eza.rc");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let (made, ran) = if msvc {
        // the Windows SDK's rc.exe writes a .res, which link.exe takes as it is
        let made = out.join("eza-logo.res");
        let ran = Command::new("rc").args(["/nologo", "/fo"]).arg(&made).arg(&rc).status();
        (made, ran)
    } else {
        // MinGW's windres writes an object file the linker takes like any other
        let made = out.join("eza-logo.o");
        let windres = std::env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());
        let ran = Command::new(windres).args(["--include-dir", "assets/logo", "--input"]).arg(&rc).args(["--output-format=coff", "--output"]).arg(&made).status();
        (made, ran)
    };
    match ran {
        Ok(status) if status.success() => println!("cargo:rustc-link-arg-bins={}", made.display()),
        Ok(status) => println!("cargo:warning=eza.exe is built without its icon: the resource compiler stopped ({})", status),
        Err(e) => println!("cargo:warning=eza.exe is built without its icon: no resource compiler ({})", e),
    }
}
