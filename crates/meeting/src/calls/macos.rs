//! macOS: Core Audio's process objects (macOS 14 and later). The system object lists one object per client process
//! of the audio server; each says its pid, its bundle id and whether it is running input right now.
//!
//! - `kAudioHardwarePropertyProcessObjectList`: "An array of AudioObjectIDs that represent the Process objects for
//!   all client processes currently connected to the system."
//!   <https://developer.apple.com/documentation/coreaudio/kaudiohardwarepropertyprocessobjectlist>
//! - `kAudioProcessPropertyPID` (pid_t), `kAudioProcessPropertyBundleID` (a CFString "the caller is responsible for
//!   releasing"), `kAudioProcessPropertyIsRunningInput` (UInt32: 1 when "the process is running IO and there is at
//!   least one active input stream"):
//!   <https://developer.apple.com/documentation/coreaudio/kaudioprocesspropertyisrunninginput>
//!   The quoted semantics are from `CoreAudio/AudioHardware.h` (MacOSX14.5.sdk); the process constants are absent
//!   from the 13.3 SDK header, so they are macOS 14+. On an older system the list cannot be read.
//! - Fallback: `kAudioDevicePropertyDeviceIsRunningSomewhere` on the default input device
//!   <https://developer.apple.com/documentation/coreaudio/kaudiodevicepropertydeviceisrunningsomewhere>;
//!   it says "somebody", not who (Folio included), so it gives one unknown user.
//! - Executable: `proc_pidpath` from libproc.
//!
//! Status: only compiles (no Mac to try it here).

use std::ffi::{c_char, c_void};
use std::ptr::NonNull;

use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertySelector,
    kAudioDevicePropertyDeviceIsRunningSomewhere, kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyProcessObjectList,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject, kAudioObjectUnknown,
    kAudioProcessPropertyBundleID, kAudioProcessPropertyIsRunningInput, kAudioProcessPropertyPID,
};

use super::{MicUser, exe_name};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetLength(s: *const c_void) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(s: *const c_void, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFRelease(cf: *const c_void);
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

fn address(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain }
}

/// Reads a fixed-size property; `None` when the object does not have it.
fn get<T: Copy>(object: AudioObjectID, selector: AudioObjectPropertySelector, zero: T) -> Option<T> {
    let addr = address(selector);
    let mut value = zero;
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: the out pointer is valid for `size` bytes and the address lives through the call.
    let status = unsafe {
        AudioObjectGetPropertyData(object, NonNull::from(&addr), 0, std::ptr::null(), NonNull::from(&mut size), NonNull::from(&mut value).cast())
    };
    (status == 0 && size as usize == std::mem::size_of::<T>()).then_some(value)
}

/// The process objects, or `None` when this macOS has none (before 14).
fn process_objects() -> Option<Vec<AudioObjectID>> {
    let system = kAudioObjectSystemObject as AudioObjectID;
    let addr = address(kAudioHardwarePropertyProcessObjectList);
    let mut size = 0u32;
    // SAFETY: valid address and out pointer.
    let status = unsafe { AudioObjectGetPropertyDataSize(system, NonNull::from(&addr), 0, std::ptr::null(), NonNull::from(&mut size)) };
    if status != 0 {
        return None;
    }
    let mut ids: Vec<AudioObjectID> = vec![0; size as usize / std::mem::size_of::<AudioObjectID>()];
    if ids.is_empty() {
        return Some(ids);
    }
    let mut size = (ids.len() * std::mem::size_of::<AudioObjectID>()) as u32;
    // SAFETY: the vector holds `size` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(system, NonNull::from(&addr), 0, std::ptr::null(), NonNull::from(&mut size), NonNull::new(ids.as_mut_ptr().cast::<c_void>())?)
    };
    if status != 0 {
        return None;
    }
    ids.truncate(size as usize / std::mem::size_of::<AudioObjectID>());
    Some(ids)
}

/// The bundle id of a process object; empty when it has none (a command-line tool).
fn bundle_id(object: AudioObjectID) -> String {
    let Some(cf) = get::<*const c_void>(object, kAudioProcessPropertyBundleID, std::ptr::null()) else { return String::new() };
    if cf.is_null() {
        return String::new();
    }
    // SAFETY: `cf` is a CFString we own (released below); the buffer is as large as we tell CFStringGetCString.
    unsafe {
        let max = CFStringGetMaximumSizeForEncoding(CFStringGetLength(cf), K_CF_STRING_ENCODING_UTF8) + 1;
        let mut buf = vec![0u8; max.max(1) as usize];
        let ok = CFStringGetCString(cf, buf.as_mut_ptr().cast(), buf.len() as isize, K_CF_STRING_ENCODING_UTF8);
        CFRelease(cf);
        if ok == 0 {
            return String::new();
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).into_owned()
    }
}

fn process_exe(pid: i32) -> String {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as large as we say.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return String::new();
    }
    exe_name(&String::from_utf8_lossy(&buf[..n as usize]))
}

pub fn mic_users() -> Result<Vec<MicUser>, String> {
    let Some(objects) = process_objects() else { return default_input_in_use() };
    let mut out = Vec::new();
    for object in objects {
        if get(object, kAudioProcessPropertyIsRunningInput, 0u32).unwrap_or(0) == 0 {
            continue;
        }
        let pid = get(object, kAudioProcessPropertyPID, 0i32).unwrap_or(0);
        out.push(MicUser { pid: pid.max(0) as u32, exe: if pid > 0 { process_exe(pid) } else { String::new() }, name: bundle_id(object) });
    }
    Ok(out)
}

/// Before macOS 14: one unknown user when the default input device is running for anybody.
fn default_input_in_use() -> Result<Vec<MicUser>, String> {
    let system = kAudioObjectSystemObject as AudioObjectID;
    let device = get(system, kAudioHardwarePropertyDefaultInputDevice, kAudioObjectUnknown).ok_or("Core Audio did not answer")?;
    if device == kAudioObjectUnknown {
        return Ok(Vec::new());
    }
    let running = get(device, kAudioDevicePropertyDeviceIsRunningSomewhere, 0u32).ok_or("Core Audio did not answer")?;
    Ok(if running != 0 { vec![MicUser { pid: 0, exe: String::new(), name: String::new() }] } else { Vec::new() })
}
