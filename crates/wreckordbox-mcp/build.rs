//! ONNX Runtime's prebuilt macOS library (linked in for
//! `change_sound_measure`, through `wreckordbox-sound-model`) asks which OS
//! version it runs on through a helper in clang's runtime library, which
//! rustc's link line leaves out: name it.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo:rustc-link-arg=-fapple-link-rtlib");
    }
}
