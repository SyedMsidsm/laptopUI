//! Every file name on the laptop, in a list on disk. No file is ever opened, folders are only listed.
//!
//! names.bin: one block per folder: id, bytes used (its kind in the top two bits), room, then entries: 0 (file) or 1 and the id (folder), length, name.
//! dirs.bin: 12 bytes per folder: the folder it is in, where its name stands, where its block stands.
//! names.txt: what the list covers and how far Windows' diary was read. It is gone while the list changes, so a list that was cut off is never used.
use crate::{
    find::{self, FILE, Hit, MOST, Query, REST},
    safety,
};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    fs::{File, OpenOptions},
    io::{BufWriter, Write},
    os::windows::{fs::FileExt, process::CommandExt},
    path::PathBuf,
    process::{Child, Command},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU32, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::DeviceIoControl, Threading::*},
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::*,
};

const HEAD: usize = 12;
const NONE: u32 = u32::MAX;
const OWN: u32 = 0;
const OTHER: u32 = 1;
/// node_modules, .git, build output and caches: half of all files, shown last.
const JUNK: u32 = 2;
/// Only holds the way to your own folder. Never listed.
const WAY: u32 = 3;

fn file(n: &str) -> PathBuf {
    #[cfg(test)]
    if let Some(p) = tests::PLACE.get() {
        return p.0.join(n);
    }
    safety::home().join(n)
}
fn word(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(NONE, |x| u32::from_le_bytes(x.try_into().unwrap()))
}

struct Entry<'a> {
    dir: Option<u32>,
    name: &'a [u8],
}
/// The entries of one block. Stops at anything that does not fit, so a damaged list can only be too short.
struct Entries<'a>(&'a [u8], usize);
impl<'a> Iterator for Entries<'a> {
    type Item = Entry<'a>;
    fn next(&mut self) -> Option<Entry<'a>> {
        let (b, p) = (self.0, self.1);
        let dir = match b.get(p)? {
            0 => None,
            1 => Some(word(b, p + 1)),
            _ => return None,
        };
        let at = p + if dir.is_some() { 5 } else { 1 };
        let n = u16::from_le_bytes(b.get(at..at + 2)?.try_into().unwrap()) as usize;
        let name = b.get(at + 2..at + 2 + n)?;
        self.1 = at + 2 + n;
        Some(Entry { dir, name })
    }
}
fn add(b: &mut Vec<u8>, dir: Option<u32>, name: &str) -> usize {
    match dir {
        Some(d) => {
            b.push(1);
            b.extend(d.to_le_bytes())
        }
        None => b.push(0),
    }
    let at = b.len();
    b.extend((name.len() as u16).to_le_bytes());
    b.extend(name.as_bytes());
    at
}

/// Folders full of files that programs made for themselves. The name in small letters.
pub fn junk(n: &str) -> bool {
    matches!(
        n,
        "node_modules"
            | ".git"
            | ".gradle"
            | "cache"
            | ".cache"
            | "__pycache__"
            | "site-packages"
            | "anaconda3"
            | "miniconda3"
            | "venv"
            | ".venv"
            | ".cargo"
            | ".rustup"
            | "$recycle.bin"
    )
}
/// Your own files, the rest, or things no one looks for.
fn kind(up: u32, folder: &str, name: &str, own: &str) -> u32 {
    let n = name.to_lowercase();
    if up == JUNK || junk(&n) || matches!(n.as_str(), "target" | "build") && up == OWN {
        return JUNK;
    }
    let path = format!("{folder}\\{name}");
    if path.eq_ignore_ascii_case(own) {
        return OWN;
    }
    if up == OWN {
        let top = folder.eq_ignore_ascii_case(own) || folder.len() == 2;
        if top
            && (n == "appdata"
                || n.starts_with('.')
                || n == "windows"
                || n.starts_with("program files")
                || n == "programdata")
        {
            return OTHER;
        }
    }
    up
}
fn own() -> String {
    #[cfg(test)]
    if let Some(p) = tests::PLACE.get() {
        return p.1.clone();
    }
    env::var("USERPROFILE").unwrap_or_default()
}
fn long(p: &str) -> HSTRING {
    HSTRING::from(format!("\\\\?\\{p}"))
}
/// What is in a folder: names, and which of them are folders. None: not allowed or gone.
fn list(path: &str) -> Option<Vec<(bool, String)>> {
    unsafe {
        let mut d = WIN32_FIND_DATAW::default();
        let h = FindFirstFileExW(
            &long(&format!("{path}\\*")),
            FindExInfoBasic,
            (&raw mut d).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
        .ok()?;
        let mut v = vec![];
        loop {
            let n = &d.cFileName[..d.cFileName.iter().position(|c| *c == 0).unwrap_or(260)];
            if n != [46] && n != [46, 46] {
                let is = |a: FILE_FLAGS_AND_ATTRIBUTES| d.dwFileAttributes & a.0 != 0;
                // Links lead to folders that are listed anyway, or in circles.
                let link = is(FILE_ATTRIBUTE_REPARSE_POINT)
                    && matches!(d.dwReserved0, 0xA000_0003 | 0xA000_000C);
                v.push((
                    is(FILE_ATTRIBUTE_DIRECTORY) && !link,
                    String::from_utf16_lossy(n),
                ))
            }
            if FindNextFileW(h, &mut d).is_err() {
                break;
            }
        }
        let _ = FindClose(h);
        Some(v)
    }
}
fn drives() -> Vec<String> {
    (b'A'..=b'Z')
        .map(|c| format!("{}:", c as char))
        .filter(|r| unsafe { GetDriveTypeW(&HSTRING::from(format!("{r}\\"))) } == 3)
        .collect()
}

// ---- The first listing, in a program of its own
struct Out {
    f: BufWriter<File>,
    at: u64,
    dirs: Vec<[u32; 3]>,
}
impl Out {
    fn put(&mut self, id: u32, kind: u32, b: &[u8], dirs: &[(u32, usize)]) -> std::io::Result<()> {
        let start = self.at as u32;
        let i = id as usize;
        if self.dirs.len() <= i {
            self.dirs.resize(i + 1, [0, NONE, NONE])
        }
        self.dirs[i][2] = start;
        for (c, p) in dirs {
            let c = *c as usize;
            if self.dirs.len() <= c {
                self.dirs.resize(c + 1, [0, NONE, NONE])
            }
            self.dirs[c][0] = id;
            self.dirs[c][1] = start + (HEAD + p) as u32
        }
        for x in [id, b.len() as u32 | kind << 30, b.len() as u32] {
            self.f.write_all(&x.to_le_bytes())?
        }
        self.f.write_all(b)?;
        self.at += (HEAD + b.len()) as u64;
        Ok(())
    }
}
/// Lists everything, calmly: Windows lets every other program go first. `everything`: else only your own files.
pub fn walk(everything: bool) -> std::io::Result<()> {
    let (own, next) = (own(), AtomicU32::new(1));
    let diary: Vec<_> = drives()
        .into_iter()
        .map(|d| {
            let j = Diary::open(&d).map_or((0, 0), |j| (j.id, j.next));
            (d, j)
        })
        .collect();
    let out = Mutex::new(Out {
        f: BufWriter::with_capacity(1 << 20, File::create(file("names.new"))?),
        at: 0,
        dirs: vec![],
    });
    // Your own folder comes first in the list. The folders on the way to it get their numbers now.
    let parts: Vec<&str> = own.split('\\').collect();
    let mut way: HashMap<(u32, String), u32> = HashMap::new();
    let (mut up, mut first) = (0, (0, String::new()));
    for (i, p) in parts.iter().enumerate() {
        let id = next.fetch_add(1, Relaxed);
        way.insert((up, p.to_lowercase()), id);
        up = id;
        first = (id, parts[..=i].join("\\"))
    }
    let (mut b, mut at, mut rest) = (vec![], vec![], vec![]);
    for (d, _) in &diary {
        let on_way = way.get(&(0, d.to_lowercase())).copied();
        if !everything && on_way.is_none() {
            continue;
        }
        let id = on_way.unwrap_or_else(|| next.fetch_add(1, Relaxed));
        at.push((id, add(&mut b, Some(id), d)));
        rest.push((id, if on_way.is_some() { OTHER } else { OWN }, d.clone()))
    }
    out.lock().unwrap().put(0, WAY, &b, &at)?;
    if !everything {
        for (i, p) in parts.iter().enumerate().skip(1) {
            let id = |n: usize| *way.values().find(|v| **v == n as u32 + 1).unwrap();
            let mut b = vec![];
            let at = add(&mut b, Some(id(i)), p);
            out.lock()
                .unwrap()
                .put(id(i - 1), WAY, &b, &[(id(i), at)])?;
        }
        rest.clear()
    }
    let failed = Mutex::new(None);
    for seeds in [vec![(first.0, OWN, first.1.clone())], rest] {
        let n = seeds.len();
        let work = Mutex::new((seeds, n));
        let more = Condvar::new();
        thread::scope(|s| {
            // Two at once: more would be done sooner, but the fan would tell.
            for _ in 0..2 {
                s.spawn(|| {
                    let _ = unsafe {
                        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN)
                    };
                    let (mut b, mut at, mut found) = (vec![], vec![], vec![]);
                    loop {
                        let (id, k, path) = {
                            let mut w = work.lock().unwrap();
                            loop {
                                if let Some(x) = w.0.pop() {
                                    break x;
                                }
                                if w.1 == 0 {
                                    return;
                                }
                                w = more.wait(w).unwrap()
                            }
                        };
                        b.clear();
                        at.clear();
                        for (dir, name) in list(&path).unwrap_or_default() {
                            if !dir {
                                add(&mut b, None, &name);
                                continue;
                            }
                            let kc = kind(k, &path, &name, &own);
                            if !everything && kc != OWN {
                                continue;
                            }
                            let on = way.get(&(id, name.to_lowercase())).copied();
                            let c = on.unwrap_or_else(|| next.fetch_add(1, Relaxed));
                            at.push((c, add(&mut b, Some(c), &name)));
                            // Your own folder was listed first.
                            if on.is_none_or(|c| c != first.0) {
                                found.push((c, kc, format!("{path}\\{name}")))
                            }
                        }
                        if let Err(e) = out.lock().unwrap().put(id, k, &b, &at) {
                            *failed.lock().unwrap() = Some(e)
                        }
                        let mut w = work.lock().unwrap();
                        w.1 += found.len();
                        w.1 -= 1;
                        w.0.append(&mut found);
                        drop(w);
                        more.notify_all()
                    }
                });
            }
        })
    }
    if let Some(e) = failed.into_inner().unwrap() {
        return Err(e);
    }
    let mut o = out.into_inner().unwrap();
    o.f.flush()?;
    let d: Vec<u8> = o
        .dirs
        .iter()
        .flatten()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    fs::write(file("dirs.new"), &d)?;
    let m = Meta {
        everything,
        size: o.at,
        drives: diary
            .into_iter()
            .filter(|(d, _)| everything || own.to_uppercase().starts_with(d.as_str()))
            .map(|(d, (id, at))| (d, id, at))
            .collect(),
    };
    fs::write(file("names.txt.new"), m.text())
}
/// The new list takes the place of the old one.
fn take() -> std::io::Result<()> {
    let _ = fs::remove_file(file("names.txt"));
    for (a, b) in [
        ("names.new", "names.bin"),
        ("dirs.new", "dirs.bin"),
        ("names.txt.new", "names.txt"),
    ] {
        fs::rename(file(a), file(b))?
    }
    Ok(())
}
fn forget() {
    for f in [
        "names.txt",
        "names.bin",
        "dirs.bin",
        "names.txt.new",
        "names.new",
        "dirs.new",
    ] {
        let _ = fs::remove_file(file(f));
    }
}

#[derive(Clone, PartialEq, Debug)]
struct Meta {
    everything: bool,
    /// How big the list was when it was new.
    size: u64,
    drives: Vec<(String, u64, u64)>,
}
impl Meta {
    fn text(&self) -> String {
        let mut s = format!(
            "quanta names 1\n{}\n{}\n",
            if self.everything { "all" } else { "own" },
            self.size
        );
        for (d, id, at) in &self.drives {
            s += &format!("{d} {id} {at}\n")
        }
        s
    }
    fn parse(s: &str) -> Option<Meta> {
        let mut l = s.lines();
        if l.next()? != "quanta names 1" {
            return None;
        }
        Some(Meta {
            everything: l.next()? == "all",
            size: l.next()?.parse().ok()?,
            drives: l
                .map(|x| {
                    let mut p = x.split(' ');
                    Some((
                        p.next()?.into(),
                        p.next()?.parse().ok()?,
                        p.next()?.parse().ok()?,
                    ))
                })
                .collect::<Option<_>>()?,
        })
    }
    fn load() -> Option<Meta> {
        Meta::parse(&fs::read_to_string(file("names.txt")).ok()?)
    }
}

// ---- Windows' own diary of changed folders
struct Diary {
    h: HANDLE,
    id: u64,
    first: u64,
    next: u64,
}
impl Diary {
    fn open(drive: &str) -> Option<Diary> {
        unsafe {
            let h = CreateFileW(
                &HSTRING::from(format!("\\\\.\\{drive}")),
                FILE_TRAVERSE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
            .ok()?;
            let mut d = Diary {
                h,
                id: 0,
                first: 0,
                next: 0,
            };
            let mut j = [0u64; 10];
            let mut got = 0;
            DeviceIoControl(
                h,
                0x900F4,
                None,
                0,
                Some(j.as_mut_ptr().cast()),
                80,
                Some(&mut got),
                None,
            )
            .ok()?;
            (d.id, d.first, d.next) = (j[0], j[1], j[2]);
            Some(d)
        }
    }
    /// The folders in which something was made, deleted or renamed since then. None: the diary does not go back that far.
    fn since(&self, id: u64, from: u64) -> Option<(HashSet<u64>, u64)> {
        if id != self.id || from < self.first || from > self.next {
            return None;
        }
        let (mut at, mut found) = (from, HashSet::new());
        let mut buf = vec![0u64; 1 << 15];
        loop {
            let ask = [at, 0x3300, 0, 0, self.id];
            let mut got = 0;
            unsafe {
                DeviceIoControl(
                    self.h,
                    0x903AB,
                    Some(ask.as_ptr().cast()),
                    40,
                    Some(buf.as_mut_ptr().cast()),
                    1 << 18,
                    Some(&mut got),
                    None,
                )
                .ok()?
            };
            let b = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), got as usize) };
            let next = if got >= 8 { buf[0] } else { at };
            let mut o = 8;
            while o + 60 <= b.len() {
                let n = word(b, o) as usize;
                if n == 0 {
                    break;
                }
                found.insert(u64::from_le_bytes(b[o + 16..o + 24].try_into().unwrap()));
                o += n
            }
            if got <= 8 || next == at {
                return Some((found, next.max(at)));
            }
            at = next
        }
    }
    /// From the number of a folder to its path. None: gone or not allowed.
    fn path(&self, folder: u64) -> Option<String> {
        unsafe {
            let d = FILE_ID_DESCRIPTOR {
                dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
                Type: FileIdType,
                Anonymous: FILE_ID_DESCRIPTOR_0 {
                    FileId: folder as i64,
                },
            };
            let h = OpenFileById(
                self.h,
                &d,
                FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                FILE_FLAG_BACKUP_SEMANTICS,
            )
            .ok()?;
            let mut b = [0u16; 4096];
            let n = GetFinalPathNameByHandleW(h, &mut b, GETFINALPATHNAMEBYHANDLE_FLAGS(0));
            let _ = CloseHandle(h);
            let s = String::from_utf16_lossy(b.get(..n as usize)?);
            Some(s.strip_prefix("\\\\?\\")?.trim_end_matches('\\').into())
        }
    }
}
impl Drop for Diary {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.h) };
    }
}

// ---- The list in use
#[derive(Default, Clone)]
pub struct Found {
    pub own: Vec<Hit>,
    pub rest: Vec<Hit>,
    pub counts: [usize; 2],
    /// The first list is not ready yet, so nothing could be found.
    pub early: bool,
}
struct Names {
    f: File,
    d: File,
    /// Where new blocks and new folders go.
    end: u64,
    folders: u32,
    own: String,
    everything: bool,
}
impl Names {
    fn open(everything: bool) -> std::io::Result<Names> {
        let o = |n| OpenOptions::new().read(true).write(true).open(file(n));
        let (f, d) = (o("names.bin")?, o("dirs.bin")?);
        Ok(Names {
            end: f.metadata()?.len(),
            folders: (d.metadata()?.len() / 12) as u32,
            f,
            d,
            own: own(),
            everything,
        })
    }
    fn dir(&self, id: u32) -> [u32; 3] {
        let mut b = [0xFFu8; 12];
        if self.d.seek_read(&mut b, id as u64 * 12).unwrap_or(0) < 12 {
            return [0, NONE, NONE];
        }
        [word(&b, 0), word(&b, 4), word(&b, 8)]
    }
    fn set_dir(&self, id: u32, v: [u32; 3]) -> std::io::Result<()> {
        let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.d.seek_write(&b, id as u64 * 12).map(|_| ())
    }
    /// A block: its kind, its room and its entries.
    fn block(&self, at: u32) -> Option<(u32, u32, Vec<u8>)> {
        let mut h = [0u8; HEAD];
        self.f.seek_read(&mut h, at as u64).ok()?;
        let (used, room) = (word(&h, 4) & 0x3FFF_FFFF, word(&h, 8));
        if at == NONE || used > room || at as u64 + used as u64 > self.end {
            return None;
        }
        let mut b = vec![0u8; used as usize];
        let mut n = 0;
        while n < b.len() {
            match self
                .f
                .seek_read(&mut b[n..], (at as usize + HEAD + n) as u64)
            {
                Ok(0) | Err(_) => return None,
                Ok(k) => n += k,
            }
        }
        Some((word(&h, 4) >> 30, room, b))
    }
    fn path(&self, mut id: u32, name: &str) -> Option<String> {
        let mut s = name.to_string();
        for _ in 0..200 {
            if id == 0 {
                return Some(s);
            }
            let [up, at, _] = self.dir(id);
            let mut l = [0u8; 2];
            if at == NONE || self.f.seek_read(&mut l, at as u64).ok()? < 2 {
                return None;
            }
            let mut b = vec![0u8; u16::from_le_bytes(l) as usize];
            self.f.seek_read(&mut b, at as u64 + 2).ok()?;
            s = format!("{}\\{s}", std::str::from_utf8(&b).ok()?);
            id = up
        }
        None
    }
    fn id(&self, path: &str) -> Option<u32> {
        path.split('\\').try_fold(0, |id, part| {
            let (_, _, b) = self.block(self.dir(id)[2])?;
            Entries(&b, 0)
                .find(|e| {
                    e.dir.is_some()
                        && std::str::from_utf8(e.name).is_ok_and(|n| {
                            n.eq_ignore_ascii_case(part) || n.to_lowercase() == part.to_lowercase()
                        })
                })?
                .dir
        })
    }
    /// Lists one folder again, and everything new in it. Gives how many folders really changed.
    fn again(&mut self, path: &str, between: &mut dyn FnMut(&Names)) -> std::io::Result<u32> {
        let Some(id) = self.id(path) else {
            return Ok(0);
        };
        let Some((k, _, _)) = self.block(self.dir(id)[2]) else {
            return Ok(0);
        };
        if k == WAY {
            return Ok(0);
        }
        let mut todo = vec![(id, k, path.to_string())];
        let mut n = 0;
        while let Some((id, k, path)) = todo.pop() {
            let Some(now) = list(&path) else { continue };
            let at = self.dir(id)[2];
            let old = self.block(at);
            let (room, was) = old.map_or((0, vec![]), |x| (x.1, x.2));
            let now: Vec<(Option<u32>, String)> = now
                .into_iter()
                .filter_map(|(dir, name)| {
                    let kc = kind(k, &path, &name, &self.own);
                    (!dir || self.everything || kc == OWN).then_some((dir.then_some(kc), name))
                })
                .collect();
            let same = at != NONE
                && Entries(&was, 0)
                    .map(|e| (e.dir.is_some(), e.name.to_vec()))
                    .eq(now
                        .iter()
                        .map(|(d, n)| (d.is_some(), n.as_bytes().to_vec())));
            if same {
                continue;
            }
            n += 1;
            let mut had: HashMap<Vec<u8>, u32> = Entries(&was, 0)
                .filter_map(|e| Some((e.name.to_vec(), e.dir?)))
                .collect();
            let (mut b, mut dirs) = (vec![], vec![]);
            for (dir, name) in &now {
                let c = dir.map(|kc| {
                    had.remove(name.as_bytes()).unwrap_or_else(|| {
                        let c = self.folders;
                        self.folders += 1;
                        todo.push((c, kc, format!("{path}\\{name}")));
                        c
                    })
                });
                let p = add(&mut b, c, name);
                if let Some(c) = c {
                    dirs.push((c, p))
                }
            }
            for gone in had.into_values() {
                self.kill(gone)?
            }
            // It goes where it was when it fits. Else at the end, with some room to grow.
            let used = b.len() as u32;
            let (start, room) = if at != NONE && used <= room {
                (at, room)
            } else {
                if at != NONE {
                    self.f.seek_write(&NONE.to_le_bytes(), at as u64)?;
                }
                let room = used + used / 4 + 64;
                let s = self.end as u32;
                self.end += HEAD as u64 + room as u64;
                (s, room)
            };
            let mut all: Vec<u8> = [id, used | k << 30, room]
                .iter()
                .flat_map(|x| x.to_le_bytes())
                .collect();
            all.extend(&b);
            if start != at {
                all.resize(HEAD + room as usize, 0)
            }
            self.f.seek_write(&all, start as u64)?;
            let [up, name, _] = self.dir(id);
            self.set_dir(id, [up, name, start])?;
            for (c, p) in dirs {
                let mine = self.dir(c)[2];
                self.set_dir(c, [id, start + (HEAD + p) as u32, mine])?
            }
            between(self)
        }
        Ok(n)
    }
    /// A folder that is gone, with everything in it.
    fn kill(&self, id: u32) -> std::io::Result<()> {
        let mut todo = vec![id];
        while let Some(id) = todo.pop() {
            let at = self.dir(id)[2];
            if let Some((_, _, b)) = self.block(at) {
                todo.extend(Entries(&b, 0).filter_map(|e| e.dir));
                self.f.seek_write(&NONE.to_le_bytes(), at as u64)?;
            }
            self.set_dir(id, [0, NONE, NONE])?
        }
        Ok(())
    }
    /// Reads the list in pieces and shares them among a few threads; only the best names stay in memory. None: `stop` said there is a newer question.
    fn search(&self, words: &str, stop: &(dyn Fn() -> bool + Sync)) -> Option<Found> {
        let q = Query::new(words);
        let mut out = Found::default();
        if q.len() < 2 {
            return Some(out);
        }
        let mut best: [Best; 2] = [vec![], vec![]];
        let parts = thread::scope(|s| {
            // No more pieces wait than there are threads, so memory stays small.
            let (give, take) = sync_channel::<Vec<u8>>(THREADS);
            let (back, spare) = channel::<Vec<u8>>();
            let take = Arc::new(Mutex::new(take));
            let all: Vec<_> = (0..THREADS)
                .map(|_| {
                    let (take, back, q) = (take.clone(), back.clone(), &q);
                    s.spawn(move || {
                        let (mut best, mut counts) = ([vec![], vec![]], [0; 2]);
                        loop {
                            let Ok(b) = take.lock().unwrap().recv() else {
                                return (best, counts);
                            };
                            scan(&b, q, &mut best, &mut counts);
                            let _ = back.send(b);
                        }
                    })
                })
                .collect();
            let (mut from, mut size) = (0u64, 1usize << 20);
            let mut ok = true;
            loop {
                if stop() {
                    ok = false;
                    break;
                }
                let mut buf = spare.try_recv().unwrap_or_default();
                buf.resize(size, 0);
                let mut have = 0;
                while have < size {
                    match self.f.seek_read(&mut buf[have..], from + have as u64) {
                        Ok(0) | Err(_) => break,
                        Ok(k) => have += k,
                    }
                }
                let (p, next) = whole_blocks(&buf[..have]);
                if p == 0 {
                    // One very big folder, or the end.
                    // A damaged piece may ask for far more than there is.
                    if next > size && have == size && from + next as u64 <= self.end {
                        size = next;
                        continue;
                    }
                    break;
                }
                buf.truncate(p);
                from += p as u64;
                if give.send(buf).is_err() {
                    break;
                }
            }
            drop(give);
            let parts: Vec<_> = all.into_iter().filter_map(|t| t.join().ok()).collect();
            ok.then_some(parts)
        })?;
        for (b, c) in parts {
            for (i, v) in b.into_iter().enumerate() {
                best[i].extend(v);
                out.counts[i] += c[i]
            }
        }
        for v in &mut best {
            v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            v.truncate(MOST)
        }
        Some(self.finish(best, out))
    }
    fn finish(&self, best: [Best; 2], mut out: Found) -> Found {
        let mut known: HashMap<u32, Option<String>> = HashMap::new();
        for (i, v) in best.into_iter().enumerate() {
            let hits: Vec<Hit> = v
                .into_iter()
                .filter_map(|(score, _, id, name, folder)| {
                    let place = known
                        .entry(id)
                        .or_insert_with(|| self.path(id, ""))
                        .as_ref()?
                        .trim_end_matches('\\')
                        .to_string();
                    Some(Hit {
                        kind: if i == 0 { FILE } else { REST },
                        id: format!("{place}\\{name}"),
                        name,
                        sub: place,
                        score,
                        folder,
                    })
                })
                .collect();
            if i == 0 {
                out.own = hits
            } else {
                out.rest = hits
            }
        }
        out
    }
}

const THREADS: usize = 4;
/// Score, length, folder, name, and whether it is a folder itself.
type Best = Vec<(i32, usize, u32, String, bool)>;
/// How far the blocks in here are complete, and how much room the next one needs.
fn whole_blocks(b: &[u8]) -> (usize, usize) {
    let mut p = 0;
    while p + HEAD <= b.len() {
        let (used, room) = (word(b, p + 4) & 0x3FFF_FFFF, word(b, p + 8));
        let n = HEAD + room as usize;
        if used > room || p + n > b.len() {
            return (p, if used > room { 0 } else { n });
        }
        p += n
    }
    (p, 0)
}
fn scan(buf: &[u8], q: &Query, best: &mut [Best; 2], counts: &mut [usize; 2]) {
    let (mut p, mut low) = (0, String::new());
    while p + HEAD <= buf.len() {
        let (id, used, room) = (word(buf, p), word(buf, p + 4), word(buf, p + 8) as usize);
        let (k, used) = (used >> 30, (used & 0x3FFF_FFFF) as usize);
        let b = &buf[p + HEAD..p + HEAD + used];
        p += HEAD + room;
        if id == NONE || k == WAY {
            continue;
        }
        for e in Entries(b, 0) {
            let Ok(name) = std::str::from_utf8(e.name) else {
                break;
            };
            if name.is_ascii() && !name.contains('-') {
                low.clear();
                low.push_str(name);
                low.make_ascii_lowercase()
            } else {
                find::fold_into(name, &mut low)
            }
            if !q.words.iter().all(|w| low.contains(w.as_str())) {
                continue;
            }
            let s = find::score(&low, q);
            if s == 0 {
                continue;
            }
            let (i, s) = match k {
                OWN => (0, s + 3),
                OTHER => (1, s - 10),
                _ => (1, s - 60),
            };
            counts[i] += 1;
            let v = &mut best[i];
            let better =
                |x: &(i32, usize, u32, String, bool)| x.0 > s || x.0 == s && x.1 <= name.len();
            if v.len() < MOST || !better(&v[MOST - 1]) {
                let at = v.partition_point(better);
                v.insert(at, (s, name.len(), id, name.into(), e.dir.is_some()));
                v.truncate(MOST)
            }
        }
    }
}

// ---- The thread that owns the list
pub enum Ask {
    /// Start opened: read the diary now.
    Fresh,
    Look(u32, String),
    /// The switch in Settings.
    Whole(bool),
}
pub enum News {
    Found(u32, Found),
    /// The list is there, or it has changed.
    Ready,
}
pub struct Finder {
    ask: Sender<Ask>,
    pub news: Receiver<News>,
    turn: Arc<AtomicU32>,
}
impl Finder {
    pub fn new(everything: bool, tell: isize, message: u32) -> Finder {
        let ((ask, asked), (say, news)) = (channel(), channel());
        let turn = Arc::new(AtomicU32::new(0));
        let t = turn.clone();
        thread::spawn(move || {
            let mut k = Keeper {
                everything,
                names: None,
                child: None,
                tried: None,
                asked,
                turn: t,
                wait: vec![],
                say: Box::new(move |n| {
                    let _ = say.send(n);
                    let _ = unsafe {
                        PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0))
                    };
                }),
            };
            k.run()
        });
        Finder { ask, news, turn }
    }
    pub fn ask(&self, a: Ask) {
        if let Ask::Look(t, _) = &a {
            self.turn.store(*t, Relaxed)
        }
        let _ = self.ask.send(a);
    }
}
struct Keeper {
    everything: bool,
    names: Option<Names>,
    child: Option<Child>,
    tried: Option<Instant>,
    asked: Receiver<Ask>,
    turn: Arc<AtomicU32>,
    wait: Vec<Ask>,
    say: Box<dyn Fn(News)>,
}
/// Windows' diary holds a few hours. Often enough to never miss a page, rare enough to cost nothing.
const EVERY: Duration = Duration::from_secs(600);
impl Keeper {
    fn run(&mut self) {
        // The desktop comes first.
        let mut next = Instant::now() + Duration::from_secs(4);
        loop {
            let a = if self.wait.is_empty() {
                let pause = if self.child.is_some() {
                    Duration::from_secs(2)
                } else {
                    next.saturating_duration_since(Instant::now())
                };
                match self.asked.recv_timeout(pause) {
                    Ok(a) => Some(a),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(_) => return self.stop(),
                }
            } else {
                Some(self.wait.remove(0))
            };
            match a {
                Some(Ask::Look(t, words)) => self.look(t, &words),
                Some(Ask::Whole(on)) => {
                    if on != self.everything {
                        self.everything = on;
                        self.stop();
                        self.names = None;
                        self.tried = None;
                        forget();
                        self.follow();
                        next = Instant::now() + EVERY
                    }
                }
                Some(Ask::Fresh) => {
                    self.follow();
                    next = Instant::now() + EVERY
                }
                None => {
                    self.collect();
                    if self.child.is_none() && next <= Instant::now() {
                        self.follow();
                        next = Instant::now() + EVERY
                    }
                }
            }
        }
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn look(&mut self, turn: u32, words: &str) {
        self.collect();
        if self.names.is_none() && Meta::load().is_some_and(|m| m.everything == self.everything) {
            self.names = Names::open(self.everything).ok()
        }
        if let Some(n) = &self.names {
            if let Some(f) = n.search(words, &|| self.turn.load(Relaxed) != turn) {
                (self.say)(News::Found(turn, f))
            }
        } else {
            let early = true;
            (self.say)(News::Found(
                turn,
                Found {
                    early,
                    ..Default::default()
                },
            ))
        }
    }
    /// The first listing is done.
    fn collect(&mut self) {
        let Some(c) = &mut self.child else { return };
        let Ok(Some(s)) = c.try_wait() else { return };
        self.child = None;
        if s.success() {
            self.names = None;
            if take().is_ok() {
                (self.say)(News::Ready)
            }
        }
    }
    fn start(&mut self) {
        // One try per hour, so a full disk or a refused folder never keeps the laptop busy.
        if self.child.is_some() || self.tried.is_some_and(|t| t.elapsed().as_secs() < 3600) {
            return;
        }
        self.tried = Some(Instant::now());
        self.child = env::current_exe().ok().and_then(|e| {
            Command::new(e)
                .args([
                    "names",
                    &std::process::id().to_string(),
                    if self.everything { "all" } else { "own" },
                ])
                .creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0)
                .spawn()
                .ok()
        })
    }
    /// Reads the diary and lists the changed folders again.
    fn follow(&mut self) {
        self.collect();
        if self.child.is_some() {
            return;
        }
        let Some(mut m) = Meta::load().filter(|m| m.everything == self.everything) else {
            self.names = None;
            return self.start();
        };
        let mut changed: Vec<String> = vec![];
        for (d, id, at) in &mut m.drives {
            let read = Diary::open(d).and_then(|j| {
                let (f, next) = j.since(*id, *at)?;
                Some((
                    f.iter().filter_map(|f| j.path(*f)).collect::<Vec<_>>(),
                    next,
                ))
            });
            match read {
                Some((p, next)) => {
                    changed.extend(p);
                    *at = next
                }
                // shortcut: a drive without a diary (USB, exFAT) is only seen when everything is listed again, watch it when someone needs it
                None if *id == 0 => {}
                None => {
                    self.names = None;
                    return self.start();
                }
            }
        }
        if self.names.is_none() {
            self.names = Names::open(self.everything).ok()
        }
        let Some(mut n) = self.names.take() else {
            return self.start();
        };
        let _ = fs::remove_file(file("names.txt"));
        changed.sort();
        let (mut real, mut ok) = (0, true);
        for p in &changed {
            // Your question goes first.
            while let Ok(a) = self.asked.try_recv() {
                self.wait.push(a)
            }
            let (turn, wait, say) = (&self.turn, &mut self.wait, &self.say);
            let asked = &self.asked;
            let mut between = |n: &Names| {
                while let Ok(a) = asked.try_recv() {
                    wait.push(a)
                }
                wait.retain(|a| {
                    if let Ask::Look(t, w) = a {
                        if let Some(f) = n.search(w, &|| turn.load(Relaxed) != *t) {
                            say(News::Found(*t, f))
                        }
                        false
                    } else {
                        true
                    }
                })
            };
            between(&n);
            match n.again(p, &mut between) {
                Ok(k) => real += k,
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        // Without names.txt the next round lists everything again.
        if ok && n.end < u32::MAX as u64 {
            let bloated = n.end > m.size * 3 / 2 + (1 << 24);
            let _ = fs::write(file("names.txt"), m.text());
            self.names = Some(n);
            if bloated {
                self.start()
            }
        }
        if real > 0 {
            (self.say)(News::Ready)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Where the list goes and whose files are yours, in tests. Not through the environment: the graphics driver of another test would follow it.
    pub static PLACE: std::sync::OnceLock<(PathBuf, String)> = std::sync::OnceLock::new();
    #[test]
    fn meta() {
        let m = Meta {
            everything: true,
            size: 12,
            drives: vec![("C:".into(), 7, 9), ("D:".into(), 0, 0)],
        };
        assert_eq!(Meta::parse(&m.text()), Some(m));
        assert_eq!(Meta::parse("quanta names 1\nall\n5\nC: 7"), None);
        assert_eq!(Meta::parse(""), None);
    }
    #[test]
    fn kinds() {
        let me = "C:\\Users\\Sara";
        let k = |up, f, n| kind(up, f, n, me);
        assert_eq!(k(OTHER, "C:\\Users", "sara"), OWN);
        assert_eq!(k(OTHER, "C:\\Users", "Public"), OTHER);
        assert_eq!(k(OWN, me, "AppData"), OTHER);
        assert_eq!(k(OWN, me, ".vscode"), OTHER);
        assert_eq!(k(OWN, "C:\\Users\\Sara\\Documents", "Windows"), OWN);
        assert_eq!(k(OWN, "C:\\Users\\Sara\\app", "node_modules"), JUNK);
        assert_eq!(k(JUNK, "x", "anything"), JUNK);
        assert_eq!(k(OWN, me, "anaconda3"), JUNK);
        assert_eq!(k(OWN, "D:", "Program Files"), OTHER);
    }
    #[test]
    fn damaged_blocks_end_early() {
        let mut b = vec![];
        add(&mut b, None, "a.txt");
        add(&mut b, Some(7), "کتاب");
        let read = |b: &[u8]| {
            Entries(b, 0)
                .map(|e| (e.dir, String::from_utf8_lossy(e.name).into_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read(&b),
            vec![(None, "a.txt".into()), (Some(7), "کتاب".into())]
        );
        for n in 0..b.len() {
            assert!(read(&b[..n]).len() < 2)
        }
        assert!(read(&[9, 9, 9]).is_empty());
    }
    /// By hand, on the real list: cargo test --release how_fast -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_fast() {
        let n = Names::open(true).unwrap();
        for q in ["re", "rep", "report", "final report", "کتاب", "zzqqxx"] {
            let t = Instant::now();
            let f = n.search(q, &|| false).unwrap();
            println!("{q}: {} ms, {:?}", t.elapsed().as_millis(), f.counts);
        }
    }
    /// A real small tree: list it, change it, follow the changes, and compare with a fresh look.
    #[test]
    fn follows_changes() {
        let base = env::temp_dir().join(format!("quanta-names-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (home, mine) = (base.join("data"), base.join("me"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(mine.join("Documents\\old\\deep")).unwrap();
        fs::create_dir_all(mine.join("AppData")).unwrap();
        fs::write(mine.join("Documents\\old\\deep\\zebra one.txt"), "").unwrap();
        fs::write(mine.join("Documents\\zebra-two.txt"), "").unwrap();
        fs::write(mine.join("AppData\\zebra three.txt"), "").unwrap();
        PLACE
            .set((home, mine.to_string_lossy().into_owned()))
            .unwrap();
        walk(false).unwrap();
        take().unwrap();
        let mut n = Names::open(false).unwrap();
        let ask = |n: &Names, q: &str| {
            let mut v: Vec<String> = n
                .search(q, &|| false)
                .unwrap()
                .own
                .into_iter()
                .map(|h| h.id)
                .collect();
            v.sort();
            v
        };
        let p = |s: &str| mine.join(s).to_string_lossy().into_owned();
        assert_eq!(
            ask(&n, "zebra"),
            vec![
                p("Documents\\old\\deep\\zebra one.txt"),
                p("Documents\\zebra-two.txt")
            ]
        );
        assert_eq!(ask(&n, "zebratwo").len(), 1);
        // Rename a folder with things in it, add a folder with things in it, and delete a file.
        fs::rename(mine.join("Documents\\old"), mine.join("Documents\\new")).unwrap();
        fs::remove_file(mine.join("Documents\\zebra-two.txt")).unwrap();
        fs::create_dir_all(mine.join("Documents\\more\\inner")).unwrap();
        for i in 0..50 {
            fs::write(
                mine.join(format!("Documents\\more\\inner\\zebra number {i}.txt")),
                "",
            )
            .unwrap()
        }
        let mut quiet = |_: &Names| ();
        assert!(n.again(&p("Documents"), &mut quiet).unwrap() >= 4);
        let got = ask(&n, "zebra");
        assert_eq!(got.len(), 51);
        assert!(got.contains(&p("Documents\\new\\deep\\zebra one.txt")));
        assert!(got.iter().all(|f| PathBuf::from(f).exists()));
        assert_eq!(n.again(&p("Documents"), &mut quiet).unwrap(), 0);
        // Everything deleted again, then opened anew from disk.
        fs::remove_dir_all(mine.join("Documents\\more")).unwrap();
        n.again(&p("Documents"), &mut quiet).unwrap();
        drop(n);
        let n = Names::open(false).unwrap();
        assert_eq!(
            ask(&n, "zebra"),
            vec![p("Documents\\new\\deep\\zebra one.txt")]
        );
        assert!(n.search("zebra", &|| true).is_none());
        drop(n);
        fs::remove_dir_all(&base).unwrap()
    }
}
