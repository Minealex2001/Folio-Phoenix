//! Media Foundation's `IMFMediaEngine` in frame-server mode: it plays the sound and hands each picture into a WIC bitmap.
//! <https://learn.microsoft.com/windows/win32/api/mfmediaengine/nn-mfmediaengine-imfmediaengine>
//! `mfplat.dll` is looked for and not linked: Windows «N» comes without it, and Folio has to start all the same.

use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmap, IWICImagingFactory, WICBitmapCacheOnLoad};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFMediaEngine, IMFMediaEngineClassFactory, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDDATA, MF_MEDIA_ENGINE_EVENT_TIMEUPDATE,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BSTR, HRESULT, IUnknown, Interface, implement, s, w};

use crate::{Frame, Problem, Source, State};

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Attributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;

/// Media Foundation, started once and for as long as Folio is open.
fn attributes() -> Option<Attributes> {
    static MF: OnceLock<Option<Attributes>> = OnceLock::new();
    // SAFETY: both functions have these signatures (mfapi.h).
    *MF.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let start: Startup = std::mem::transmute(GetProcAddress(lib, s!("MFStartup"))?);
        let make: Attributes = std::mem::transmute(GetProcAddress(lib, s!("MFCreateAttributes"))?);
        start(MF_VERSION, 0).is_ok().then_some(make)
    })
}

#[derive(Default)]
struct Heard {
    loaded: AtomicBool,
    failed: AtomicBool,
    /// The last events, by number (`MF_MEDIA_ENGINE_EVENT`), for [`Player::detail`].
    events: std::sync::Mutex<std::collections::VecDeque<u32>>,
}

/// What the engine says, from threads of its own.
#[implement(IMFMediaEngineNotify)]
struct Ear(Arc<Heard>);

impl IMFMediaEngineNotify_Impl for Ear_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> windows::core::Result<()> {
        if let Ok(mut e) = self.0.events.lock() {
            // (the clock's, several each second, say nothing)
            if event != MF_MEDIA_ENGINE_EVENT_TIMEUPDATE.0 as u32 {
                e.push_back(event);
            }
            while e.len() > 40 {
                e.pop_front();
            }
        }
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.0.failed.store(true, Ordering::Relaxed);
        } else if event == MF_MEDIA_ENGINE_EVENT_LOADEDDATA.0 as u32 {
            self.0.loaded.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
}

pub struct Player {
    engine: IMFMediaEngine,
    heard: Arc<Heard>,
    wic: IWICImagingFactory,
    /// Where the pictures are put, and its size.
    bitmap: Option<(IWICBitmap, u32, u32)>,
    speed: f64,
    url: BSTR,
    /// Where to go once it is loaded again ([`Player::again`]).
    then: Option<i64>,
    /// The last length known, in milliseconds.
    length: std::cell::Cell<i64>,
}

impl Player {
    pub fn open(source: Source) -> Result<Self, Problem> {
        let place = match source {
            Source::File(path) => path.to_string_lossy().into_owned(),
            Source::Url(url) => url,
            Source::Bytes(_) => return Err(Problem::Unknown),
        };
        // (already done, in another way, on the interface's thread: that is fine too)
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let make = attributes().ok_or(Problem::NoPlayer)?;
        let heard = Arc::new(Heard::default());
        let built = || -> windows::core::Result<(IMFMediaEngine, IWICImagingFactory)> {
            unsafe {
                let mut attrs = None;
                make(&mut attrs, 2).ok()?;
                let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
                let ear: IMFMediaEngineNotify = Ear(heard.clone()).into();
                attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
                attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
                let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
                let engine = factory.CreateInstance(0, &attrs)?;
                let wic = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                Ok((engine, wic))
            }
        };
        let (engine, wic) = built().map_err(|_| Problem::NoPlayer)?;
        let url = BSTR::from(place.as_str());
        unsafe { engine.SetSource(&url) }.map_err(|_| Problem::Unknown)?;
        Ok(Self { engine, heard, wic, bitmap: None, speed: 1., url, then: None, length: Default::default() })
    }

    pub fn state(&mut self) -> State {
        if self.heard.failed.load(Ordering::Relaxed) {
            State::Failed(Problem::Unknown)
        } else if self.heard.loaded.load(Ordering::Relaxed) {
            if let Some(ms) = self.then.take().filter(|ms| *ms > 0) {
                let _ = unsafe { self.engine.SetCurrentTime(ms as f64 / 1000.) };
            }
            State::Ready
        } else {
            State::Loading
        }
    }

    pub fn play(&mut self) {
        unsafe {
            let _ = self.engine.Play();
            let _ = self.engine.SetPlaybackRate(self.speed);
        }
    }

    pub fn pause(&mut self) {
        let _ = unsafe { self.engine.Pause() };
    }

    pub fn ended(&self) -> bool {
        unsafe { self.engine.IsEnded() }.as_bool()
    }

    /// How the engine is, for the log and the tests. Nothing of what plays.
    pub fn detail(&self) -> String {
        let e = &self.engine;
        let events = self.heard.events.lock().map(|e| e.iter().copied().collect::<Vec<_>>()).unwrap_or_default();
        unsafe { format!("at {:.3} paused {} seeking {} ended {} ready {} rate {} events {events:?}", e.GetCurrentTime(), e.IsPaused().as_bool(), e.IsSeeking().as_bool(), e.IsEnded().as_bool(), e.GetReadyState(), e.GetPlaybackRate()) }
    }

    pub fn duration_ms(&self) -> i64 {
        let s = unsafe { self.engine.GetDuration() };
        if s.is_finite() && s > 0. {
            self.length.set((s * 1000.) as i64);
        }
        self.length.get()
    }

    pub fn position_ms(&self) -> i64 {
        if let Some(ms) = self.then {
            return ms;
        }
        (unsafe { self.engine.GetCurrentTime() } * 1000.) as i64
    }

    pub fn seek_ms(&mut self, ms: i64) {
        if self.then.is_some() || (self.duration_ms() > 0 && self.position_ms() + 20 >= self.duration_ms()) {
            return self.again(ms);
        }
        let _ = unsafe { self.engine.SetCurrentTime(ms as f64 / 1000.) };
    }

    /// Back from the end. There the engine takes a new place and never gets to it (its clock went past the end without
    /// ending, seen at double speed), so the file is loaded again.
    fn again(&mut self, ms: i64) {
        self.then = Some(ms);
        self.heard.loaded.store(false, Ordering::Relaxed);
        unsafe {
            let _ = self.engine.SetDefaultPlaybackRate(self.speed);
            let _ = self.engine.SetSource(&self.url);
            let _ = self.engine.Load();
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed.into();
        let _ = unsafe { self.engine.SetPlaybackRate(self.speed) };
    }

    pub fn set_volume(&mut self, volume: f32) {
        let _ = unsafe { self.engine.SetVolume(f64::from(volume).powi(3)) };
    }

    pub fn frame(&mut self) -> Option<Frame> {
        if !self.heard.loaded.load(Ordering::Relaxed) {
            return None;
        }
        unsafe {
            if !self.engine.HasVideo().as_bool() {
                return None;
            }
            // S_FALSE, which is not an error: there is nothing new.
            let mut at = 0i64;
            if (Interface::vtable(&self.engine).OnVideoStreamTick)(Interface::as_raw(&self.engine), &mut at) != S_OK {
                return None;
            }
            let (mut w, mut h) = (0u32, 0u32);
            self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).ok()?;
            let (w, h) = crate::fitted(w, h);
            if self.bitmap.as_ref().is_none_or(|b| (b.1, b.2) != (w, h)) {
                let b = self.wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppBGRA, WICBitmapCacheOnLoad).ok()?;
                self.bitmap = Some((b, w, h));
            }
            let bitmap = &self.bitmap.as_ref()?.0;
            let place = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
            self.engine.TransferVideoFrame(&bitmap.cast::<IUnknown>().ok()?, None, &place, None).ok()?;
            let mut bgra = vec![0u8; w as usize * h as usize * 4];
            bitmap.CopyPixels(std::ptr::null(), w * 4, &mut bgra).ok()?;
            // What the picture does not say of transparency does not count.
            bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            Some(Frame { width: w, height: h, bgra })
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = unsafe { self.engine.Shutdown() };
    }
}
