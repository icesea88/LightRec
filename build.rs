use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=lightrec.ico");
    println!("cargo:rerun-if-changed=recording.ico");
    println!("cargo:rerun-if-changed=lightrec.rc");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("lightrec.res");
    let ok = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        Command::new("rc.exe")
            .arg("/nologo")
            .arg("/fo")
            .arg(&path)
            .arg("lightrec.rc")
            .status()
    } else {
        Command::new("x86_64-w64-mingw32-windres")
            .args(["--preprocessor", "cpp", "-O", "coff", "lightrec.rc"])
            .arg(&path)
            .status()
    };
    if ok.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-link-arg={}", path.display())
    }
}
