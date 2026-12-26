//! exeにアイコンと情報を付ける。
use std::process::Command;
fn main() {
    println!("cargo:rerun-if-changed=res");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap() + "/app.o";
    let ok = ["x86_64-w64-mingw32-windres", "windres"].iter().any(|w| Command::new(w).args(["-I", "res", "res/app.rc", "-O", "coff", "-o", &out]).status().is_ok_and(|s| s.success()));
    if ok {
        println!("cargo:rustc-link-arg-bins={out}");
    }
}
