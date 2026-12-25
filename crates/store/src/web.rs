//! Notebooks in a browser. [`start`] once, before anything else of this crate; from then on the store works as
//! on a computer, in that one thread (the page's own, or a worker's).
//!
//! The databases live in memory and every change goes to IndexedDB right after it: what one turn of the browser's
//! loop leaves written goes in a single transaction, so what a killed tab leaves behind is always whole, at most
//! a moment old. [`busy`] says whether something is still on its way.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::rc::Rc;

use anyhow::{Result, anyhow, bail};
use js_sys::{Array, Uint8Array};
use rsqlite_vfs::{
    AccessMode, FileKind, LockLevel, OpenAccess, OpenOptions, OpenRequest, OpenedFile, OsCallback, SQLiteIoMethods, SQLiteVfs, SyncOptions, VfsAppData, VfsError,
    VfsErrorCode, VfsFile, VfsResult, VfsStore,
};
use rusqlite::Connection;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::fs::web::{Bases, mount};

/// Where the files that are not databases are kept (see `fs/web.rs`).
const FILES: &str = "files.db";
/// The pieces a database is kept in: what a small change writes again.
const PART: usize = 32 * 1024;

#[wasm_bindgen(module = "/src/web/idb.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn claim(name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn open(name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn parts(id: f64) -> Result<JsValue, JsValue>;
    fn commit(files: Array, parts: Array, cut: Array, gone: Array) -> js_sys::Promise;
    #[wasm_bindgen(catch)]
    async fn secrets() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn keep(bytes: &[u8]) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn erase() -> Result<JsValue, JsValue>;
    fn soon(f: &JsValue);
    fn guard(busy: &Closure<dyn Fn() -> bool>);
}

fn why(e: JsValue) -> anyhow::Error {
    anyhow!("the browser's storage: {}", js_sys::Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string()).unwrap_or_else(|| format!("{e:?}")))
}

// ---------------------------------------------------------------- files

struct Base {
    id: u32,
    parts: Vec<Box<[u8]>>,
    size: usize,
    /// Parts to be saved, and how many there were at the least since the last time (what is cut off goes).
    dirty: BTreeSet<usize>,
    fewest: usize,
    /// Journals and the like are never saved: a change is saved whole or not at all.
    kept: bool,
    readers: usize,
    /// Reserved, pending or exclusive; one at a time.
    writer: LockLevel,
}

impl Base {
    fn new(id: u32, kept: bool) -> Self {
        Self { id, parts: Vec::new(), size: 0, dirty: BTreeSet::new(), fewest: 0, kept, readers: 0, writer: LockLevel::None }
    }
}

struct Files {
    os: sqlite_wasm_rs::WasmOsCallback,
    by_name: RefCell<BTreeMap<String, Rc<RefCell<Base>>>>,
    /// Ids whose file is not there any more.
    gone: RefCell<Vec<u32>>,
    /// Names that changed (new, renamed, another size).
    renamed: RefCell<BTreeSet<u32>>,
    next: Cell<u32>,
    asked: Cell<bool>,
    saving: Cell<bool>,
    failed: RefCell<Option<String>>,
}

thread_local! {
    /// Nothing is kept ([`forget`]).
    static AWAY: Cell<bool> = const { Cell::new(false) };
    static FILES_HERE: RefCell<Option<Rc<Files>>> = const { RefCell::new(None) };
    /// The secrets are on their way to the browser's storage, and they changed since they last left.
    static KEEPING: Cell<bool> = const { Cell::new(false) };
    static CHANGED: Cell<bool> = const { Cell::new(false) };
    static SECRETS: RefCell<BTreeMap<String, Vec<u8>>> = const { RefCell::new(BTreeMap::new()) };
}

impl Files {
    fn id(&self) -> u32 {
        self.next.replace(self.next.get() + 1)
    }

    fn forget(&self, b: &Rc<RefCell<Base>>) {
        let mut b = b.borrow_mut();
        if b.kept {
            self.renamed.borrow_mut().remove(&b.id);
            self.gone.borrow_mut().push(b.id);
            b.kept = false;
        }
    }

    /// Everything written goes to the browser once this turn ends.
    fn ask(self: &Rc<Self>) {
        if AWAY.get() || self.saving.get() || self.asked.replace(true) {
            return;
        }
        let me = self.clone();
        soon(&Closure::once_into_js(move || spawn_local(async move { me.save().await })));
    }

    async fn save(self: Rc<Self>) {
        self.asked.set(false);
        if self.saving.replace(true) {
            return;
        }
        loop {
            if AWAY.get() {
                break;
            }
            let (files, bytes, cut) = (Array::new(), Array::new(), Array::new());
            let mut taken: Vec<(Rc<RefCell<Base>>, BTreeSet<usize>, usize)> = Vec::new();
            let renamed = std::mem::take(&mut *self.renamed.borrow_mut());
            let gone = std::mem::take(&mut *self.gone.borrow_mut());
            for (name, b) in self.by_name.borrow().iter() {
                let mut f = b.borrow_mut();
                // In the middle of a change: when it ends it is asked for again.
                if !f.kept || f.writer != LockLevel::None {
                    if renamed.contains(&f.id) {
                        self.renamed.borrow_mut().insert(f.id);
                    }
                    continue;
                }
                if f.dirty.is_empty() && f.fewest >= f.parts.len() && !renamed.contains(&f.id) {
                    continue;
                }
                let id = JsValue::from(f.id);
                files.push(&Array::of3(&id, &name.as_str().into(), &(f.size as f64).into()));
                if f.fewest < usize::MAX {
                    cut.push(&Array::of2(&id, &(f.fewest as f64).into()));
                }
                let dirty = std::mem::take(&mut f.dirty);
                for &n in &dirty {
                    if let Some(p) = f.parts.get(n) {
                        bytes.push(&Array::of3(&id, &(n as f64).into(), &Uint8Array::from(&p[..])));
                    }
                }
                let fewest = std::mem::replace(&mut f.fewest, usize::MAX);
                drop(f);
                taken.push((b.clone(), dirty, fewest));
            }
            if files.length() == 0 && gone.is_empty() {
                break;
            }
            let out: Array = gone.iter().map(|&id| JsValue::from(id)).collect();
            match JsFuture::from(commit(files, bytes, cut, out)).await {
                Ok(_) => {
                    self.failed.replace(None);
                }
                Err(e) => {
                    let e = why(e).to_string();
                    folio_log::error("store: the browser did not save", &[("error", folio_log::text(&e))]);
                    self.failed.replace(Some(e));
                    // Nothing of it went in: all of it waits for the next change.
                    self.renamed.borrow_mut().extend(renamed);
                    self.gone.borrow_mut().extend(gone);
                    for (b, dirty, fewest) in taken {
                        let mut b = b.borrow_mut();
                        b.dirty.extend(dirty);
                        b.fewest = b.fewest.min(fewest);
                    }
                    break;
                }
            }
        }
        self.saving.set(false);
    }

    fn busy(&self) -> bool {
        !AWAY.get() && (self.asked.get() || self.saving.get() || self.failed.borrow().is_some())
    }
}

fn error(code: VfsErrorCode, what: &'static str) -> VfsError {
    VfsError::new(code, what.into())
}

struct Handle {
    files: Rc<Files>,
    base: Rc<RefCell<Base>>,
    lock: LockLevel,
    read_only: bool,
}

impl Handle {
    fn wrote(&self) {
        let b = self.base.borrow();
        if b.kept && b.writer == LockLevel::None {
            drop(b);
            self.files.ask();
        }
    }
}

impl VfsFile for Handle {
    fn read(&mut self, buf: &mut [u8], offset: u64) -> VfsResult<usize> {
        let b = self.base.borrow();
        let from = usize::try_from(offset).unwrap_or(usize::MAX).min(b.size);
        let len = buf.len().min(b.size - from);
        let mut at = 0;
        while at < len {
            let (n, skip) = ((from + at) / PART, (from + at) % PART);
            let take = (PART - skip).min(len - at);
            buf[at..at + take].copy_from_slice(&b.parts[n][skip..skip + take]);
            at += take;
        }
        Ok(len)
    }

    fn write(&mut self, buf: &[u8], offset: u64) -> VfsResult<()> {
        if self.read_only {
            return Err(error(VfsErrorCode::ReadOnly, "the file is read-only"));
        }
        let from = usize::try_from(offset).map_err(|_| error(VfsErrorCode::Full, "the file does not fit"))?;
        let end = from.checked_add(buf.len()).ok_or_else(|| error(VfsErrorCode::Full, "the file does not fit"))?;
        {
            let mut b = self.base.borrow_mut();
            while b.parts.len() * PART < end {
                let mut p = Vec::new();
                p.try_reserve_exact(PART).map_err(|_| error(VfsErrorCode::Full, "no memory left"))?;
                p.resize(PART, 0);
                let n = b.parts.len();
                b.parts.push(p.into_boxed_slice());
                b.dirty.insert(n);
            }
            let mut at = 0;
            while at < buf.len() {
                let (n, skip) = ((from + at) / PART, (from + at) % PART);
                let take = (PART - skip).min(buf.len() - at);
                b.parts[n][skip..skip + take].copy_from_slice(&buf[at..at + take]);
                b.dirty.insert(n);
                at += take;
            }
            b.size = b.size.max(end);
        }
        self.wrote();
        Ok(())
    }

    fn truncate(&mut self, size: u64) -> VfsResult<()> {
        if self.read_only {
            return Err(error(VfsErrorCode::ReadOnly, "the file is read-only"));
        }
        {
            let mut b = self.base.borrow_mut();
            let size = size as usize;
            if size < b.size {
                let keep = size.div_ceil(PART);
                b.parts.truncate(keep);
                b.dirty.split_off(&keep);
                b.fewest = b.fewest.min(keep);
                if keep > 0 {
                    let tail = size - (keep - 1) * PART;
                    b.parts[keep - 1][tail..].fill(0);
                    b.dirty.insert(keep - 1);
                }
                b.size = size;
            }
        }
        self.wrote();
        Ok(())
    }

    fn sync(&mut self, _: SyncOptions) -> VfsResult<()> {
        Ok(())
    }

    fn size(&self) -> VfsResult<u64> {
        Ok(self.base.borrow().size as u64)
    }

    fn lock(&mut self, level: LockLevel) -> VfsResult<()> {
        if level <= self.lock {
            return Ok(());
        }
        let mut b = self.base.borrow_mut();
        let busy = || Err(error(VfsErrorCode::Busy, "another part of Folio is writing in it"));
        if self.lock == LockLevel::None {
            if b.writer >= LockLevel::Pending {
                return busy();
            }
            b.readers += 1;
            self.lock = LockLevel::Shared;
        }
        if level >= LockLevel::Reserved {
            if self.lock == LockLevel::Shared && b.writer != LockLevel::None {
                return busy();
            }
            b.writer = b.writer.max(level.min(LockLevel::Pending));
            self.lock = b.writer;
            if level == LockLevel::Exclusive {
                if b.readers > 1 {
                    return busy();
                }
                (b.writer, self.lock) = (level, level);
            }
        }
        Ok(())
    }

    fn unlock(&mut self, level: LockLevel) -> VfsResult<()> {
        if level >= self.lock {
            return Ok(());
        }
        let ended = self.lock >= LockLevel::Reserved;
        {
            let mut b = self.base.borrow_mut();
            if ended {
                b.writer = LockLevel::None;
            }
            if level == LockLevel::None {
                b.readers -= 1;
            }
        }
        self.lock = level;
        if ended {
            self.wrote();
        }
        Ok(())
    }

    fn check_reserved_lock(&self) -> VfsResult<bool> {
        Ok(self.base.borrow().writer != LockLevel::None)
    }
}

impl VfsStore for Files {
    type File = Handle;
    type AppData = Rc<Files>;

    fn open_file(files: &Rc<Files>, request: OpenRequest<'_>) -> VfsResult<OpenedFile<Handle>> {
        let options = request.options;
        let read_only = options.access() == OpenAccess::ReadOnly;
        let made = |kept| Rc::new(RefCell::new(Base::new(files.id(), kept)));
        let base = match request.filename {
            None => made(false),
            Some(name) => {
                let name = name.path();
                let mut all = files.by_name.borrow_mut();
                match all.get(name) {
                    Some(_) if options.exclusive() => return Err(error(VfsErrorCode::CantOpen, "the file is already there")),
                    Some(b) => b.clone(),
                    None if options.create() => {
                        let b = made(options.kind() == Some(FileKind::MainDb));
                        if b.borrow().kept {
                            files.renamed.borrow_mut().insert(b.borrow().id);
                        }
                        all.insert(name.into(), b.clone());
                        b
                    }
                    None => return Err(error(VfsErrorCode::CantOpen, "the file is not there")),
                }
            }
        };
        Ok(OpenedFile { file: Handle { files: files.clone(), base, lock: LockLevel::None, read_only }, access: options.access() })
    }

    fn close_file(files: &Rc<Files>, name: Option<&str>, mut file: Handle, options: OpenOptions) -> VfsResult<()> {
        file.unlock(LockLevel::None)?;
        if let Some(name) = name.filter(|_| options.delete_on_close()) {
            let mut all = files.by_name.borrow_mut();
            if all.get(name).is_some_and(|b| Rc::ptr_eq(b, &file.base)) {
                all.remove(name);
                files.forget(&file.base);
            }
        }
        Ok(())
    }

    fn access(files: &Rc<Files>, name: &str, _: AccessMode) -> VfsResult<bool> {
        Ok(files.by_name.borrow().contains_key(name))
    }

    fn full_pathname(_: &Rc<Files>, name: &str) -> VfsResult<String> {
        Ok(name.into())
    }

    fn delete_file(files: &Rc<Files>, name: &str, _: bool) -> VfsResult<()> {
        let Some(b) = files.by_name.borrow_mut().remove(name) else { return Err(error(VfsErrorCode::IoDeleteNoEntry, "the file is not there")) };
        files.forget(&b);
        files.ask();
        Ok(())
    }
}

struct Io;

impl SQLiteIoMethods for Io {
    type Store = Files;
}

struct Vfs;

impl SQLiteVfs<Io> for Vfs {
    type Os = dyn OsCallback;

    fn os(files: &Rc<Files>) -> &Self::Os {
        &files.os
    }

    const MAX_PATH_SIZE: std::ffi::c_int = 1024;
}

struct Pool(Rc<Files>);

impl Bases for Pool {
    fn contains(&self, name: &str) -> bool {
        self.0.by_name.borrow().contains_key(name)
    }

    fn remove(&self, name: &str) -> io::Result<bool> {
        let b = self.0.by_name.borrow_mut().remove(name);
        if let Some(b) = &b {
            self.0.forget(b);
            self.0.ask();
        }
        Ok(b.is_some())
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let mut all = self.0.by_name.borrow_mut();
        let b = all.remove(from).ok_or(io::ErrorKind::NotFound)?;
        self.0.renamed.borrow_mut().insert(b.borrow().id);
        if let Some(old) = all.insert(to.into(), b) {
            self.0.forget(&old);
        }
        self.0.ask();
        Ok(())
    }

    fn head(&self, name: &str) -> Option<Vec<u8>> {
        let all = self.0.by_name.borrow();
        let b = all.get(name)?.borrow();
        Some(b.parts.first().map(|p| p[..b.size.min(16)].to_vec()).unwrap_or_default())
    }

    fn size(&self, name: &str) -> u64 {
        self.0.by_name.borrow().get(name).map_or(0, |b| b.borrow().size as u64)
    }

    fn under(&self, dir: &str) -> Vec<String> {
        let start = format!("{dir}/");
        self.0.by_name.borrow().iter().filter(|(n, b)| b.borrow().kept && n.starts_with(&start)).map(|(n, _)| n.clone()).collect()
    }
}

// ---------------------------------------------------------------- the start

/// Another tab of this browser has the notebooks open.
#[derive(Debug)]
pub struct Taken;

impl std::fmt::Display for Taken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Folio is open in another tab")
    }
}

impl std::error::Error for Taken {}

/// Read this site's storage `name`. Fails with [`Taken`] if another tab has it.
pub async fn start(name: &str) -> Result<()> {
    if !claim(name).await.map_err(why)?.is_truthy() {
        bail!(Taken);
    }
    let files = Rc::new(Files {
        os: sqlite_wasm_rs::WasmOsCallback,
        by_name: Default::default(),
        gone: Default::default(),
        renamed: Default::default(),
        next: Cell::new(1),
        asked: Cell::new(false),
        saving: Cell::new(false),
        failed: Default::default(),
    });
    for f in Array::from(&open(name).await.map_err(why)?).iter().map(|v| Array::from(&v)) {
        let (Some(id), Some(name), Some(size)) = (f.get(0).as_f64(), f.get(1).as_string(), f.get(2).as_f64()) else { bail!("the browser's storage: a file with no name") };
        let mut b = Base { size: size as usize, fewest: usize::MAX, ..Base::new(id as u32, true) };
        for p in Array::from(&parts(id).await.map_err(why)?).iter().map(|v| Array::from(&v)) {
            let bytes = Uint8Array::new(&p.get(1)).to_vec();
            if p.get(0).as_f64() != Some(b.parts.len() as f64) || bytes.len() != PART {
                bail!("the browser's storage: a piece of a file is missing");
            }
            b.parts.push(bytes.into_boxed_slice());
        }
        if b.parts.len() * PART < b.size {
            bail!("the browser's storage: the end of a file is missing");
        }
        files.next.set(files.next.get().max(id as u32 + 1));
        files.by_name.borrow_mut().insert(name, Rc::new(RefCell::new(b)));
    }
    if let Some(bytes) = secrets().await.ok().filter(|v| !v.is_undefined()) {
        SECRETS.with(|s| *s.borrow_mut() = serde_json::from_slice(&Uint8Array::new(&bytes).to_vec()).unwrap_or_default());
    }
    // SAFETY: once per thread (`claim`), the name is static and nothing is ever taken away.
    unsafe {
        let data = VfsAppData::new(files.clone()).leak();
        let vfs = Box::into_raw(Box::new(Vfs::vfs(c"folio".as_ptr(), data)));
        if rusqlite::ffi::sqlite3_vfs_register(vfs.cast(), 1) != rusqlite::ffi::SQLITE_OK {
            bail!("SQLite did not take the browser's storage");
        }
    }
    let db = Connection::open(FILES)?;
    db.pragma_update(None, "journal_mode", "MEMORY")?;
    mount(db, Box::new(Pool(files.clone())))?;
    let f = files.clone();
    let asks = Closure::<dyn Fn() -> bool>::new(move || f.busy());
    guard(&asks);
    asks.forget();
    FILES_HERE.with(|h| *h.borrow_mut() = Some(files));
    Ok(())
}

/// Something written is not in the browser's storage yet.
pub fn busy() -> bool {
    (KEEPING.get() && !AWAY.get()) || FILES_HERE.with(|h| h.borrow().as_ref().is_some_and(|f| f.busy()))
}

/// Why the last change could not be saved (there is no space, or the browser does not let it).
pub fn failed() -> Option<String> {
    FILES_HERE.with(|h| h.borrow().as_ref().and_then(|f| f.failed.borrow().clone()))
}

/// Until everything written is in the browser's storage.
pub async fn saved() -> Result<()> {
    while busy() {
        if let Some(e) = failed() {
            bail!(e);
        }
        JsFuture::from(js_sys::Promise::new(&mut |ok, _| soon(&ok))).await.map_err(why)?;
    }
    Ok(())
}

/// This is somebody else's computer: what this site has in the browser is deleted, and from now on everything lives
/// only in this tab.
pub async fn forget() -> Result<()> {
    AWAY.set(true);
    // A transaction already on its way goes first: they are made one after another.
    erase().await.map_err(why)?;
    Ok(())
}

// ---------------------------------------------------------------- secrets

/// What a computer has in its keychain: here, encrypted with a key of the browser's own that no script can read.
pub fn secret(name: &str) -> Option<Vec<u8>> {
    SECRETS.with(|s| s.borrow().get(name).cloned())
}

/// Keep it, or forget it.
pub fn set_secret(name: &str, value: Option<&[u8]>) {
    SECRETS.with(|s| {
        let mut s = s.borrow_mut();
        match value {
            Some(v) => drop(s.insert(name.into(), v.to_vec())),
            None => drop(s.remove(name)),
        }
    });
    CHANGED.set(true);
    if AWAY.get() || KEEPING.replace(true) {
        return;
    }
    // One at a time: of two on their way, the older one could be the last to arrive.
    spawn_local(async move {
        while CHANGED.take() && !AWAY.get() {
            let all = SECRETS.with(|s| serde_json::to_vec(&*s.borrow()).unwrap_or_default());
            if let Err(e) = keep(&all).await {
                folio_log::error("store: the browser did not keep a key", &[("error", folio_log::err(&why(e)))]);
            }
        }
        KEEPING.set(false);
    });
}
