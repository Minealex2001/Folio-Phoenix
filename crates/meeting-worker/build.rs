//! Windows: sherpa-onnx's DLL is loaded only when speakers are separated, so a worker without it next to it
//! still records and transcribes (see `diar::available`).
//! Linux: sherpa-onnx is linked as shared libraries (Cargo.toml says why), looked up next to the worker.
//! sherpa-onnx-sys asks for the same run path, but a dependency's `rustc-link-arg` does not reach this binary.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:sherpa-onnx-c-api.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
}
