//! ONNX Runtime's prebuilt macOS library asks which OS version it runs on
//! through a helper in clang's runtime library, which rustc's link line
//! leaves out. Every binary that links the runtime (this crate's tests and
//! examples here; the `wreckordbox` CLI and `wreckordbox-mcp` in their own build scripts)
//! names it.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo:rustc-link-arg=-fapple-link-rtlib");
    }
}
