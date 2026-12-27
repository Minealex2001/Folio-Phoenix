//! `std::fs` for the browser: the part of it the store uses, over one SQLite database. Synchronous, like
//! the original. Tested on a computer against `std::fs` itself.
//!
//! The notebooks' databases are not in here but next to it (`web.rs`), where SQLite opens them by name. [`Bases`] is how this module sees them, so that asking whether a notebook
//! exists, or deleting it, is the same call as on a computer.
//!
//! Everything belongs to the thread that called [`mount`]: elsewhere there is no disk.

use std::cell::RefCell;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

/// Size of the pieces a file is kept in.
const PART: u64 = 64 * 1024;

/// The databases SQLite opens by name.
pub trait Bases {
    fn contains(&self, name: &str) -> bool;
    /// `false`: there was none with that name.
    fn remove(&self, name: &str) -> io::Result<bool>;
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;
    /// Its first 16 bytes.
    fn head(&self, _name: &str) -> Option<Vec<u8>> {
        None
    }
    fn size(&self, _name: &str) -> u64 {
        0
    }
    /// Those inside a folder, at any depth.
    fn under(&self, _dir: &str) -> Vec<String> {
        Vec::new()
    }
}

struct Disk {
    db: Connection,
    bases: Box<dyn Bases>,
}

thread_local! {
    static DISK: RefCell<Option<Disk>> = const { RefCell::new(None) };
}

/// Use `db` as this thread's disk.
pub fn mount(db: Connection, bases: Box<dyn Bases>) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS file(id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL UNIQUE, dir INTEGER NOT NULL, len INTEGER NOT NULL, ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS part(file INTEGER NOT NULL, n INTEGER NOT NULL, data BLOB NOT NULL, UNIQUE(file, n));",
    )?;
    DISK.with(|d| *d.borrow_mut() = Some(Disk { db, bases }));
    Ok(())
}

fn with<T>(f: impl FnOnce(&Disk) -> io::Result<T>) -> io::Result<T> {
    DISK.with(|d| f(d.borrow().as_ref().ok_or_else(|| io::Error::other("no disk in this thread"))?))
}

/// All or nothing.
fn change<T>(f: impl FnOnce(&Disk) -> io::Result<T>) -> io::Result<T> {
    with(|d| {
        let tx = d.db.unchecked_transaction().map_err(sql)?;
        let out = f(d)?;
        tx.commit().map_err(sql)?;
        Ok(out)
    })
}

fn sql(e: rusqlite::Error) -> io::Error {
    let full = matches!(&e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DiskFull);
    io::Error::new(if full { ErrorKind::StorageFull } else { ErrorKind::Other }, e)
}

fn missing() -> io::Error {
    ErrorKind::NotFound.into()
}

fn name(p: &Path) -> String {
    let n = p.components().collect::<PathBuf>().to_string_lossy().into_owned();
    // Its tests also run on Windows.
    if cfg!(windows) { n.replace('\\', "/") } else { n }
}

/// The names under a folder are those between these two.
fn under(dir: &str) -> (String, String) {
    (format!("{dir}/"), format!("{dir}0"))
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

struct Row {
    id: i64,
    dir: bool,
    len: u64,
    ms: i64,
}

impl Disk {
    fn row(&self, name: &str) -> io::Result<Option<Row>> {
        self.db
            .prepare_cached("SELECT id, dir, len, ms FROM file WHERE path = ?1")
            .and_then(|mut st| st.query_row([name], |r| Ok(Row { id: r.get(0)?, dir: r.get(1)?, len: r.get::<_, i64>(2)? as u64, ms: r.get(3)? })).optional())
            .map_err(sql)
    }

    fn add(&self, name: &str, dir: bool) -> io::Result<i64> {
        self.db.execute("INSERT INTO file(path, dir, len, ms) VALUES (?1, ?2, 0, ?3)", params![name, dir, now_ms()]).map_err(sql)?;
        Ok(self.db.last_insert_rowid())
    }

    /// A file goes inside a folder that exists (the root always does).
    fn has_parent(&self, p: &str) -> io::Result<()> {
        match Path::new(p).parent().map(name).filter(|d| !d.is_empty() && d != "/") {
            Some(d) if !self.row(&d)?.is_some_and(|r| r.dir) => Err(missing()),
            _ => Ok(()),
        }
    }

    fn drop_parts(&self, id: i64) -> io::Result<()> {
        self.db.execute("DELETE FROM part WHERE file = ?1", [id]).map(drop).map_err(sql)
    }

    fn drop_row(&self, id: i64) -> io::Result<()> {
        self.drop_parts(id)?;
        self.db.execute("DELETE FROM file WHERE id = ?1", [id]).map(drop).map_err(sql)
    }

    fn is_empty(&self, dir: &str) -> io::Result<bool> {
        let (a, b) = under(dir);
        self.db.query_row("SELECT NOT EXISTS(SELECT 1 FROM file WHERE path > ?1 AND path < ?2)", [a, b], |r| r.get(0)).map_err(sql).map(|empty: bool| empty && self.bases.under(dir).is_empty())
    }

    fn part(&self, id: i64, n: u64) -> io::Result<Vec<u8>> {
        self.db
            .prepare_cached("SELECT data FROM part WHERE file = ?1 AND n = ?2")
            .and_then(|mut st| st.query_row(params![id, n as i64], |r| r.get(0)).optional())
            .map(Option::unwrap_or_default)
            .map_err(sql)
    }

    fn len(&self, id: i64) -> io::Result<u64> {
        self.db
            .prepare_cached("SELECT len FROM file WHERE id = ?1")
            .and_then(|mut st| st.query_row([id], |r| r.get::<_, i64>(0)).optional())
            .map_err(sql)?
            .map(|n| n as u64)
            .ok_or_else(missing)
    }
}

/// An open file. Unlike on a computer, it stops working once the file is deleted.
#[derive(Debug)]
pub struct File {
    id: i64,
    pos: u64,
}

impl File {
    pub fn open(p: impl AsRef<Path>) -> io::Result<File> {
        with(|d| match d.row(&name(p.as_ref()))? {
            Some(r) if !r.dir => Ok(File { id: r.id, pos: 0 }),
            Some(_) => Err(ErrorKind::IsADirectory.into()),
            None => Err(missing()),
        })
    }

    /// Empties it if it was there.
    pub fn create(p: impl AsRef<Path>) -> io::Result<File> {
        let p = name(p.as_ref());
        change(|d| {
            let id = match d.row(&p)? {
                Some(r) if r.dir => return Err(ErrorKind::IsADirectory.into()),
                Some(r) => {
                    d.drop_parts(r.id)?;
                    d.db.execute("UPDATE file SET len = 0, ms = ?2 WHERE id = ?1", params![r.id, now_ms()]).map_err(sql)?;
                    r.id
                }
                None => {
                    d.has_parent(&p)?;
                    d.add(&p, false)?
                }
            };
            Ok(File { id, pos: 0 })
        })
    }

    /// Every write is already in the database; this makes sure the browser has kept it.
    pub fn sync_all(&self) -> io::Result<()> {
        with(|d| d.db.query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).map_err(sql))
    }
}

impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = with(|d| {
            let left = d.len(self.id)?.saturating_sub(self.pos);
            let at = (self.pos % PART) as usize;
            let n = (buf.len() as u64).min(left).min(PART - at as u64) as usize;
            if n > 0 {
                let part = d.part(self.id, self.pos / PART)?;
                buf[..n].copy_from_slice(part.get(at..at + n).ok_or(ErrorKind::UnexpectedEof)?);
            }
            Ok(n)
        })?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Write for File {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = change(|d| {
            let len = d.len(self.id)?;
            if self.pos > len {
                return Err(io::Error::new(ErrorKind::InvalidInput, "writing past the end"));
            }
            let at = (self.pos % PART) as usize;
            let n = buf.len().min(PART as usize - at);
            let mut part = if at == 0 && self.pos + n as u64 >= len { Vec::new() } else { d.part(self.id, self.pos / PART)? };
            part.resize(part.len().max(at + n), 0);
            part[at..at + n].copy_from_slice(&buf[..n]);
            d.db.prepare_cached("INSERT INTO part(file, n, data) VALUES (?1, ?2, ?3) ON CONFLICT(file, n) DO UPDATE SET data = excluded.data")
                .and_then(|mut st| st.execute(params![self.id, (self.pos / PART) as i64, part]))
                .map_err(sql)?;
            d.db.prepare_cached("UPDATE file SET len = ?2, ms = ?3 WHERE id = ?1")
                .and_then(|mut st| st.execute(params![self.id, len.max(self.pos + n as u64) as i64, now_ms()]))
                .map_err(sql)?;
            Ok(n)
        })?;
        self.pos += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (from, by) = match to {
            SeekFrom::Start(n) => (n, 0),
            SeekFrom::Current(n) => (self.pos, n),
            SeekFrom::End(n) => (with(|d| d.len(self.id))?, n),
        };
        self.pos = from.checked_add_signed(by).ok_or(ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

/// Only for writing: over a file that exists or, with `create_new`, one that does not.
#[derive(Debug, Default)]
pub struct OpenOptions {
    new: bool,
}

impl OpenOptions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn write(&mut self, _: bool) -> &mut Self {
        self
    }
    /// For files that are only read as well: one that can be written can be read.
    pub fn read(&mut self, _: bool) -> &mut Self {
        self
    }
    pub fn create_new(&mut self, yes: bool) -> &mut Self {
        self.new = yes;
        self
    }
    pub fn open(&self, p: impl AsRef<Path>) -> io::Result<File> {
        match self.new {
            true if metadata(&p).is_ok() => Err(ErrorKind::AlreadyExists.into()),
            true => File::create(p),
            false => File::open(p),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Metadata {
    dir: bool,
    len: u64,
    ms: i64,
}

impl Metadata {
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_file(&self) -> bool {
        !self.dir
    }
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    pub fn modified(&self) -> io::Result<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_millis(self.ms.max(0) as u64))
    }
}

pub fn metadata(p: impl AsRef<Path>) -> io::Result<Metadata> {
    let p = name(p.as_ref());
    with(|d| match d.row(&p)? {
        Some(r) => Ok(Metadata { dir: r.dir, len: r.len, ms: r.ms }),
        None if d.bases.contains(&p) => Ok(Metadata { dir: false, len: d.bases.size(&p), ms: 0 }),
        None => Err(missing()),
    })
}

/// The first 16 bytes of a notebook's database.
pub(crate) fn base_head(p: &Path) -> Option<Vec<u8>> {
    with(|d| Ok(d.bases.head(&name(p)))).ok()?
}

/// (There are no links here.)
pub fn symlink_metadata(p: impl AsRef<Path>) -> io::Result<Metadata> {
    metadata(p)
}

pub fn read(p: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    File::open(p)?.read_to_end(&mut out)?;
    Ok(out)
}

pub fn read_to_string(p: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(read(p)?).map_err(|_| ErrorKind::InvalidData.into())
}

pub fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    File::create(p)?.write_all(bytes.as_ref())
}

pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<u64> {
    let mut r = File::open(from)?;
    io::copy(&mut r, &mut File::create(to)?)
}

pub fn create_dir_all(p: impl AsRef<Path>) -> io::Result<()> {
    let p = p.as_ref().components().collect::<PathBuf>();
    change(|d| {
        let mut all: Vec<_> = p.ancestors().map(name).filter(|a| !a.is_empty() && a != "/").collect();
        all.reverse();
        for a in all {
            match d.row(&a)? {
                Some(r) if r.dir => {}
                Some(_) => return Err(ErrorKind::AlreadyExists.into()),
                None => drop(d.add(&a, true)?),
            }
        }
        Ok(())
    })
}

/// Fails if it is there.
pub fn create_dir(p: impl AsRef<Path>) -> io::Result<()> {
    let p = name(p.as_ref());
    change(|d| {
        if d.row(&p)?.is_some() || d.bases.contains(&p) {
            return Err(ErrorKind::AlreadyExists.into());
        }
        d.has_parent(&p)?;
        d.add(&p, true).map(drop)
    })
}

/// With all there is inside.
pub fn remove_dir_all(p: impl AsRef<Path>) -> io::Result<()> {
    let p = name(p.as_ref());
    change(|d| {
        let Some(r) = d.row(&p)? else { return Err(missing()) };
        if !r.dir {
            return Err(ErrorKind::NotADirectory.into());
        }
        for base in d.bases.under(&p) {
            d.bases.remove(&base)?;
        }
        let (a, b) = under(&p);
        d.db.execute("DELETE FROM part WHERE file IN (SELECT id FROM file WHERE path > ?1 AND path < ?2)", [&a, &b]).map_err(sql)?;
        d.db.execute("DELETE FROM file WHERE path > ?1 AND path < ?2", [&a, &b]).map_err(sql)?;
        d.drop_row(r.id)
    })
}

pub fn remove_file(p: impl AsRef<Path>) -> io::Result<()> {
    let p = name(p.as_ref());
    change(|d| match d.row(&p)? {
        Some(r) if r.dir => Err(ErrorKind::IsADirectory.into()),
        Some(r) => d.drop_row(r.id),
        None if d.bases.remove(&p)? => Ok(()),
        None => Err(missing()),
    })
}

pub fn remove_dir(p: impl AsRef<Path>) -> io::Result<()> {
    let p = name(p.as_ref());
    change(|d| match d.row(&p)? {
        Some(r) if !r.dir => Err(ErrorKind::NotADirectory.into()),
        Some(_) if !d.is_empty(&p)? => Err(ErrorKind::DirectoryNotEmpty.into()),
        Some(r) => d.drop_row(r.id),
        None => Err(missing()),
    })
}

/// Replaces a file that is in the way, as on a computer.
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (name(from.as_ref()), name(to.as_ref()));
    change(|d| {
        let Some(r) = d.row(&from)? else {
            return if d.bases.contains(&from) { d.bases.rename(&from, &to) } else { Err(missing()) };
        };
        if from == to {
            return Ok(());
        }
        d.has_parent(&to)?;
        match d.row(&to)? {
            Some(t) if t.dir && !r.dir => return Err(ErrorKind::IsADirectory.into()),
            Some(t) if !t.dir && r.dir => return Err(ErrorKind::NotADirectory.into()),
            Some(t) if t.dir && !d.is_empty(&to)? => return Err(ErrorKind::DirectoryNotEmpty.into()),
            Some(t) => d.drop_row(t.id)?,
            None => {}
        }
        d.db.execute("UPDATE file SET path = ?2 WHERE id = ?1", params![r.id, to]).map_err(sql)?;
        if r.dir {
            let (a, b) = under(&from);
            d.db.execute("UPDATE file SET path = ?1 || substr(path, length(?2) + 1) WHERE path > ?3 AND path < ?4", params![to, from, a, b]).map_err(sql)?;
            for base in d.bases.under(&from) {
                d.bases.rename(&base, &format!("{to}{}", &base[from.len()..]))?;
            }
        }
        Ok(())
    })
}

#[derive(Debug, Clone)]
pub struct DirEntry {
    path: PathBuf,
    dir: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct FileType(bool);

impl FileType {
    pub fn is_dir(&self) -> bool {
        self.0
    }
    pub fn is_file(&self) -> bool {
        !self.0
    }
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }
    pub fn file_name(&self) -> std::ffi::OsString {
        self.path.file_name().unwrap_or_default().to_owned()
    }
    pub fn file_type(&self) -> io::Result<FileType> {
        Ok(FileType(self.dir))
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        metadata(&self.path)
    }
}

/// What is directly inside a folder.
pub fn read_dir(p: impl AsRef<Path>) -> io::Result<std::vec::IntoIter<io::Result<DirEntry>>> {
    let p = name(p.as_ref());
    with(|d| {
        if !d.row(&p)?.is_some_and(|r| r.dir) {
            return Err(missing());
        }
        let (a, b) = under(&p);
        let mut st = d.db.prepare_cached("SELECT path, dir FROM file WHERE path > ?1 AND path < ?2 AND instr(substr(path, length(?1) + 1), '/') = 0 ORDER BY path").map_err(sql)?;
        let all = st.query_map([a, b], |r| Ok(DirEntry { path: r.get::<_, String>(0)?.into(), dir: r.get(1)? })).map_err(sql)?;
        let mut all: Vec<_> = all.map(|e| e.map_err(sql)).collect();
        all.extend(d.bases.under(&p).into_iter().filter(|n| !n[p.len() + 1..].contains('/')).map(|n| Ok(DirEntry { path: n.into(), dir: false })));
        Ok(all.into_iter())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Names(Rc<RefCell<Vec<String>>>);
    impl Bases for Names {
        fn contains(&self, name: &str) -> bool {
            self.0.borrow().iter().any(|n| n == name)
        }
        fn remove(&self, name: &str) -> io::Result<bool> {
            let had = self.contains(name);
            self.0.borrow_mut().retain(|n| n != name);
            Ok(had)
        }
        fn rename(&self, from: &str, to: &str) -> io::Result<()> {
            self.remove(from)?;
            self.0.borrow_mut().push(to.into());
            Ok(())
        }
    }

    fn disk() -> Names {
        let names = Names::default();
        mount(Connection::open_in_memory().unwrap(), Box::new(names.clone())).unwrap();
        names
    }

    /// The same steps on both, and what each one answered.
    macro_rules! steps {
        ($fs:path, $root:expr) => {{
            use $fs as fs;
            let root: &Path = $root;
            let at = |s: &str| root.join(s);
            let mut out: Vec<String> = Vec::new();
            macro_rules! say {
                ($e:expr) => {
                    out.push(match $e {
                        Ok(v) => format!("{v:?}"),
                        Err(e) => format!("{:?}", io::Error::from(e).kind()),
                    })
                };
            }
            say!(fs::write(at("a/b/f"), b"x"));
            say!(fs::create_dir_all(at("a/b")));
            say!(fs::create_dir_all(at("a/b/")));
            say!(fs::read(at("a/b/f")));
            say!(fs::write(at("a/b/f"), b"hola"));
            say!(fs::read(at("a/./b/f")));
            say!(fs::metadata(at("a/b/f")).map(|m| (m.len(), m.is_file(), m.is_dir())));
            say!(fs::metadata(at("a/b")).map(|m| (m.is_file(), m.is_dir())));
            say!(fs::metadata(at("a/no")).map(|m| m.len()));
            say!(fs::create_dir_all(at("a/b/f")));
            say!(fs::File::open(at("nope")).map(drop));
            say!(fs::remove_dir(at("a/b")));
            say!(fs::remove_dir(at("nope")));
            say!(fs::remove_file(at("nope")));
            say!(fs::rename(at("nope"), at("x")));
            say!(fs::rename(at("a/b/f"), at("no/x")));
            // Long, over several pieces, written in uneven steps and read from the middle.
            let long: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
            let mut f = fs::File::create(at("a/long")).unwrap();
            for c in long.chunks(70_001) {
                f.write_all(c).unwrap();
            }
            f.sync_all().unwrap();
            say!(f.seek(SeekFrom::Start(65_530)));
            f.write_all(&[9; 20]).unwrap();
            drop(f);
            let mut want = long;
            want[65_530..65_550].fill(9);
            assert!(fs::read(at("a/long")).unwrap() == want);
            let mut f = fs::File::open(at("a/long")).unwrap();
            say!(f.seek(SeekFrom::End(-5)));
            let mut end = Vec::new();
            say!(f.read_to_end(&mut end));
            say!(Ok::<_, io::Error>(end));
            say!(f.seek(SeekFrom::Current(-100_000)));
            let mut some = [0; 40_000];
            f.read_exact(&mut some).unwrap();
            assert!(some[..] == want[200_000..240_000]);
            say!(f.seek(SeekFrom::Start(400_000)));
            say!(f.read(&mut some));
            say!(f.seek(SeekFrom::Current(-900_000)));
            let mut f = fs::OpenOptions::new().write(true).open(at("a/long")).unwrap();
            f.write_all(&[0; 70_000]).unwrap();
            want[..70_000].fill(0);
            assert!(fs::read(at("a/long")).unwrap() == want);
            let mut f = fs::OpenOptions::new();
            f.write(true).create_new(true);
            say!(f.open(at("a/long")).map(drop));
            say!(f.open(at("a/new")).and_then(|mut f| f.write_all(b"\xffno text")));
            say!(fs::read_to_string(at("a/new")));
            say!(fs::remove_file(at("a/new")));
            // Copies, replacements and whole folders.
            say!(fs::copy(at("a/long"), at("a/b/copy")));
            say!(fs::copy(at("nope"), at("a/b/none")));
            say!(fs::rename(at("a/long"), at("a/b/f")));
            assert!(fs::read(at("a/b/f")).unwrap() == want);
            say!(fs::create_dir_all(at("a/bc/d")));
            say!(fs::write(at("a/bc/d/ñ%_"), b"1"));
            say!(fs::rename(at("a"), at("z")));
            say!(fs::read(at("z/bc/d/ñ%_")));
            say!(fs::read(at("a/bc/d/ñ%_")));
            say!(fs::rename(at("z/b"), at("z/bc")));
            say!(fs::rename(at("z/b/f"), at("z/bc")));
            let mut names: Vec<_> = fs::read_dir(at("z/b")).unwrap().flatten().map(|e| (e.path().strip_prefix(root).unwrap().to_owned(), e.file_name(), e.file_type().unwrap().is_file())).collect();
            names.sort();
            say!(Ok::<_, io::Error>(names));
            let mut names: Vec<_> = fs::read_dir(at("z")).unwrap().flatten().map(|e| (e.file_name(), e.file_type().unwrap().is_dir())).collect();
            names.sort();
            say!(Ok::<_, io::Error>(names));
            say!(fs::read_dir(at("nope")).map(drop));
            say!(fs::remove_file(at("z/b/f")));
            say!(fs::remove_file(at("z/b/copy")));
            say!(fs::remove_dir(at("z/b")));
            say!(fs::metadata(at("z/b")).map(|m| m.len()));
            say!(fs::write(at("empty"), b""));
            say!(fs::read(at("empty")));
            out
        }};
    }

    #[test]
    #[cfg(unix)] // the codes of some mistakes are others on Windows
    fn it_answers_as_a_computer_does() {
        disk();
        let dir = tempfile::tempdir().unwrap();
        let real = steps!(std::fs, dir.path());
        let ours = steps!(super, Path::new(""));
        assert_eq!(ours, real);
        with(|d| {
            let (parts, orphans): (i64, i64) = d.db.query_row("SELECT count(*), coalesce(sum(file NOT IN (SELECT id FROM file)), 0) FROM part", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            assert_eq!((parts, orphans), (1, 0), "nothing left of deleted files");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_notebooks_database_is_a_file_too() {
        let names = disk();
        names.0.borrow_mut().push("n/x.folio".into());
        assert!(metadata("n/x.folio").unwrap().is_file());
        rename("n/x.folio", "n/y.folio").unwrap();
        assert!(metadata("n/x.folio").is_err());
        remove_file("n/y.folio").unwrap();
        assert_eq!(remove_file("n/y.folio").unwrap_err().kind(), ErrorKind::NotFound);
    }

    #[test]
    fn another_thread_has_no_disk() {
        disk();
        write("f", b"1").unwrap();
        let f = File::open("f").unwrap();
        std::thread::spawn(move || {
            let mut f = f;
            assert!(f.read(&mut [0; 1]).is_err());
            assert!(read("f").is_err());
        })
        .join()
        .unwrap();
    }
}
