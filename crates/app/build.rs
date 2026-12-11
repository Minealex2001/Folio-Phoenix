//! Windows only: folio.exe's icon and version information, as a resource script compiled with
//! embed-resource (rc.exe from the Windows SDK, or llvm-rc).
//!
//! - Icon resource 1 = `assets/icon/folio.svg` as `.ico` (tools/folio-icons). Explorer shows an
//!   executable's first icon group, and GPUI loads icon 1 for its windows' title bar and taskbar button
//!   (`gpui_platform_windows`, `load_icon`: `LoadImageW(module, 1, IMAGE_ICON, …)`).
//! - VERSIONINFO: the numeric version from the workspace `Cargo.toml` (`CARGO_PKG_VERSION`), the full
//!   version text from `FOLIO_VERSION` when the release workflow sets it (nightlies), and the product name of
//!   the edition (crates/update/src/channel.rs). Resource syntax:
//!   <https://learn.microsoft.com/en-us/windows/win32/menurc/versioninfo-resource> and
//!   <https://learn.microsoft.com/en-us/windows/win32/menurc/icon-resource>.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=FOLIO_CHANNEL");
    println!("cargo:rerun-if-env-changed=FOLIO_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = out.join("folio.ico");
    std::fs::write(&ico, folio_icons::ico().expect("render the app icon")).unwrap();

    let pkg = std::env::var("CARGO_PKG_VERSION").unwrap();
    let text = std::env::var("FOLIO_VERSION").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| pkg.clone());
    let n = numeric(&pkg);
    let debug = std::env::var("PROFILE").as_deref() == Ok("debug");
    let nightly = std::env::var("FOLIO_CHANNEL").is_ok_and(|c| c.trim().eq_ignore_ascii_case("nightly"));
    // The same names as folio_update::channel (Main / Nightly / Dev).
    let product = if debug {
        "Folio (desarrollo)"
    } else if nightly {
        "Folio Nightly"
    } else {
        "Folio"
    };
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEFLAGSMASK 0x3F
FILEFLAGS {flags}
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "0C0A04B0"
    BEGIN
      VALUE "CompanyName", "Alejandro Sánchez Pinto"
      VALUE "FileDescription", "{product}"
      VALUE "FileVersion", "{text}"
      VALUE "InternalName", "folio"
      VALUE "LegalCopyright", "© Alejandro Sánchez Pinto. Todos los derechos reservados."
      VALUE "OriginalFilename", "folio.exe"
      VALUE "ProductName", "{product}"
      VALUE "ProductVersion", "{text}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0C0A, 1200
  END
END
"#,
        ico = ico.display().to_string().replace('\\', "\\\\"),
        a = n[0],
        b = n[1],
        c = n[2],
        flags = if debug { "0x1" } else { "0x0" },
    );
    let rc_path = out.join("folio.rc");
    std::fs::write(&rc_path, rc).unwrap();
    embed_resource::compile(&rc_path, embed_resource::NONE).manifest_optional().unwrap();
}

/// `major.minor.patch` as numbers (a pre-release or build suffix is dropped; missing parts are 0).
fn numeric(v: &str) -> [u16; 3] {
    let core = v.split(['-', '+']).next().unwrap_or("");
    let mut n = [0u16; 3];
    for (i, p) in core.split('.').take(3).enumerate() {
        n[i] = p.parse().unwrap_or(0);
    }
    n
}
