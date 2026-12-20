//! The real Windows, per user and without administrator rights. Every call below is documented on
//! learn.microsoft.com; the page is named next to each one.
//!
//! «Solo compila» here (no Windows machine in this environment): the release workflow installs and uninstalls with
//! it for real.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW,
    RegDeleteKeyW, RegDeleteTreeW, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW,
};

use super::{Exit, RegValue, RegValues, Shortcut, System};

/// `CREATE_NO_WINDOW`: <https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags>.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Windows;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// A folder of `SHGetKnownFolderPath`:
/// <https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath>.
fn known_folder(id: &windows_sys::core::GUID) -> Result<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) };
    if hr < 0 || p.is_null() {
        if !p.is_null() {
            unsafe { CoTaskMemFree(p.cast()) };
        }
        bail!("SHGetKnownFolderPath failed: 0x{:08x}", hr as u32);
    }
    let len = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
    let s = OsString::from_wide(unsafe { std::slice::from_raw_parts(p, len) });
    unsafe { CoTaskMemFree(p.cast()) };
    Ok(PathBuf::from(s))
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

/// `RegOpenKeyExW`: <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regopenkeyexw>.
fn open(key: &str, access: u32) -> Option<Key> {
    let k = wide(key);
    let mut h: HKEY = std::ptr::null_mut();
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, access, &mut h) };
    (r == ERROR_SUCCESS).then_some(Key(h))
}

impl System for Windows {
    fn local_app_data(&self) -> Result<PathBuf> {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)
    }
    fn start_menu_programs(&self) -> Result<PathBuf> {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Programs)
    }
    fn desktop(&self) -> Result<PathBuf> {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop)
    }
    fn temp_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }

    /// `GetDiskFreeSpaceExW` (bytes available to this user):
    /// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw>.
    fn free_space(&self, path: &Path) -> Option<u64> {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let p = wide_path(super::existing_ancestor(path)?);
        let mut avail = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                p.as_ptr(),
                &mut avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(avail)
    }

    /// All the values of a key with `RegEnumValueW`:
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regenumvaluew>.
    fn reg_read(&self, key: &str) -> Option<RegValues> {
        let k = open(key, KEY_READ)?;
        let mut out = RegValues::new();
        let mut name = vec![0u16; 16_384];
        let mut data = vec![0u8; 64 * 1024];
        for i in 0.. {
            let mut nlen = name.len() as u32;
            let mut dlen = data.len() as u32;
            let mut kind = 0u32;
            let r = unsafe {
                RegEnumValueW(
                    k.0,
                    i,
                    name.as_mut_ptr(),
                    &mut nlen,
                    std::ptr::null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut dlen,
                )
            };
            if r != ERROR_SUCCESS {
                break;
            }
            let n = String::from_utf16_lossy(&name[..nlen as usize]);
            let bytes = &data[..dlen as usize];
            let v = match kind {
                REG_SZ | REG_EXPAND_SZ => {
                    let w: Vec<u16> = bytes
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    RegValue::Str(from_wide(&w))
                }
                REG_DWORD if bytes.len() >= 4 => {
                    RegValue::Dword(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                }
                _ => continue,
            };
            out.insert(n, v);
        }
        Some(out)
    }

    /// `RegCreateKeyExW` + `RegSetValueExW`:
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regcreatekeyexw>,
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regsetvalueexw>.
    fn reg_write(&self, key: &str, values: &RegValues) -> Result<()> {
        let k = wide(key);
        let mut h: HKEY = std::ptr::null_mut();
        let r = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                k.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut h,
                std::ptr::null_mut(),
            )
        };
        if r != ERROR_SUCCESS {
            bail!("RegCreateKeyExW: error {r}");
        }
        let h = Key(h);
        for (name, v) in values {
            let n = wide(name);
            let r = match v {
                RegValue::Str(s) => {
                    let d = wide(s);
                    unsafe {
                        RegSetValueExW(
                            h.0,
                            n.as_ptr(),
                            0,
                            REG_SZ,
                            d.as_ptr().cast(),
                            (d.len() * 2) as u32,
                        )
                    }
                }
                RegValue::Dword(x) => {
                    let d = x.to_le_bytes();
                    unsafe { RegSetValueExW(h.0, n.as_ptr(), 0, REG_DWORD, d.as_ptr(), 4) }
                }
            };
            if r != ERROR_SUCCESS {
                bail!("RegSetValueExW {name}: error {r}");
            }
        }
        Ok(())
    }

    /// `RegDeleteTreeW` (the subkeys and values) and then the key itself with `RegDeleteKeyW`:
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regdeletetreew>.
    fn reg_delete_tree(&self, key: &str) -> Result<()> {
        let k = wide(key);
        let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            bail!("RegDeleteTreeW: error {r}");
        }
        let r = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, k.as_ptr()) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            bail!("RegDeleteKeyW: error {r}");
        }
        Ok(())
    }

    /// <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regdeletekeyvaluew>.
    fn reg_delete_value(&self, key: &str, name: &str) -> Result<()> {
        let (k, n) = (wide(key), wide(name));
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr()) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            bail!("RegDeleteKeyValueW: error {r}");
        }
        Ok(())
    }

    /// `RegQueryInfoKeyW` counts subkeys and values:
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regqueryinfokeyw>.
    fn reg_delete_if_empty(&self, key: &str) -> Result<()> {
        let Some(k) = open(key, KEY_QUERY_VALUE | KEY_READ) else {
            return Ok(());
        };
        let (mut subkeys, mut values) = (0u32, 0u32);
        let r = unsafe {
            RegQueryInfoKeyW(
                k.0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
                &mut subkeys,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut values,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        drop(k);
        if r == ERROR_SUCCESS && subkeys == 0 && values == 0 {
            let w = wide(key);
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, w.as_ptr()) };
        }
        Ok(())
    }

    /// A `.lnk` with the Shell's `IShellLinkW`, saved through `IPersistFile`:
    /// <https://learn.microsoft.com/en-us/windows/win32/shell/links#creating-a-shortcut-and-a-folder-shortcut-to-a-file>.
    fn create_shortcut(&self, lnk: &Path, s: &Shortcut) -> Result<()> {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{HSTRING, Interface};
        if let Some(p) = lnk.parent() {
            std::fs::create_dir_all(p)?;
        }
        // Its own thread: COM is initialised there and nowhere else (GPUI owns the interface thread).
        let (lnk, s) = (lnk.to_path_buf(), s.clone());
        std::thread::spawn(move || -> Result<()> {
            unsafe {
                let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let r = (|| -> windows::core::Result<()> {
                    let link: IShellLinkW =
                        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                    link.SetPath(&HSTRING::from(s.target.as_os_str()))?;
                    link.SetWorkingDirectory(&HSTRING::from(s.working_dir.as_os_str()))?;
                    link.SetDescription(&HSTRING::from(s.description.as_str()))?;
                    link.SetIconLocation(&HSTRING::from(s.icon.as_os_str()), 0)?;
                    let file: IPersistFile = link.cast()?;
                    file.Save(&HSTRING::from(lnk.as_os_str()), true)?;
                    Ok(())
                })();
                if init.is_ok() {
                    CoUninitialize();
                }
                r.map_err(|e| anyhow!("shortcut {}: {e}", lnk.display()))
            }
        })
        .join()
        .map_err(|_| anyhow!("shortcut thread panicked"))?
    }

    /// `SHChangeNotify(SHCNE_ASSOCCHANGED)`: Explorer reloads associations and icons.
    /// <https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shchangenotify>.
    fn notify_shell(&self) {
        use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
    }

    /// Toolhelp32 for the processes, `QueryFullProcessImageNameW` for each one's executable:
    /// <https://learn.microsoft.com/en-us/windows/win32/toolhelp/taking-a-snapshot-and-viewing-processes>,
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew>.
    fn processes_in(&self, dir: &Path) -> Vec<u32> {
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        };
        let prefix =
            format!("{}\\", dir.display().to_string().trim_end_matches('\\')).to_lowercase();
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e);
            while ok != 0 {
                let pid = e.th32ProcessID;
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !h.is_null() {
                    let mut buf = vec![0u16; 32_768];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
                        if path.starts_with(&prefix) {
                            out.push(pid);
                        }
                    }
                    CloseHandle(h);
                }
                ok = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    fn run_wait(&self, exe: &Path, args: &[&str], timeout: Duration) -> Result<Exit> {
        let mut child = Command::new(exe)
            .args(args)
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let start = Instant::now();
        loop {
            if let Some(st) = child.try_wait()? {
                return Ok(Exit::Code(st.code().unwrap_or(-1)));
            }
            if start.elapsed() >= timeout {
                return Ok(Exit::TimedOut);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn spawn(&self, exe: &Path, args: &[&str]) -> Result<()> {
        Command::new(exe)
            .args(args)
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .spawn()?;
        Ok(())
    }

    fn open_folder(&self, dir: &Path) -> Result<()> {
        Command::new("explorer.exe").arg(dir).spawn()?;
        Ok(())
    }

    /// A hidden `cmd.exe` waits a few seconds (this process has exited by then), deletes the file and then the
    /// folder if it is empty (`rmdir` without `/s` never deletes anything else).
    fn delete_after_exit(&self, file: &Path, then_dir: Option<&Path>) -> Result<()> {
        let mut line = format!(
            "/d /c ping -n 4 127.0.0.1 >nul & del /f /q \"{}\"",
            file.display()
        );
        if let Some(d) = then_dir {
            line.push_str(&format!(" & rmdir \"{}\"", d.display()));
        }
        let sys = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        Command::new(sys.join("System32").join("cmd.exe"))
            .raw_arg(line)
            .current_dir(std::env::temp_dir())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        Ok(())
    }

    /// «Efectos de animación» off in Windows' settings → «Reducir movimiento»:
    /// `SPI_GETCLIENTAREAANIMATION`, <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow>.
    fn reduce_motion(&self) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut on: i32 = 1;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut on as *mut i32).cast(),
                0,
            )
        };
        ok != 0 && on == 0
    }
}
