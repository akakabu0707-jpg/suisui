//! exeにアイコンと情報を付ける。
//! Windowsで作るときは、先に作ってある res/app.res をそのまま使うので、余分な道具はいらない。
//! app.rc や icon.ico を変えたら、res/make.sh で app.res を作り直す。
use std::process::Command;
fn main() {
    println!("cargo:rerun-if-changed=res");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins={}", std::env::current_dir().unwrap().join("res").join("app.res").display());
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap() + "/app.o";
    let ok = ["x86_64-w64-mingw32-windres", "windres"].iter().any(|w| Command::new(w).args(["-c", "65001", "-I", "res", "res/app.rc", "-O", "coff", "-o", &out]).status().is_ok_and(|s| s.success()));
    if ok {
        println!("cargo:rustc-link-arg-bins={out}");
    }
}
