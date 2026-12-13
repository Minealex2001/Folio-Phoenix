//! Windows: WASAPI audio sessions. Every active capture endpoint has a session manager; a session in the
//! `AudioSessionStateActive` state has at least one running stream, so its process is capturing now.
//!
//! - Endpoints: `IMMDeviceEnumerator::EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)`
//!   <https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-enumaudioendpoints>
//! - Sessions: `IAudioSessionManager2::GetSessionEnumerator`
//!   <https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessionmanager2-getsessionenumerator>
//! - State ("active if the session has one or more streams that are running"):
//!   <https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol-getstate>
//! - `IsSystemSoundsSession` (S_OK = system sounds, S_FALSE = not):
//!   <https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol2-issystemsoundssession>
//! - `GetProcessId` (AUDCLNT_S_NO_SINGLE_PROCESS, a success code, gives the process that created the session):
//!   <https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol2-getprocessid>
//! - Executable: `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW`
//!   <https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew>

use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
    eCapture,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::core::Interface;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};

use super::{MicUser, exe_name};

pub fn mic_users() -> Result<Vec<MicUser>, String> {
    // SAFETY: COM is initialised for this call on this thread and released after every interface is dropped.
    unsafe {
        // RPC_E_CHANGED_MODE (the thread is already STA) is a failure we can live with: COM works, and it is not
        // ours to uninitialise. S_OK and S_FALSE both need a matching CoUninitialize.
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = sessions();
        if init.is_ok() {
            CoUninitialize();
        }
        result
    }
}

/// Every interface lives inside this function, so all are released before `CoUninitialize`.
unsafe fn sessions() -> Result<Vec<MicUser>, String> {
    let err = |what: &str, e: windows::core::Error| format!("{what}: {e}");
    let mut out = Vec::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| err("audio devices", e))?;
        let endpoints = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE).map_err(|e| err("capture endpoints", e))?;
        for i in 0..endpoints.GetCount().map_err(|e| err("capture endpoints", e))? {
            // A device that vanished between the count and here, or refuses a session manager, is skipped.
            let Ok(device) = endpoints.Item(i) else { continue };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(list) = manager.GetSessionEnumerator() else { continue };
            for j in 0..list.GetCount().unwrap_or(0) {
                let Ok(session) = list.GetSession(j) else { continue };
                if session.GetState().ok() != Some(AudioSessionStateActive) {
                    continue;
                }
                let Ok(session) = session.cast::<IAudioSessionControl2>() else { continue };
                if session.IsSystemSoundsSession() == S_OK {
                    continue;
                }
                let pid = session.GetProcessId().unwrap_or(0);
                let name = match session.GetDisplayName() {
                    Ok(p) if !p.is_null() => {
                        let s = p.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(p.0 as *const _));
                        // "@%SystemRoot%\...,-123" is an unresolved resource reference, not a name.
                        if s.starts_with('@') { String::new() } else { s }
                    }
                    _ => String::new(),
                };
                let exe = if pid == 0 { String::new() } else { process_exe(pid) };
                out.push(MicUser { pid, exe, name });
            }
        }
    }
    Ok(out)
}

/// The executable's name for a process id, or empty when the process cannot be opened (gone, or protected).
fn process_exe(pid: u32) -> String {
    // SAFETY: a handle we open and close here; the buffer and its length match.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return String::new();
        }
        exe_name(&String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
    }
}
