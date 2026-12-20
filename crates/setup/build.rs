//! Windows only: folio-setup.exe's icon and version information, as a resource script compiled with
//! embed-resource (rc.exe from the Windows SDK, or llvm-rc), like crates/app/build.rs does for folio.exe.
//!
//! - Icon resource 1 = `assets/icon/folio.svg` as `.ico` (tools/folio-icons): Explorer shows it, and GPUI loads
//!   icon 1 for the window's taskbar button.
//! - VERSIONINFO with the edition's name (crates/update/src/channel.rs): <https://learn.microsoft.com/en-us/windows/win32/menurc/versioninfo-resource>.
//! - No manifest of its own: gpui already embeds one (`gpui-0.3.0/resources/windows/gpui.manifest.xml`, resource 1)
//!   that asks to run `asInvoker` (never elevated: everything is per user) and is per-monitor DPI aware. A second
//!   RT_MANIFEST 1 would clash. Without `asInvoker` Windows' «installer detection» could elevate a program called
//!   «setup» (it only applies to 32-bit programs; this one is 64-bit):
//!   <https://learn.microsoft.com/en-us/windows/security/application-security/application-control/user-account-control/how-it-works#installer-detection-technology>.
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
    let text = std::env::var("FOLIO_VERSION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| pkg.clone());
    let n = numeric(&pkg);
    let nightly =
        std::env::var("FOLIO_CHANNEL").is_ok_and(|c| c.trim().eq_ignore_ascii_case("nightly"));
    let product = if nightly { "Folio Nightly" } else { "Folio" };
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEFLAGSMASK 0x3F
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "0C0A04B0"
    BEGIN
      VALUE "CompanyName", "Alejandro Sánchez Pinto"
      VALUE "FileDescription", "{product} Setup"
      VALUE "FileVersion", "{text}"
      VALUE "InternalName", "folio-setup"
      VALUE "LegalCopyright", "© Alejandro Sánchez Pinto. Todos los derechos reservados."
      VALUE "OriginalFilename", "folio-setup.exe"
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
    );
    let rc_path = out.join("folio-setup.rc");
    std::fs::write(&rc_path, rc).unwrap();
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}

/// `0.1.0-nightly.2026…` → [0, 1, 0].
fn numeric(v: &str) -> [u16; 3] {
    let core = v.split(['-', '+']).next().unwrap_or("0");
    let mut out = [0u16; 3];
    for (i, p) in core.split('.').take(3).enumerate() {
        out[i] = p.parse().unwrap_or(0);
    }
    out
}
