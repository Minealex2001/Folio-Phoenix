//! Windows: the folder of applications of the Shell (the Start menu, Store included), Core Audio, the power functions,
//! the index of Windows Search and the voices of `Windows.Media.SpeechSynthesis`.

use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use windows::Media::Core::SpeechCue;
use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
use windows::Storage::Search::{CommonFileQuery, FolderDepth, IndexerOption, QueryOptions};
use windows::Storage::StorageFolder;
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_NOT_ALL_ASSIGNED, ERROR_NOT_FOUND, ERROR_PATH_NOT_FOUND, GetLastError, HANDLE, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::Security::{AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES, SetSuspendState};
use windows::Win32::System::Shutdown::{EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER};
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, OpenInputDesktop};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{
    ASSOCF, ASSOCF_IS_PROTOCOL, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW, BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DestroyWindow, SC_MONITORPOWER, SW_SHOWNORMAL, WINDOW_EX_STYLE, WM_SYSCOMMAND, WS_POPUP};
use windows::core::{Error, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::files::{FOUND, Wanted};
use crate::names::{Role, plain};
use crate::speech::{Alive, On, byte_of, chunks, pick, word_at};
use crate::{Failed, How, Level, Power, Program, Said, Speed, Voice, play};

fn failed(e: Error) -> Failed {
    let code = e.code();
    let is = |l: &[windows::Win32::Foundation::WIN32_ERROR]| l.iter().any(|x| HRESULT::from_win32(x.0) == code);
    if code == E_ACCESSDENIED || is(&[ERROR_ACCESS_DENIED, ERROR_CANCELLED]) {
        Failed::Refused
    } else if is(&[ERROR_NOT_FOUND, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]) {
        Failed::NotHere
    } else {
        // Without its message: some have the name of what failed.
        Failed::Other(format!("{:#010x}", code.0))
    }
}

/// The Shell asks for a thread of its own kind.
fn shell<T: Send>(f: impl FnOnce() -> windows::core::Result<T> + Send) -> Result<T, Failed> {
    std::thread::scope(|s| {
        s.spawn(|| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            let r = f();
            CoUninitialize();
            r
        })
        .join()
    })
    .map_err(|_| Failed::Other("panic".into()))?
    .map_err(failed)
}

/// COM for any other thread, once for the whole program.
fn com() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let _ = CoIncrementMTAUsage();
    });
}

// -- Programs

unsafe fn called(i: &IShellItem, how: SIGDN) -> windows::core::Result<String> {
    unsafe {
        let p = i.GetDisplayName(how)?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(s)
    }
}

/// What the Start menu also has: manuals, web pages and ways out.
fn a_program(p: &Program) -> bool {
    let id = p.id.to_ascii_lowercase();
    let name = plain(&p.name);
    !id.starts_with("http") && ![".chm", ".txt", ".pdf", ".htm", ".html", ".url", ".rtf"].iter().any(|e| id.ends_with(e)) && !["uninstall", "desinstala", "unins0"].iter().any(|w| name.contains(w))
}

pub fn apps() -> Vec<Program> {
    let all = shell(|| unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = Vec::new();
        loop {
            let (mut one, mut n) = ([None], 0);
            if items.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                return Ok(out);
            }
            let Some(i) = &one[0] else { return Ok(out) };
            // The second is the identifier of the application (AppUserModelID).
            if let (Ok(name), Ok(id)) = (called(i, SIGDN_NORMALDISPLAY), called(i, SIGDN_PARENTRELATIVEPARSING)) {
                out.push(Program { name, id });
            }
        }
    });
    if let Err(e) = &all {
        folio_log::warn("hands: the programs were not listed", &[("reason", folio_log::err(e))]);
    }
    all.unwrap_or_default().into_iter().filter(a_program).collect()
}

pub fn chosen(role: Role) -> Vec<String> {
    let fixed = |id: &str| vec![id.to_string()];
    match role {
        Role::Browser => assoc(ASSOCF_IS_PROTOCOL, w!("https")),
        Role::Mail => assoc(ASSOCF_IS_PROTOCOL, w!("mailto")),
        Role::Editor => assoc(ASSOCF_NONE, w!(".txt")),
        Role::Files => fixed("Microsoft.Windows.Explorer"),
        Role::Settings => fixed("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"),
        Role::Calculator => fixed("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
        Role::Camera => fixed("Microsoft.WindowsCamera_8wekyb3d8bbwe!App"),
        Role::Photos => fixed("Microsoft.Windows.Photos_8wekyb3d8bbwe!App"),
        Role::Store => fixed("Microsoft.WindowsStore_8wekyb3d8bbwe!App"),
        Role::Terminal => fixed("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
    }
}

/// What opens a protocol or a kind of file: its identifier and its name.
fn assoc(flags: ASSOCF, what: PCWSTR) -> Vec<String> {
    let ask = |s: ASSOCSTR| {
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = unsafe { AssocQueryStringW(flags, s, what, PCWSTR::null(), Some(PWSTR(buf.as_mut_ptr())), &mut n) }.is_ok();
        ok.then(|| String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(buf.len())])).filter(|s| !s.is_empty())
    };
    [ASSOCSTR_APPID, ASSOCSTR_FRIENDLYAPPNAME].into_iter().filter_map(ask).collect()
}

pub fn open(p: &Program) -> Result<(), Failed> {
    shell(|| unsafe {
        let file = HSTRING::from(format!("shell:AppsFolder\\{}", p.id));
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // (this thread has no messages and ends at once)
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(file.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut i)
    })
}

// -- Volume

pub struct Mixer(IAudioEndpointVolume);

impl Mixer {
    pub fn new() -> Result<Self, Failed> {
        com();
        let get = || unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            all.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
        };
        get().map(Mixer).map_err(failed)
    }

    pub fn level(&self) -> Result<Level, Failed> {
        let get = || unsafe { Ok(Level { at: (self.0.GetMasterVolumeLevelScalar()? * 100.).round() as u8, muted: self.0.GetMute()?.as_bool() }) };
        get().map_err(failed)
    }

    pub fn set(&self, at: u8) -> Result<(), Failed> {
        unsafe { self.0.SetMasterVolumeLevelScalar(at as f32 / 100., std::ptr::null()) }.map_err(failed)
    }

    pub fn mute(&self, on: bool) -> Result<(), Failed> {
        unsafe { self.0.SetMute(on, std::ptr::null()) }.map_err(failed)
    }
}

// -- Power

pub fn power(to: Power) -> Result<(), Failed> {
    match to {
        Power::Lock => unsafe { LockWorkStation() }.map_err(failed),
        Power::Sleep => sleep(),
        Power::Restart | Power::Off => {
            may()?;
            // Without any EWX_FORCE: Windows asks every program, and shows which one objects.
            let how = if to == Power::Restart { EWX_REBOOT } else { EWX_SHUTDOWN | EWX_POWEROFF };
            unsafe { ExitWindowsEx(how, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED) }.map_err(failed)
        }
    }
}

/// While it is locked (or an administrator is being asked for), the keyboard belongs to a desktop that no program can open.
pub fn locked() -> bool {
    match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) } {
        Ok(d) => {
            let _ = unsafe { CloseDesktop(d) };
            false
        }
        Err(_) => true,
    }
}

/// The privilege that every person at the computer has, but turned off. A policy can take it away.
fn may() -> Result<(), Failed> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).map_err(failed)?;
        let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }] };
        let r = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut p.Privileges[0].Luid).and_then(|_| AdjustTokenPrivileges(token, false, Some(&p), 0, None, None));
        // It also «works» without giving anything.
        let none = GetLastError() == ERROR_NOT_ALL_ASSIGNED;
        let _ = CloseHandle(token);
        r.map_err(failed)?;
        if none { Err(Failed::Refused) } else { Ok(()) }
    }
}

fn sleep() -> Result<(), Failed> {
    unsafe {
        let mut can = SYSTEM_POWER_CAPABILITIES::default();
        let known = GetPwrCapabilities(&mut can);
        if known && can.AoAc {
            // «Modern Standby»: there is no S3 to ask for, the computer sleeps when its screen is turned off.
            let win = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, None, None).map_err(failed)?;
            DefWindowProcW(win, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2));
            let _ = DestroyWindow(win);
            return Ok(());
        }
        if known && !(can.SystemS1 || can.SystemS2 || can.SystemS3) {
            return Err(Failed::NotHere);
        }
        may()?;
        if SetSuspendState(false, false, false) { Ok(()) } else { Err(failed(Error::from_thread())) }
    }
}

// -- Files

/// Windows Search, only what is already indexed. `None` (not running, or nothing there): the folders are walked.
pub fn index(w: &Wanted, home: Option<&Path>, quit: &dyn Fn() -> bool) -> Option<Vec<PathBuf>> {
    if w.folder {
        return None;
    }
    let ask = || -> windows::core::Result<Vec<PathBuf>> {
        let o = QueryOptions::CreateCommonFileQuery(CommonFileQuery::OrderByName, None)?;
        o.SetFolderDepth(FolderDepth::Deep)?;
        o.SetIndexerOption(IndexerOption::OnlyUseIndexer)?;
        if w.words.is_empty() {
            for e in w.kinds.iter().flat_map(|k| k.1) {
                o.FileTypeFilter()?.Append(&HSTRING::from(format!(".{e}")))?;
            }
        } else {
            // `~=`: contains (Advanced Query Syntax).
            let one = |s: &String| format!("System.FileName:~=\"{}\"", crate::files::singular(s));
            let all: Vec<String> = w.words.iter().zip(&w.heard).map(|(p, h)| if p == h { one(p) } else { format!("({} OR {})", one(p), one(h)) }).collect();
            o.SetApplicationSearchFilter(&HSTRING::from(all.join(" AND ")))?;
        }
        let folder = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(home.unwrap_or(Path::new("")).as_os_str()))?.join()?;
        let found = folder.CreateFileQueryWithOptions(&o)?.GetFilesAsync(0, FOUND as u32)?;
        // (0: `AsyncStatus.Started`)
        while found.Status()?.0 == 0 {
            if quit() {
                found.Cancel()?;
                return Ok(Vec::new());
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let l = found.GetResults()?;
        (0..l.Size()?).map(|i| Ok(PathBuf::from(l.GetAt(i)?.Path()?.to_os_string()))).collect()
    };
    match ask() {
        Ok(l) => Some(l).filter(|l| !l.is_empty()),
        Err(e) => {
            folio_log::debug("hands: without the index of Windows", &[("reason", folio_log::err(&failed(e)))]);
            None
        }
    }
}

pub fn hidden(e: &std::fs::DirEntry) -> bool {
    // FILE_ATTRIBUTE_HIDDEN and FILE_ATTRIBUTE_SYSTEM.
    e.metadata().is_ok_and(|m| m.file_attributes() & 6 != 0)
}

// -- Voice

fn all_voices() -> windows::core::Result<Vec<(Voice, VoiceInformation)>> {
    let l = SpeechSynthesizer::AllVoices()?;
    (0..l.Size()?)
        .map(|i| {
            let v = l.GetAt(i)?;
            Ok((Voice { id: v.Id()?.to_string(), name: v.DisplayName()?.to_string(), lang: v.Language()?.to_string() }, v))
        })
        .collect()
}

pub fn voices() -> Vec<Voice> {
    all_voices().unwrap_or_default().into_iter().map(|v| v.0).collect()
}

/// A piece already spoken: its samples, and each word with the sample where it begins.
struct Piece {
    rate: u32,
    pcm: Vec<f32>,
    words: Vec<(u64, std::ops::Range<usize>)>,
}

#[derive(Default)]
pub struct Mouth(Mutex<Alive>);

impl Mouth {
    pub fn say(&self, text: &str, how: &How, on: On) -> Result<(), Failed> {
        let all = all_voices().map_err(failed)?;
        let list: Vec<Voice> = all.iter().map(|v| v.0.clone()).collect();
        let home = SpeechSynthesizer::DefaultVoice().and_then(|v| v.Language()).map(|l| l.to_string()).unwrap_or_default();
        let v = pick(&list, how, &home).ok_or(Failed::NotHere)?;
        let info = all.iter().find(|x| x.0.id == v.id).ok_or(Failed::NotHere)?.1.clone();
        if !play::there() {
            return Err(Failed::NotHere);
        }
        let make = || {
            let s = SpeechSynthesizer::new()?;
            s.SetVoice(&info)?;
            s.Options()?.SetIncludeWordBoundaryMetadata(true)?;
            s.Options()?.SetSpeakingRate(match how.speed {
                Speed::Slow => 0.8,
                Speed::Normal => 1.,
                Speed::Fast => 1.35,
            })?;
            Ok(s)
        };
        let synth: SpeechSynthesizer = make().map_err(failed)?;
        let alive = Alive::new(Mutex::new(true));
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = alive.clone();
        // One thread makes the voice and another one plays it: what is long begins to be heard at once.
        let (tx, rx) = sync_channel(2);
        let text = text.to_string();
        let other = |e: std::io::Error| Failed::Other(e.to_string());
        std::thread::Builder::new()
            .name("folio-voice".into())
            .spawn(move || {
                for c in chunks(&text) {
                    match piece(&synth, &text, c) {
                        Ok(p) => {
                            if tx.send(p).is_err() {
                                return;
                            }
                        }
                        Err(e) => return folio_log::warn("hands: the voice failed", &[("reason", folio_log::err(&failed(e)))]),
                    }
                }
            })
            .map_err(other)?;
        std::thread::Builder::new().name("folio-voice-out".into()).spawn(move || speak(rx, &alive, on)).map_err(other)?;
        Ok(())
    }

    pub fn stop(&self) {
        *std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner())).lock().unwrap_or_else(|e| e.into_inner()) = false;
    }
}

fn piece(s: &SpeechSynthesizer, text: &str, at: std::ops::Range<usize>) -> windows::core::Result<Piece> {
    let part = &text[at.clone()];
    let stream = s.SynthesizeTextToStreamAsync(&HSTRING::from(part))?.join()?;
    let r = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let n = r.LoadAsync(stream.Size()? as u32)?.join()?;
    let mut b = vec![0; n as usize];
    r.ReadBytes(&mut b)?;
    let (rate, pcm) = play::wav(&b).unwrap_or((16_000, Vec::new()));
    let mut words: Vec<(u64, std::ops::Range<usize>)> = Vec::new();
    let tracks = stream.TimedMetadataTracks()?;
    for i in 0..tracks.Size()? {
        let cues = tracks.GetAt(i)?.Cues()?;
        for j in 0..cues.Size()? {
            let c: SpeechCue = cues.GetAt(j)?.cast()?;
            // In 100 ns, and in UTF-16 of what it was given.
            let (when, from) = (c.StartTime()?.Duration, c.StartPositionInInput()?.Value()?);
            if let Some(w) = word_at(text, at.start + byte_of(part, from.max(0) as usize)) && words.last().is_none_or(|l| l.1.start < w.start) {
                words.push(((when.max(0) as u64) * rate as u64 / 10_000_000, w));
            }
        }
    }
    Ok(Piece { rate, pcm, words })
}

fn speak(rx: std::sync::mpsc::Receiver<Piece>, alive: &Alive, on: On) {
    let live = || alive.lock().unwrap_or_else(|e| e.into_inner());
    let queue: Arc<Mutex<(VecDeque<f32>, bool)>> = Default::default();
    let said = Arc::new(AtomicU64::new(0));
    let (mut words, mut total, mut more) = (VecDeque::new(), 0u64, true);
    let mut out: Option<play::Playing> = None;
    loop {
        let mut add = |p: Piece, total: &mut u64| {
            words.extend(p.words.into_iter().map(|w| (*total + w.0, w.1)));
            *total += p.pcm.len() as u64;
            queue.lock().unwrap_or_else(|e| e.into_inner()).0.extend(p.pcm);
            p.rate
        };
        if out.is_none() && more {
            let Ok(first) = rx.recv() else { break };
            let rate = add(first, &mut total);
            let (q, s) = (queue.clone(), said.clone());
            let source = move || {
                let mut q = q.lock().unwrap_or_else(|e| e.into_inner());
                match q.0.pop_front() {
                    Some(x) => {
                        s.fetch_add(1, Relaxed);
                        Some(x)
                    }
                    None => (!q.1).then_some(0.),
                }
            };
            if !*live() {
                return;
            }
            match play::play(Some(rate), |_| Box::new(source)) {
                Ok(p) => out = Some(p),
                Err(e) => {
                    folio_log::warn("hands: the voice was not played", &[("reason", folio_log::err(&e))]);
                    break;
                }
            }
        }
        if more {
            match rx.try_recv() {
                Ok(p) => {
                    add(p, &mut total);
                }
                Err(TryRecvError::Disconnected) => {
                    more = false;
                    queue.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        {
            let l = live();
            if !*l {
                return;
            }
            while words.front().is_some_and(|w| w.0 <= said.load(Relaxed)) {
                if let Some(w) = words.pop_front() {
                    on(Said::Word(w.1));
                }
            }
        }
        if out.as_ref().is_some_and(|o| o.over.load(Relaxed)) {
            // What the device still has.
            std::thread::sleep(Duration::from_millis(150));
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(out);
    if std::mem::replace(&mut *live(), false) {
        on(Said::End);
    }
}
