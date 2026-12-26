//! GStreamer's `playbin`, opened when it is needed. The few calls used are of its stable C interface (1.x):
//! <https://gstreamer.freedesktop.org/documentation/>.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::null_mut;
use std::sync::OnceLock;

use libloading::Library;

use crate::{Frame, MAX_HEIGHT, MAX_WIDTH, Problem, Source, State};

type Obj = *mut c_void;

const PAUSED: c_int = 3;
const PLAYING: c_int = 4;
const NULL: c_int = 1;
const FORMAT_TIME: c_int = 3;
const EOS: c_int = 1;
const ERROR: c_int = 2;
/// FLUSH | ACCURATE
const SEEK_FLAGS: c_int = 1 | 2;
const SEEK_SET: c_int = 1;
const SEEK_NONE: c_int = 0;
const SUCCESS: c_int = 1;
const NO_PREROLL: c_int = 3;

macro_rules! gst {
    ($($lib:literal: $name:ident($($a:ty),*) $(-> $r:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Gst { $($name: unsafe extern "C" fn($($a),*) $(-> $r)?,)* set: unsafe extern "C" fn(Obj, *const c_char, ...) , _libs: [Library; 4] }
        impl Gst {
            unsafe fn load() -> Result<Self, libloading::Error> {
                unsafe {
                    // GStreamer, its `appsink`, GLib and GObject.
                    let libs = [Library::new("libgstreamer-1.0.so.0")?, Library::new("libgstapp-1.0.so.0")?, Library::new("libglib-2.0.so.0")?, Library::new("libgobject-2.0.so.0")?];
                    $(let $name = *libs[$lib].get::<unsafe extern "C" fn($($a),*) $(-> $r)?>(concat!(stringify!($name), "\0").as_bytes())?;)*
                    let set = *libs[3].get::<unsafe extern "C" fn(Obj, *const c_char, ...)>(b"g_object_set\0")?;
                    Ok(Self { $($name,)* set, _libs: libs })
                }
            }
        }
    };
}

gst! {
    0: gst_init_check(*mut c_int, *mut *mut *mut c_char, *mut Obj) -> c_int;
    0: gst_element_factory_make(*const c_char, *const c_char) -> Obj;
    0: gst_parse_bin_from_description(*const c_char, c_int, *mut Obj) -> Obj;
    0: gst_bin_get_by_name(Obj, *const c_char) -> Obj;
    0: gst_element_set_state(Obj, c_int) -> c_int;
    0: gst_element_get_state(Obj, *mut c_int, *mut c_int, u64) -> c_int;
    0: gst_element_query_position(Obj, c_int, *mut i64) -> c_int;
    0: gst_element_query_duration(Obj, c_int, *mut i64) -> c_int;
    0: gst_element_seek(Obj, f64, c_int, c_int, c_int, i64, c_int, i64) -> c_int;
    0: gst_element_get_bus(Obj) -> Obj;
    0: gst_bus_timed_pop_filtered(Obj, u64, c_int) -> Obj;
    0: gst_message_get_structure(Obj) -> Obj;
    0: gst_mini_object_unref(Obj);
    0: gst_object_unref(Obj);
    0: gst_sample_get_buffer(Obj) -> Obj;
    0: gst_sample_get_caps(Obj) -> Obj;
    0: gst_caps_get_structure(Obj, c_uint) -> Obj;
    0: gst_structure_get_int(Obj, *const c_char, *mut c_int) -> c_int;
    0: gst_buffer_get_size(Obj) -> usize;
    0: gst_buffer_extract(Obj, usize, *mut c_void, usize) -> usize;
    0: gst_filename_to_uri(*const c_char, *mut Obj) -> *mut c_char;
    1: gst_app_sink_try_pull_sample(Obj, u64) -> Obj;
    1: gst_app_sink_try_pull_preroll(Obj, u64) -> Obj;
    2: g_free(Obj);
    2: g_clear_error(*mut Obj);
}

fn gst() -> Option<&'static Gst> {
    static GST: OnceLock<Option<Gst>> = OnceLock::new();
    GST.get_or_init(|| unsafe {
        let g = Gst::load().ok()?;
        ((g.gst_init_check)(null_mut(), null_mut(), null_mut()) != 0).then_some(g)
    })
    .as_ref()
}

pub struct Player {
    g: &'static Gst,
    bin: Obj,
    sink: Obj,
    bus: Obj,
    ready: bool,
    failed: bool,
    ended: bool,
    speed: f64,
    /// A picture is due even if it stays paused: it has just opened or moved.
    still: bool,
    /// Where it was asked to go, until it is there.
    going: Option<i64>,
}

impl Player {
    pub fn open(source: Source) -> Result<Self, Problem> {
        let (file, place) = match source {
            Source::File(path) => (true, path.into_os_string().into_encoded_bytes()),
            Source::Url(url) => (false, url.into_bytes()),
            Source::Bytes(_) => return Err(Problem::Unknown),
        };
        let g = gst().ok_or(Problem::NoPlayer)?;
        let place = CString::new(place).map_err(|_| Problem::Unknown)?;
        // SAFETY: the calls are GStreamer's, with the types its documentation gives; every object made here is kept in
        // `Player` and let go in its `drop`.
        unsafe {
            let bin = (g.gst_element_factory_make)(c"playbin".as_ptr(), null_mut());
            if bin.is_null() {
                return Err(Problem::NoPlayer);
            }
            let look = format!(
                "videoconvert ! videoscale ! video/x-raw,format=BGRA,pixel-aspect-ratio=1/1,width=(int)[1,{MAX_WIDTH}],height=(int)[1,{MAX_HEIGHT}] ! appsink name=out max-buffers=2 drop=true wait-on-eos=false"
            );
            let look = CString::new(look).unwrap_or_default();
            let mut e = null_mut();
            let video = (g.gst_parse_bin_from_description)(look.as_ptr(), 1, &mut e);
            (g.g_clear_error)(&mut e);
            if video.is_null() {
                (g.gst_object_unref)(bin);
                return Err(Problem::NoPlayer);
            }
            let sink = (g.gst_bin_get_by_name)(video, c"out".as_ptr());
            // Faster or slower with the same voice.
            let voice = (g.gst_element_factory_make)(c"scaletempo".as_ptr(), null_mut());
            let uri = if file { (g.gst_filename_to_uri)(place.as_ptr(), null_mut()) } else { null_mut() };
            let asked = if file { uri as *const c_char } else { place.as_ptr() };
            (g.set)(bin, c"uri".as_ptr(), asked, c"video-sink".as_ptr(), video, null_mut::<c_void>());
            (g.g_free)(uri.cast());
            if !voice.is_null() {
                (g.set)(bin, c"audio-filter".as_ptr(), voice, null_mut::<c_void>());
            }
            let bus = (g.gst_element_get_bus)(bin);
            let failed = (g.gst_element_set_state)(bin, PAUSED) == 0;
            Ok(Self { g, bin, sink, bus, ready: false, failed, ended: false, speed: 1., still: true, going: None })
        }
    }

    pub fn state(&mut self) -> State {
        unsafe {
            // Both at once: what is not asked for is thrown away.
            loop {
                let m = (self.g.gst_bus_timed_pop_filtered)(self.bus, 0, EOS | ERROR);
                if m.is_null() {
                    break;
                }
                // Only an error has something to tell.
                if (self.g.gst_message_get_structure)(m).is_null() {
                    self.ended = true;
                } else {
                    self.failed = true;
                }
                (self.g.gst_mini_object_unref)(m);
            }
            if self.failed {
                return State::Failed(Problem::Unknown);
            }
            let (mut now, mut next) = (0, 0);
            let r = (self.g.gst_element_get_state)(self.bin, &mut now, &mut next, 0);
            if r == SUCCESS || r == NO_PREROLL {
                self.going = None;
                if !self.ready && now >= PAUSED {
                    self.ready = true;
                }
            }
        }
        if self.ready { State::Ready } else { State::Loading }
    }

    pub fn play(&mut self) {
        self.ended = false;
        unsafe { (self.g.gst_element_set_state)(self.bin, PLAYING) };
    }

    pub fn pause(&mut self) {
        unsafe { (self.g.gst_element_set_state)(self.bin, PAUSED) };
    }

    pub fn ended(&self) -> bool {
        self.ended
    }

    fn time(&self, ask: unsafe extern "C" fn(Obj, c_int, *mut i64) -> c_int) -> i64 {
        let mut ns = 0;
        if unsafe { ask(self.bin, FORMAT_TIME, &mut ns) } == 0 { 0 } else { ns / 1_000_000 }
    }

    pub fn duration_ms(&self) -> i64 {
        self.time(self.g.gst_element_query_duration)
    }

    pub fn position_ms(&self) -> i64 {
        match self.going {
            Some(ms) => ms,
            None if self.ended => self.duration_ms(),
            None => self.time(self.g.gst_element_query_position),
        }
    }

    pub fn seek_ms(&mut self, ms: i64) {
        self.ended = false;
        self.still = true;
        self.going = Some(ms);
        unsafe { (self.g.gst_element_seek)(self.bin, self.speed, FORMAT_TIME, SEEK_FLAGS, SEEK_SET, ms * 1_000_000, SEEK_NONE, -1) };
    }

    pub fn set_speed(&mut self, speed: f32) {
        if self.speed == f64::from(speed) {
            return;
        }
        self.speed = speed.into();
        // The speed goes with a seek: to where it already is.
        self.seek_ms(self.position_ms());
    }

    pub fn set_volume(&mut self, volume: f32) {
        // (as ears hear it: `playbin` takes it straight)
        unsafe { (self.g.set)(self.bin, c"volume".as_ptr(), f64::from(volume).powi(3), null_mut::<c_void>()) };
    }

    pub fn frame(&mut self) -> Option<Frame> {
        if !self.ready {
            return None;
        }
        unsafe {
            // The still one goes before: asking for the ones that move forgets it.
            let mut last: Obj = if self.still { (self.g.gst_app_sink_try_pull_preroll)(self.sink, 0) } else { null_mut() };
            // The last one there is: a late picture is of no use.
            loop {
                let s = (self.g.gst_app_sink_try_pull_sample)(self.sink, 0);
                if s.is_null() {
                    break;
                }
                if !last.is_null() {
                    (self.g.gst_mini_object_unref)(last);
                }
                last = s;
            }
            if last.is_null() {
                return None;
            }
            self.still = false;
            let frame = self.read(last);
            (self.g.gst_mini_object_unref)(last);
            frame
        }
    }

    unsafe fn read(&self, sample: Obj) -> Option<Frame> {
        unsafe {
            let shape = (self.g.gst_caps_get_structure)((self.g.gst_sample_get_caps)(sample), 0);
            let int = |name: &CStr| {
                let mut v = 0;
                ((self.g.gst_structure_get_int)(shape, name.as_ptr(), &mut v) != 0 && v > 0).then_some(v as u32)
            };
            let (width, height) = (int(c"width")?, int(c"height")?);
            let buffer = (self.g.gst_sample_get_buffer)(sample);
            let size = width as usize * height as usize * 4;
            if buffer.is_null() || (self.g.gst_buffer_get_size)(buffer) < size {
                return None;
            }
            let mut bgra = vec![0u8; size];
            ((self.g.gst_buffer_extract)(buffer, 0, bgra.as_mut_ptr().cast(), size) == size).then_some(Frame { width, height, bgra })
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            (self.g.gst_element_set_state)(self.bin, NULL);
            for o in [self.bus, self.sink, self.bin] {
                if !o.is_null() {
                    (self.g.gst_object_unref)(o);
                }
            }
        }
    }
}
