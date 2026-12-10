//! sherpa-onnx's DLL is loaded only when speakers are separated, so a worker without it next to it still
//! records and transcribes (see `diar::available`).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:sherpa-onnx-c-api.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}