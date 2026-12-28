//! macOS: `NSWorkspace`, Core Audio, Apple events to `loginwindow`, Spotlight and `AVSpeechSynthesizer`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, OsStr, c_char, c_int, c_void};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_avf_audio::{AVSpeechBoundary, AVSpeechSynthesisVoice, AVSpeechSynthesisVoiceTraits, AVSpeechSynthesizer, AVSpeechSynthesizerDelegate, AVSpeechUtterance, AVSpeechUtteranceDefaultSpeechRate};
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectHasProperty, AudioObjectID, AudioObjectIsPropertySettable, AudioObjectPropertyAddress, AudioObjectSetPropertyData, kAudioDevicePropertyMute, kAudioDevicePropertyVolumeScalar,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
};
use objc2_foundation::{NSDictionary, NSError, NSFileManager, NSRange, NSString, NSURL};

use crate::files::Wanted;
use crate::names::Role;
use crate::speech::{Alive, On, byte_of, pick};
use crate::{Failed, How, Level, Power, Program, Said, Speed, Voice};

fn other(e: impl std::fmt::Display) -> Failed {
    Failed::Other(e.to_string())
}

// -- Programs

/// Safari is in a volume of its own since macOS 13.
const PLACES: [&str; 4] = ["/Applications", "/System/Applications", "/System/Cryptexes/App/System/Applications", "/System/Library/CoreServices/Applications"];

pub fn apps() -> Vec<Program> {
    let mut found = vec![PathBuf::from("/System/Library/CoreServices/Finder.app")];
    let mut queue: Vec<(PathBuf, u8)> = dirs::home_dir().map(|h| h.join("Applications")).into_iter().chain(PLACES.map(PathBuf::from)).map(|p| (p, 0)).collect();
    while let Some((dir, deep)) = queue.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_name().as_bytes().starts_with(b".") {
            } else if p.extension().is_some_and(|x| x == "app") {
                found.push(p);
            } else if deep < 2 && e.file_type().is_ok_and(|t| t.is_dir()) {
                queue.push((p, deep + 1));
            }
        }
    }
    autoreleasepool(|_| {
        let files = NSFileManager::defaultManager();
        let mut seen = std::collections::HashSet::new();
        found
            .into_iter()
            .filter_map(|p| {
                let id = p.to_str()?.to_string();
                // As Finder shows it: «Calculadora» for `Calculator.app`.
                let name = files.displayNameAtPath(&NSString::from_str(&id)).to_string();
                Some(Program { name: name.strip_suffix(".app").unwrap_or(&name).to_string(), id })
            })
            // (Safari, by its two ways)
            .filter(|p| seen.insert(p.name.clone()))
            .collect()
    })
}

pub fn chosen(role: Role) -> Vec<String> {
    let opens = |url: &str| {
        autoreleasepool(|_| {
            let app = NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&*NSURL::URLWithString(&NSString::from_str(url))?)?;
            let path = app.path()?.to_string();
            // Its name too: it may be there by another way.
            let name = NSFileManager::defaultManager().displayNameAtPath(&NSString::from_str(&path)).to_string();
            Some(vec![path, name.strip_suffix(".app").unwrap_or(&name).to_string()])
        })
        .unwrap_or_default()
    };
    let its = |l: &[&str]| l.iter().map(|n| format!("/System/{n}.app")).collect();
    match role {
        Role::Browser => opens("https://folio.com.es"),
        Role::Mail => opens("mailto:a@example.com"),
        Role::Editor => its(&["Applications/TextEdit"]),
        Role::Files => its(&["Library/CoreServices/Finder"]),
        Role::Calculator => its(&["Applications/Calculator"]),
        Role::Terminal => its(&["Applications/Utilities/Terminal"]),
        // Its name until macOS 12 was the second one.
        Role::Settings => its(&["Applications/System Settings", "Applications/System Preferences"]),
        Role::Camera => its(&["Applications/Photo Booth"]),
        Role::Photos => its(&["Applications/Photos"]),
        Role::Store => its(&["Applications/App Store"]),
    }
}

pub fn open(p: &Program) -> Result<(), Failed> {
    if !Path::new(&p.id).exists() {
        return Err(Failed::NotHere);
    }
    let (tx, rx) = mpsc::channel();
    autoreleasepool(|_| {
        let done = block2::RcBlock::new(move |_: *mut NSRunningApplication, e: *mut NSError| {
            // Only its code: its text has the name of the program.
            let r = unsafe { e.as_ref() }.map_or(Ok(()), |e| Err(other(format!("{} {}", e.domain(), e.code()))));
            let _ = tx.send(r);
        });
        let url = NSURL::fileURLWithPath(&NSString::from_str(&p.id));
        NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(&url, &NSWorkspaceOpenConfiguration::configuration(), Some(&done));
    });
    // One that takes long is opening all the same.
    rx.recv_timeout(Duration::from_secs(10)).unwrap_or(Ok(()))
}

// -- Volume

// The volume that the keyboard moves (`kAudioHardwareServiceDeviceProperty_VirtualMainVolume`) is put there by this framework.
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {}
const VIRTUAL_MAIN: u32 = u32::from_be_bytes(*b"vmvc");

/// The output device in use.
pub struct Mixer(AudioObjectID);

fn at(selector: u32, scope: u32, element: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: selector, mScope: scope, mElement: element }
}

fn get<T: Default>(id: AudioObjectID, mut a: AudioObjectPropertyAddress) -> Result<T, Failed> {
    let (mut v, mut n) = (T::default(), size_of::<T>() as u32);
    let s = unsafe { AudioObjectGetPropertyData(id, NonNull::from(&mut a), 0, std::ptr::null(), NonNull::from(&mut n), NonNull::from(&mut v).cast()) };
    if s == 0 { Ok(v) } else { Err(other(format!("core audio {s}"))) }
}

fn put<T>(id: AudioObjectID, mut a: AudioObjectPropertyAddress, mut v: T) -> Result<(), Failed> {
    let s = unsafe { AudioObjectSetPropertyData(id, NonNull::from(&mut a), 0, std::ptr::null(), size_of::<T>() as u32, NonNull::from(&mut v).cast()) };
    if s == 0 { Ok(()) } else { Err(other(format!("core audio {s}"))) }
}

fn can(id: AudioObjectID, mut a: AudioObjectPropertyAddress) -> bool {
    let mut yes = 0;
    unsafe { AudioObjectHasProperty(id, NonNull::from(&mut a)) && AudioObjectIsPropertySettable(id, NonNull::from(&mut a), NonNull::from(&mut yes)) == 0 && yes != 0 }
}

impl Mixer {
    pub fn new() -> Result<Self, Failed> {
        match get::<AudioObjectID>(kAudioObjectSystemObject as AudioObjectID, at(kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, 0))? {
            0 => Err(Failed::NotHere),
            id => Ok(Mixer(id)),
        }
    }

    /// Where its volume is: the one of the whole, or the one of each side. Empty in a screen or a television, which
    /// have theirs.
    fn knobs(&self) -> Vec<AudioObjectPropertyAddress> {
        let out = kAudioObjectPropertyScopeOutput;
        for a in [at(VIRTUAL_MAIN, out, 0), at(kAudioDevicePropertyVolumeScalar, out, 0)] {
            if can(self.0, a) {
                return vec![a];
            }
        }
        [1, 2].map(|side| at(kAudioDevicePropertyVolumeScalar, out, side)).into_iter().filter(|a| can(self.0, *a)).collect()
    }

    fn silence(&self) -> AudioObjectPropertyAddress {
        at(kAudioDevicePropertyMute, kAudioObjectPropertyScopeOutput, 0)
    }

    pub fn level(&self) -> Result<Level, Failed> {
        let l = *self.knobs().first().ok_or(Failed::NotHere)?;
        Ok(Level { at: (get::<f32>(self.0, l)? * 100.).round().clamp(0., 100.) as u8, muted: get::<u32>(self.0, self.silence()).unwrap_or(0) != 0 })
    }

    pub fn set(&self, to: u8) -> Result<(), Failed> {
        self.knobs().into_iter().try_for_each(|a| put(self.0, a, to as f32 / 100.))
    }

    pub fn mute(&self, on: bool) -> Result<(), Failed> {
        if can(self.0, self.silence()) { put(self.0, self.silence(), on as u32) } else { Err(Failed::NotHere) }
    }
}

// -- Power

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMFindPowerManagement(master: u32) -> u32;
    fn IOPMSleepSystem(to: u32) -> i32;
    fn IOServiceClose(to: u32) -> i32;
}
unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(of: *mut c_void, name: *const c_char) -> *mut c_void;
}
/// `kIOReturnNotPrivileged`, `kIOReturnNotPermitted`.
const NO: [i32; 2] = [0xE00002C1u32 as i32, 0xE00002E2u32 as i32];

pub fn power(to: Power) -> Result<(), Failed> {
    match to {
        Power::Lock => lock(),
        Power::Sleep => unsafe {
            // Whoever is at the computer may, without being its administrator.
            let port = IOPMFindPowerManagement(0);
            if port == 0 {
                return Err(Failed::NotHere);
            }
            let r = IOPMSleepSystem(port);
            IOServiceClose(port);
            match r {
                0 => Ok(()),
                r if NO.contains(&r) => Err(Failed::Refused),
                r => Err(other(format!("iokit {r:#x}"))),
            }
        },
        // `kAERestart` and `kAEShutDown` to loginwindow (Technical Q&A QA1134): each program may object.
        Power::Restart => loginwindow("aevtrest"),
        Power::Off => loginwindow("aevtshut"),
    }
}

/// macOS asks the person for permission the first time.
fn loginwindow(event: &str) -> Result<(), Failed> {
    let o = Command::new("/usr/bin/osascript").arg("-e").arg(format!("tell application \"loginwindow\" to «event {event}»")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(other)?;
    let said = String::from_utf8_lossy(&o.stderr);
    if o.status.success() {
        Ok(())
    } else if ["-1743", "-1744", "-128"].iter().any(|c| said.contains(c)) {
        Err(Failed::Refused)
    } else {
        Err(other(format!("osascript {}", o.status.code().unwrap_or(-1))))
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> *mut NSDictionary<NSString, AnyObject>;
}

pub fn locked() -> bool {
    autoreleasepool(|_| {
        // (none: there is nobody at a screen)
        let Some(about) = (unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) }) else { return false };
        about.objectForKey(&NSString::from_str("CGSSessionScreenIsLocked")).is_some_and(|v| unsafe { msg_send![&*v, boolValue] })
    })
}

/// macOS has no public way of locking (`CGSession -suspend` went away with macOS 11): this is what the Apple menu calls,
/// asked for by name so that Folio still opens if it goes away one day. Without it, nothing is pretended.
fn lock() -> Result<(), Failed> {
    const LOGIN: &CStr = c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
    unsafe {
        // RTLD_LAZY
        let lib = dlopen(LOGIN.as_ptr(), 1);
        let f = if lib.is_null() { lib } else { dlsym(lib, c"SACLockScreenImmediate".as_ptr()) };
        if f.is_null() {
            return Err(Failed::NotHere);
        }
        let f: unsafe extern "C" fn() -> c_int = std::mem::transmute(f);
        match f() {
            0 => Ok(()),
            n => Err(other(format!("lock {n}"))),
        }
    }
}

// -- Files

/// Spotlight. It is never replaced by walking the folders when it finds nothing: macOS would ask for a permission for
/// each one.
pub fn index(w: &Wanted, home: Option<&Path>, quit: &dyn Fn() -> bool) -> Option<Vec<PathBuf>> {
    let mut parts: Vec<String> = w.words.iter().map(|s| format!("kMDItemFSName == \"*{}*\"cd", crate::files::singular(s))).collect();
    if w.words.is_empty() {
        parts.push(format!("({})", w.kinds.iter().flat_map(|k| k.1).map(|e| format!("kMDItemFSName == \"*.{e}\"c")).collect::<Vec<_>>().join(" || ")));
    }
    if w.folder {
        parts.push("kMDItemContentType == \"public.folder\"".into());
    }
    let mut child = Command::new("/usr/bin/mdfind").args(["-0", "-onlyin"]).arg(home?).arg(parts.join(" && ")).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let read = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            // What it had already found is good.
            _ if quit() => {
                let _ = child.kill();
                let _ = child.wait();
                break true;
            }
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let b = read.join().ok()?;
    // (the last one may be cut)
    let whole = b.iter().rposition(|c| *c == 0).unwrap_or(0);
    ok.then(|| b[..whole].split(|c| *c == 0).filter(|p| !p.is_empty()).take(crate::files::FOUND).map(|p| PathBuf::from(OsStr::from_bytes(p))).collect())
}

pub fn hidden(_: &std::fs::DirEntry) -> bool {
    false
}

// -- Voice

fn all_voices() -> Vec<(Voice, Retained<AVSpeechSynthesisVoice>)> {
    autoreleasepool(|_| {
        let l = unsafe { AVSpeechSynthesisVoice::speechVoices() };
        l.iter()
            // The jokes («Bells», «Zarvox»): macOS says which they are since version 14.
            .filter(|v| !v.respondsToSelector(sel!(voiceTraits)) || !unsafe { v.voiceTraits() }.contains(AVSpeechSynthesisVoiceTraits::IsNoveltyVoice))
            .map(|v| (unsafe { Voice { id: v.identifier().to_string(), name: v.name().to_string(), lang: v.language().to_string() } }, v))
            .collect()
    })
}

pub fn voices() -> Vec<Voice> {
    all_voices().into_iter().map(|v| v.0).collect()
}

struct Hears {
    on: On,
    text: String,
    alive: Alive,
    id: u64,
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[name = "FolioSpeechEar"]
    #[ivars = Hears]
    struct Ear;

    unsafe impl NSObjectProtocol for Ear {}

    unsafe impl AVSpeechSynthesizerDelegate for Ear {
        #[unsafe(method(speechSynthesizer:willSpeakRangeOfSpeechString:utterance:))]
        fn word(&self, _: &AVSpeechSynthesizer, r: NSRange, _: &AVSpeechUtterance) {
            let me = self.ivars();
            let w = byte_of(&me.text, r.location)..byte_of(&me.text, r.location + r.length);
            if *me.alive.lock().unwrap_or_else(|e| e.into_inner()) && !w.is_empty() {
                (me.on)(Said::Word(w));
            }
        }

        #[unsafe(method(speechSynthesizer:didFinishSpeechUtterance:))]
        fn finished(&self, _: &AVSpeechSynthesizer, _: &AVSpeechUtterance) {
            self.end();
        }

        #[unsafe(method(speechSynthesizer:didCancelSpeechUtterance:))]
        fn cancelled(&self, _: &AVSpeechSynthesizer, _: &AVSpeechUtterance) {
            self.end();
        }
    }
);

impl Ear {
    fn end(&self) {
        let me = self.ivars();
        let id = me.id;
        // Not here: it is the synthesizer that is calling.
        DispatchQueue::main().exec_async(move || LIVE.with_borrow_mut(|l| drop(l.remove(&id))));
        if std::mem::replace(&mut *me.alive.lock().unwrap_or_else(|e| e.into_inner()), false) {
            (me.on)(Said::End);
        }
    }
}

type Speaking = (Retained<AVSpeechSynthesizer>, Retained<Ear>);

thread_local! {
    /// Who speaks and who listens to it. Only in the main thread, which is where macOS calls back.
    static LIVE: RefCell<HashMap<u64, Speaking>> = RefCell::default();
}

#[derive(Default)]
pub struct Mouth(Mutex<(u64, Alive)>);

impl Mouth {
    pub fn say(&self, text: &str, how: &How, on: On) -> Result<(), Failed> {
        let all = all_voices();
        let list: Vec<Voice> = all.iter().map(|v| v.0.clone()).collect();
        let home = unsafe { AVSpeechSynthesisVoice::currentLanguageCode() }.to_string();
        let v = pick(&list, how, &home).ok_or(Failed::NotHere)?;
        // Unless one was asked for, the one the person has chosen in macOS for that language.
        let (id, lang) = (how.voice.clone().filter(|id| *id == v.id), v.lang.clone());
        let fallback = v.id.clone();
        let (text, speed) = (text.to_string(), how.speed);
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let n = NEXT.fetch_add(1, Relaxed);
        let alive: Alive = Arc::new(Mutex::new(true));
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = (n, alive.clone());
        DispatchQueue::main().exec_async(move || unsafe {
            if !*alive.lock().unwrap_or_else(|e| e.into_inner()) {
                return;
            }
            let by_id = |id: &str| AVSpeechSynthesisVoice::voiceWithIdentifier(&NSString::from_str(id));
            let voice = match &id {
                Some(id) => by_id(id),
                None => AVSpeechSynthesisVoice::voiceWithLanguage(Some(&NSString::from_str(&lang))),
            }
            .or_else(|| by_id(&fallback));
            let u = AVSpeechUtterance::speechUtteranceWithString(&NSString::from_str(&text));
            u.setVoice(voice.as_deref());
            u.setRate(
                AVSpeechUtteranceDefaultSpeechRate
                    * match speed {
                        Speed::Slow => 0.85,
                        Speed::Normal => 1.,
                        Speed::Fast => 1.12,
                    },
            );
            let ear = Ear::alloc().set_ivars(Hears { on, text, alive, id: n });
            let ear: Retained<Ear> = msg_send![super(ear), init];
            let s = AVSpeechSynthesizer::new();
            s.setDelegate(Some(ProtocolObject::from_ref(&*ear)));
            s.speakUtterance(&u);
            LIVE.with_borrow_mut(|l| l.insert(n, (s, ear)));
        });
        Ok(())
    }

    pub fn stop(&self) {
        let (n, alive) = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        if !std::mem::replace(&mut *alive.lock().unwrap_or_else(|e| e.into_inner()), false) {
            return;
        }
        DispatchQueue::main().exec_async(move || {
            if let Some((s, _ear)) = LIVE.with_borrow_mut(|l| l.remove(&n)) {
                unsafe { s.stopSpeakingAtBoundary(AVSpeechBoundary::Immediate) };
            }
        });
    }
}
