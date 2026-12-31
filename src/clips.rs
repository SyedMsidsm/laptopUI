//! What you copy: read from Windows' clipboard, locked with your Windows account, and kept until you delete it.
//! Every thing has its own file, so a damaged file never takes the others with it. A thread of its own reads and writes, so a slow program or disk never stops the desktop.
use crate::{apps, safety};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering::SeqCst},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, Imaging::*},
        Security::Cryptography::*,
        System::{
            Com::{StructuredStorage::*, *},
            DataExchange::*,
            Memory::*,
            Ole::*,
            Time::*,
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

/// This many letters of a text stay in memory, for the bar and for the search. The whole text is in a file of its own.
// shortcut: words further on in a very long text are not found, search the files too when someone misses that
const MANY: usize = 4000;
const TOO_LONG: usize = 20 << 20;
const TOO_WIDE: u64 = 60_000_000;
/// The small pictures in the bar.
const SMALL: (u32, u32) = (264, 189);

#[derive(Clone, PartialEq, Debug)]
pub enum Thing {
    Text(String),
    Picture(u32, u32),
    Files(Vec<String>),
}
#[derive(Clone, PartialEq, Debug)]
pub struct Clip {
    pub id: u64,
    /// Milliseconds since 1970.
    pub when: u64,
    pub pin: bool,
    /// 0: in no group.
    pub group: u32,
    /// The program it was copied from.
    pub from: String,
    /// The same thing copied twice has the same mark.
    mark: u64,
    len: u64,
    pub thing: Thing,
}
impl Clip {
    fn short(&self) -> bool {
        matches!(&self.thing, Thing::Text(t) if t.len() as u64 == self.len)
    }
    pub fn name(&self) -> String {
        match &self.thing {
            Thing::Text(t) => t.trim().chars().take(200).collect(),
            Thing::Picture(w, h) => format!("Picture, {w} by {h}"),
            Thing::Files(f) => {
                let one = Path::new(&f[0])
                    .file_name()
                    .map_or_else(|| f[0].clone(), |n| n.to_string_lossy().into_owned());
                match f.len() {
                    1 => one,
                    n => format!("{one} and {} more", n - 1),
                }
            }
        }
    }
    /// What the search looks through.
    pub fn words(&self) -> String {
        match &self.thing {
            Thing::Text(t) => t.clone(),
            Thing::Files(f) => f.join("\n"),
            _ => "picture".into(),
        }
    }
    fn write(&self) -> Vec<u8> {
        let (kind, w, h, rest) = match &self.thing {
            Thing::Text(t) => ('t', 0, 0, t.clone()),
            Thing::Picture(w, h) => ('p', *w, *h, String::new()),
            Thing::Files(f) => ('f', 0, 0, f.join("\n")),
        };
        format!(
            "quanta 1\n{}\t{}\t{}\t{}\t{}\t{kind}\t{w}\t{h}\n{}\n{rest}",
            self.when, self.pin as u8, self.group, self.mark, self.len, self.from
        )
        .into_bytes()
    }
    fn read(id: u64, b: Vec<u8>) -> Option<Clip> {
        let s = String::from_utf8(b).ok()?;
        let mut p = s.splitn(4, '\n');
        if p.next()? != "quanta 1" {
            return None;
        }
        let f: Vec<&str> = p.next()?.split('\t').collect();
        let [when, pin, group, mark, len, kind, w, h] = f[..] else {
            return None;
        };
        let from = p.next()?.into();
        let rest = p.next()?;
        Some(Clip {
            id,
            when: when.parse().ok()?,
            pin: pin == "1",
            group: group.parse().ok()?,
            from,
            mark: mark.parse().ok()?,
            len: len.parse().ok()?,
            thing: match kind {
                "t" => Thing::Text(rest.into()),
                "p" => Thing::Picture(w.parse().ok()?, h.parse().ok()?),
                "f" => Thing::Files(rest.split('\n').map(String::from).collect()),
                _ => return None,
            },
        })
    }
}
/// What goes in files of its own: the whole thing, and for a picture a small one.
#[derive(Default, Clone)]
pub struct Body {
    all: Vec<u8>,
    small: Vec<u8>,
}
pub struct Fresh {
    thing: Thing,
    from: String,
    mark: u64,
    len: u64,
    body: Option<Body>,
}
impl Fresh {
    fn text(t: &str, from: String) -> Fresh {
        let first: String = t.chars().take(MANY).collect();
        Fresh {
            mark: mark(t.as_bytes()),
            len: t.len() as u64,
            // An empty one takes away what an older, longer text left behind.
            body: Some(Body {
                all: if first.len() < t.len() {
                    t.as_bytes().to_vec()
                } else {
                    vec![]
                },
                small: vec![],
            }),
            thing: Thing::Text(first),
            from,
        }
    }
}
fn mark(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325, |h, x| {
        (h ^ *x as u64).wrapping_mul(0x100000001b3)
    })
}

// ---- The lock
/// Only your Windows account on this laptop can open it again.
pub fn lock(plain: &[u8]) -> Result<Vec<u8>> {
    crypt(plain, true)
}
pub fn unlock(locked: &[u8]) -> Result<Vec<u8>> {
    crypt(locked, false)
}
fn crypt(b: &[u8], close: bool) -> Result<Vec<u8>> {
    unsafe {
        let a = CRYPT_INTEGER_BLOB {
            cbData: b.len() as u32,
            pbData: b.as_ptr() as *mut u8,
        };
        let mut o = CRYPT_INTEGER_BLOB::default();
        if close {
            CryptProtectData(
                &a,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut o,
            )?
        } else {
            CryptUnprotectData(
                &a,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut o,
            )?
        }
        // Nothing in it may come without a place at all.
        if o.pbData.is_null() {
            return Ok(vec![]);
        }
        let v = std::slice::from_raw_parts(o.pbData, o.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(o.pbData.cast())));
        Ok(v)
    }
}

// ---- The disk
/// Locks it and writes it next to the old one first. Only when all of it is on the disk does it take the old one's place.
pub fn write(f: &Path, plain: &[u8]) -> std::io::Result<()> {
    let new = PathBuf::from(format!("{}.new", f.display()));
    let mut o = fs::File::create(&new)?;
    o.write_all(&lock(plain)?)?;
    o.sync_all()?;
    drop(o);
    fs::rename(new, f)
}
pub fn read(f: &Path) -> Option<Vec<u8>> {
    unlock(&fs::read(f).ok()?).ok()
}
#[derive(Clone)]
struct Disk(PathBuf);
const PARTS: [&str; 3] = ["body", "small", "clip"];
impl Disk {
    fn file(&self, id: u64, part: &str) -> PathBuf {
        self.0.join(format!("{id}.{part}"))
    }
    /// Everything that can be read, and how many things could not. Those stay where they are.
    fn load(&self) -> (Vec<Clip>, Vec<(u32, String)>, usize) {
        let _ = fs::create_dir_all(&self.0);
        let names: HashSet<String> = fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let (mut all, mut bad) = (vec![], 0);
        for n in &names {
            let f = self.0.join(n);
            let Some((id, part)) = n.split_once('.') else {
                continue;
            };
            let Ok(id) = id.parse::<u64>() else { continue };
            if part == "clip" {
                match read(&f).and_then(|b| Clip::read(id, b)) {
                    Some(c) => all.push(c),
                    None => bad += 1,
                }
            } else if part.ends_with(".gone")
                || part.ends_with(".new")
                || !names.contains(&format!("{id}.clip"))
            {
                // Deleted by you, or half written when the power went.
                let _ = fs::remove_file(f);
            }
        }
        let groups = read(&self.0.join("groups"))
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (id, n) = l.split_once('\t')?;
                Some((id.parse().ok()?, n.into()))
            })
            .collect();
        (all, groups, bad)
    }
    /// The file that names the thing comes last: without it the others do not count.
    fn keep(&self, c: &Clip, b: Option<&Body>) -> std::io::Result<()> {
        if let Some(b) = b {
            for (part, bytes) in [("body", &b.all), ("small", &b.small)] {
                let f = self.file(c.id, part);
                if bytes.is_empty() {
                    let _ = fs::remove_file(f);
                } else {
                    write(&f, bytes)?
                }
            }
        }
        write(&self.file(c.id, "clip"), &c.write())
    }
    fn away(&self, id: u64, on: bool) {
        let mut parts = PARTS;
        if on {
            parts.reverse()
        }
        for p in parts {
            let (a, b) = (self.file(id, p), self.file(id, &format!("{p}.gone")));
            let _ = if on {
                fs::rename(a, b)
            } else {
                fs::rename(b, a)
            };
        }
    }
    fn purge(&self, id: u64) {
        for p in PARTS {
            let _ = fs::remove_file(self.file(id, &format!("{p}.gone")));
        }
    }
    fn whole(&self, c: &Clip) -> Option<Vec<u8>> {
        match &c.thing {
            Thing::Text(t) if c.short() => Some(t.clone().into_bytes()),
            Thing::Files(_) => Some(vec![]),
            _ => read(&self.file(c.id, "body")),
        }
    }
}

// ---- Pictures
fn studio() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
fn open(f: &IWICImagingFactory, b: &[u8]) -> Result<IWICBitmapSource> {
    unsafe {
        let s = SHCreateMemStream(Some(b)).ok_or_else(Error::empty)?;
        f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
            .GetFrame(0)?
            .cast()
    }
}
fn size(s: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    unsafe { s.GetSize(&mut w, &mut h)? };
    if w == 0 || h == 0 || w as u64 * h as u64 > TOO_WIDE {
        return Err(Error::empty());
    }
    Ok((w, h))
}
fn png(f: &IWICImagingFactory, s: &IWICBitmapSource) -> Result<Vec<u8>> {
    unsafe {
        let o = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&o, WICBitmapEncoderNoCache)?;
        let mut p = None;
        e.CreateNewFrame(&mut p, std::ptr::null_mut())?;
        let p = p.ok_or_else(Error::empty)?;
        p.Initialize(None)?;
        p.WriteSource(s, std::ptr::null())?;
        p.Commit()?;
        e.Commit()?;
        let mut st = STATSTG::default();
        o.Stat(&mut st, STATFLAG_NONAME)?;
        let m = GetHGlobalFromStream(&o)?;
        let b = std::slice::from_raw_parts(GlobalLock(m) as *const u8, st.cbSize as usize).to_vec();
        let _ = GlobalUnlock(m);
        Ok(b)
    }
}
/// Big enough to fill a clip in the bar, and no bigger.
fn small(f: &IWICImagingFactory, s: &IWICBitmapSource) -> Result<Vec<u8>> {
    let (w, h) = size(s)?;
    let k = (SMALL.0 as f32 / w as f32)
        .max(SMALL.1 as f32 / h as f32)
        .min(1.0);
    let side = |x: u32| ((x as f32 * k).round() as u32).max(1);
    let (w, h) = (side(w), side(h));
    let (cw, ch) = (w.min(SMALL.0), h.min(SMALL.1));
    unsafe {
        let a = f.CreateBitmapScaler()?;
        a.Initialize(s, w, h, WICBitmapInterpolationModeFant)?;
        let b = f.CreateBitmapClipper()?;
        let r = WICRect {
            X: ((w - cw) / 2) as i32,
            Y: ((h - ch) / 2) as i32,
            Width: cw as i32,
            Height: ch as i32,
        };
        b.Initialize(&a, &r)?;
        png(f, &b.cast()?)
    }
}
/// Blue first, see-through already multiplied in.
fn pixels(s: &IWICBitmapSource) -> Result<(Vec<u8>, u32, u32)> {
    let (w, h) = size(s)?;
    let mut b = vec![0; w as usize * h as usize * 4];
    unsafe {
        WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, s)?.CopyPixels(
            std::ptr::null(),
            w * 4,
            &mut b,
        )?
    };
    Ok((b, w, h))
}
/// The oldest picture format, which every program knows. What is see-through becomes white.
fn dib(p: &(Vec<u8>, u32, u32)) -> Vec<u8> {
    let (px, w, h) = p;
    let head = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: *w as i32,
        biHeight: *h as i32,
        biPlanes: 1,
        biBitCount: 32,
        biSizeImage: px.len() as u32,
        ..Default::default()
    };
    let mut o = bytes(&head).to_vec();
    o.reserve(px.len());
    for row in px.chunks_exact(*w as usize * 4).rev() {
        for c in row.chunks_exact(4) {
            let on = |v: u8| v.saturating_add(255 - c[3]);
            o.extend([on(c[0]), on(c[1]), on(c[2]), 255])
        }
    }
    o
}
fn bytes<T>(t: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((t as *const T).cast(), size_of::<T>()) }
}

// ---- Windows' clipboard
fn format(n: PCWSTR) -> u32 {
    unsafe { RegisterClipboardFormatW(n) }
}
/// Quanta's own mark, so what you take from the bar is not saved a second time.
fn ours() -> u32 {
    format(w!("Quanta clip"))
}
fn has(f: u32) -> bool {
    unsafe { IsClipboardFormatAvailable(f) }.is_ok()
}
fn data(f: u32, most: usize) -> Option<Vec<u8>> {
    unsafe {
        let m = HGLOBAL(GetClipboardData(f).ok()?.0);
        let n = GlobalSize(m).min(most);
        let p = GlobalLock(m) as *const u8;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, n).to_vec();
        let _ = GlobalUnlock(m);
        Some(v)
    }
}
/// Password managers mark what they copy. Quanta leaves that alone.
fn private() -> bool {
    has(format(w!("ExcludeClipboardContentFromMonitorProcessing")))
        || has(format(w!("Clipboard Viewer Ignore")))
        || data(format(w!("CanIncludeInClipboardHistory")), 4).is_some_and(|b| b == [0; 4])
}
struct Held;
impl Drop for Held {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}
/// Another program may hold the clipboard for a moment.
fn hold() -> Option<Held> {
    for _ in 0..40 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return Some(Held);
        }
        thread::sleep(Duration::from_millis(15))
    }
    None
}
enum Seen {
    Ours(u64),
    New(Fresh),
    /// Private, empty, or something Quanta does not keep.
    Nothing,
    Bad(&'static str),
}
fn look(f: &IWICImagingFactory) -> Seen {
    // First, while it is still true: where it comes from.
    let from = apps::source(unsafe { GetClipboardOwner() }.unwrap_or_default());
    let Some(held) = hold() else {
        return Seen::Bad("Something you copied could not be read. Another program held it.");
    };
    if let Some(id) = data(ours(), 8).and_then(|b| b.try_into().ok()) {
        return Seen::Ours(u64::from_le_bytes(id));
    }
    if private() {
        return Seen::Nothing;
    }
    const BIG: Seen = Seen::Bad("What you copied was too big to save.");
    if has(CF_HDROP.0 as u32) {
        let files = files_in();
        if files.is_empty() {
            return Seen::Nothing;
        }
        let all = files.join("\n");
        return Seen::New(Fresh {
            mark: mark(all.as_bytes()) ^ 1,
            len: all.len() as u64,
            thing: Thing::Files(files),
            from,
            body: None,
        });
    }
    if has(CF_UNICODETEXT.0 as u32) {
        let Some(b) = data(CF_UNICODETEXT.0 as u32, TOO_LONG * 2 + 2) else {
            return Seen::Nothing;
        };
        let u: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let t = apps::wide(&u);
        if t.len() > TOO_LONG {
            return BIG;
        }
        if t.trim().is_empty() {
            return Seen::Nothing;
        }
        return Seen::New(Fresh::text(&t, from));
    }
    // A picture. What is slow happens after other programs can use the clipboard again.
    let ready = data(format(w!("PNG")), 1 << 30).and_then(|mut b| {
        // The space after the picture is not part of it.
        let end = b.windows(4).rposition(|w| w == b"IEND")? + 8;
        b.truncate(end);
        Some(b)
    });
    let (all, pic) = if let Some(b) = ready {
        drop(held);
        let Ok(p) = open(f, &b) else {
            return Seen::Nothing;
        };
        (b, p)
    } else if has(CF_BITMAP.0 as u32) {
        let p = unsafe {
            GetClipboardData(CF_BITMAP.0 as u32).and_then(|h| {
                f.CreateBitmapFromHBITMAP(HBITMAP(h.0), HPALETTE::default(), WICBitmapIgnoreAlpha)
            })
        };
        drop(held);
        let Ok(p) = p.and_then(|p| p.cast::<IWICBitmapSource>()) else {
            return Seen::Nothing;
        };
        if size(&p).is_err() {
            return BIG;
        }
        match png(f, &p) {
            Ok(b) => (b, p),
            Err(_) => return Seen::Bad("A picture you copied could not be saved."),
        }
    } else {
        return Seen::Nothing;
    };
    let (Ok((w, h)), Ok(small)) = (size(&pic), small(f, &pic)) else {
        return BIG;
    };
    Seen::New(Fresh {
        thing: Thing::Picture(w, h),
        from,
        mark: mark(&all),
        len: all.len() as u64,
        body: Some(Body { all, small }),
    })
}
/// The thing in the formats other programs ask for.
fn formats(c: &Clip, whole: Vec<u8>) -> Option<Vec<(u32, Vec<u8>)>> {
    Some(match &c.thing {
        Thing::Text(_) => vec![(
            CF_UNICODETEXT.0 as u32,
            wide(&String::from_utf8(whole).ok()?),
        )],
        Thing::Picture(..) => {
            let p = pixels(&open(&studio().ok()?, &whole).ok()?).ok()?;
            vec![(format(w!("PNG")), whole), (CF_DIB.0 as u32, dib(&p))]
        }
        Thing::Files(v) => vec![(CF_HDROP.0 as u32, list(v))],
    })
}
/// Files as File Explorer puts them there, so they can be pasted everywhere. False: another program holds the clipboard.
pub fn take(all: &[String], cut: bool) -> bool {
    put_all(&[
        (CF_HDROP.0 as u32, list(all)),
        (
            format(w!("Preferred DropEffect")),
            vec![if cut { 2 } else { 5 }, 0, 0, 0],
        ),
    ])
}
/// A picture, as a PNG file.
pub fn picture(png: Vec<u8>) -> bool {
    let px = studio().and_then(|f| pixels(&open(&f, &png)?));
    px.is_ok_and(|p| put_all(&[(format(w!("PNG")), png), (CF_DIB.0 as u32, dib(&p))]))
}
fn put_all(c: &[(u32, Vec<u8>)]) -> bool {
    let Some(_held) = hold() else { return false };
    unsafe {
        EmptyClipboard().is_ok()
            && c.iter().all(|(f, b)| {
                memory(b).is_ok_and(|m| {
                    let r = SetClipboardData(*f, Some(HANDLE(m.0))).is_ok();
                    if !r {
                        let _ = GlobalFree(Some(m));
                    }
                    r
                })
            })
    }
}
/// The files in the clipboard, and whether they were cut.
pub fn files() -> Option<(Vec<String>, bool)> {
    let _held = hold()?;
    let all = files_in();
    let cut = data(format(w!("Preferred DropEffect")), 16)
        .is_some_and(|b| b.first().is_some_and(|b| b & 2 != 0));
    (!all.is_empty()).then_some((all, cut))
}
/// Cut files are pasted only once.
pub fn empty() {
    if let Some(_held) = hold() {
        let _ = unsafe { EmptyClipboard() };
    }
}
fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn list(all: &[String]) -> Vec<u8> {
    let head = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        fWide: TRUE,
        ..Default::default()
    };
    let mut b = bytes(&head).to_vec();
    for f in all {
        b.extend(wide(f))
    }
    b.extend([0, 0]);
    b
}
fn files_in() -> Vec<String> {
    unsafe {
        let Ok(h) = GetClipboardData(CF_HDROP.0 as u32) else {
            return vec![];
        };
        let h = HDROP(h.0);
        (0..DragQueryFileW(h, u32::MAX, None))
            .map(|i| {
                let mut b = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                DragQueryFileW(h, i, Some(&mut b));
                apps::wide(&b)
            })
            .filter(|p| !p.is_empty())
            .collect()
    }
}
fn memory(b: &[u8]) -> Result<HGLOBAL> {
    unsafe {
        let m = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
        let p = GlobalLock(m) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(m));
            return Err(Error::empty());
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        let _ = GlobalUnlock(m);
        Ok(m)
    }
}
/// Ready to paste.
fn put(c: &Clip, whole: Vec<u8>) -> Option<()> {
    let all = formats(c, whole)?;
    let _held = hold()?;
    unsafe {
        EmptyClipboard().ok()?;
        for (f, b) in all.iter().chain([&(ours(), c.id.to_le_bytes().to_vec())]) {
            let m = memory(b).ok()?;
            if SetClipboardData(*f, Some(HANDLE(m.0))).is_err() {
                let _ = GlobalFree(Some(m));
                return None;
            }
        }
    }
    Some(())
}
/// Files, for a drop into another program.
pub fn carry_files(all: &[String]) -> Option<IDataObject> {
    unsafe {
        let o: IDataObject = SHCreateDataObject(None, None, None).ok()?;
        let t = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let m = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory(&list(all)).ok()? },
            pUnkForRelease: Default::default(),
        };
        o.SetData(&t, &m, true).ok()?;
        Some(o)
    }
}
/// For carrying a thing into another program with the mouse.
fn carried(c: &Clip, whole: Vec<u8>) -> Result<IDataObject> {
    unsafe {
        let o: IDataObject = SHCreateDataObject(None, None, None)?;
        let give = |f: u32, index: i32, b: &[u8]| {
            let t = FORMATETC {
                cfFormat: f as u16,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: index,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let m = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 {
                    hGlobal: memory(b)?,
                },
                pUnkForRelease: Default::default(),
            };
            o.SetData(&t, &m, true)
        };
        let picture = matches!(c.thing, Thing::Picture(..));
        // Folders and web pages take a picture only as a file. This one is made when you let go.
        if picture {
            let mut d = FILEGROUPDESCRIPTORW {
                cItems: 1,
                ..Default::default()
            };
            d.fgd[0].dwFlags = (FD_FILESIZE.0 | FD_PROGRESSUI.0) as u32;
            d.fgd[0].nFileSizeLow = whole.len() as u32;
            let mut name = [0u16; 260];
            for (a, b) in name.iter_mut().zip("Picture.png".encode_utf16()) {
                *a = b
            }
            d.fgd[0].cFileName = name;
            give(format(CFSTR_FILEDESCRIPTORW), -1, bytes(&d))?;
            give(format(CFSTR_FILECONTENTS), 0, &whole)?
        }
        for (f, b) in formats(c, whole).ok_or_else(Error::empty)? {
            give(f, -1, &b)?
        }
        Ok(o)
    }
}

// ---- The thread that does the work
enum Job {
    Look,
    Ready(Clip),
    Save(Clip, Option<Body>),
    Away(u64),
    Back(u64),
    Purge(u64),
    Small(u64),
    Groups(String),
}
enum News {
    Loaded(Vec<Clip>, Vec<(u32, String)>, usize),
    New(Fresh),
    Live(Option<u64>),
    Small(u64, Option<(Vec<u8>, u32, u32)>),
    Bad(&'static str),
}
static BUSY: AtomicUsize = AtomicUsize::new(0);
/// Waits until everything is on the disk. Before Quanta ends.
pub fn settle() {
    let t = Instant::now();
    while BUSY.load(SeqCst) > 0 && t.elapsed().as_secs() < 4 {
        thread::sleep(Duration::from_millis(4))
    }
}
fn work(d: Disk, jobs: Receiver<Job>, say: impl Fn(News)) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let f = studio();
    let (all, groups, bad) = d.load();
    say(News::Loaded(all, groups, bad));
    const FULL: News = News::Bad("This could not be saved. Is the disk full?");
    while let Ok(j) = jobs.recv() {
        match j {
            Job::Look => {
                if let Ok(f) = &f {
                    say(match look(f) {
                        Seen::New(n) => News::New(n),
                        Seen::Ours(id) => News::Live(Some(id)),
                        Seen::Nothing => News::Live(None),
                        Seen::Bad(t) => News::Bad(t),
                    })
                }
            }
            Job::Ready(c) => {
                if d.whole(&c).and_then(|b| put(&c, b)).is_none() {
                    say(News::Bad("This could not be copied. Try it once more."))
                }
            }
            Job::Save(c, b) => {
                if d.keep(&c, b.as_ref()).is_err() {
                    say(FULL)
                }
            }
            Job::Away(id) => d.away(id, true),
            Job::Back(id) => d.away(id, false),
            Job::Purge(id) => d.purge(id),
            Job::Small(id) => say(News::Small(
                id,
                f.as_ref().ok().and_then(|f| {
                    let b = read(&d.file(id, "small"))?;
                    pixels(&open(f, &b).ok()?).ok()
                }),
            )),
            Job::Groups(t) => {
                if write(&d.0.join("groups"), t.as_bytes()).is_err() {
                    say(FULL)
                }
            }
        }
        BUSY.fetch_sub(1, SeqCst);
    }
}

// ---- What the desktop knows
/// How things were before the last change.
#[derive(Default)]
struct Undo {
    clips: Vec<Clip>,
    gone: bool,
    groups: Option<Vec<(u32, String)>>,
}
pub struct Clips {
    /// Newest first.
    pub all: Vec<Clip>,
    pub groups: Vec<(u32, String)>,
    /// What Windows pastes now.
    pub live: Option<u64>,
    pub paused: bool,
    pub trouble: Option<String>,
    /// Goes up with every change.
    pub turn: u32,
    /// Small pictures that came in.
    pub small: Vec<(u64, Option<(Vec<u8>, u32, u32)>)>,
    disk: Disk,
    ask: Sender<Job>,
    news: Receiver<News>,
    undo: Option<Undo>,
    last: u64,
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
impl Clips {
    pub fn new(tell: isize, message: u32) -> Clips {
        Self::at(safety::mine().join("clips"), tell, message)
    }
    fn at(dir: PathBuf, tell: isize, message: u32) -> Clips {
        let ((ask, jobs), (say, news)) = (channel(), channel());
        let disk = Disk(dir);
        let d = disk.clone();
        thread::spawn(move || {
            work(d, jobs, |n| {
                let _ = say.send(n);
                let _ = unsafe {
                    PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0))
                };
            })
        });
        Clips {
            all: vec![],
            groups: vec![],
            live: None,
            paused: disk.0.join("paused").exists(),
            trouble: None,
            turn: 0,
            small: vec![],
            disk,
            ask,
            news,
            undo: None,
            last: 0,
        }
    }
    /// The time, but never the same twice: it is also the name of a thing.
    fn stamp(&mut self) -> u64 {
        self.last = now().max(self.last + 1);
        self.last
    }
    fn job(&self, j: Job) {
        BUSY.fetch_add(1, SeqCst);
        if self.ask.send(j).is_err() {
            BUSY.fetch_sub(1, SeqCst);
        }
    }
    /// Something was copied somewhere.
    pub fn look(&mut self) {
        if self.paused {
            self.live = None
        } else {
            self.job(Job::Look)
        }
    }
    /// Stays paused when Quanta starts again: nothing is saved behind your back.
    pub fn pause(&mut self) {
        self.paused = !self.paused;
        let f = self.disk.0.join("paused");
        let _ = if self.paused {
            fs::write(f, "")
        } else {
            fs::remove_file(f)
        };
    }
    /// True: the bar must be drawn again.
    pub fn collect(&mut self) -> bool {
        let mut new = false;
        while let Ok(n) = self.news.try_recv() {
            new = true;
            match n {
                News::Loaded(all, groups, bad) => {
                    self.all = all;
                    self.groups = groups;
                    self.last = self.all.iter().map(|c| c.id.max(c.when)).max().unwrap_or(0);
                    self.sort();
                    if bad > 0 {
                        self.trouble = Some(format!("{bad} saved things could not be opened."))
                    }
                }
                News::New(f) => self.take(f),
                News::Live(id) => self.live = id.filter(|i| self.all.iter().any(|c| c.id == *i)),
                News::Small(id, p) => self.small.push((id, p)),
                News::Bad(t) => self.trouble = Some(t.into()),
            }
        }
        new
    }
    fn sort(&mut self) {
        self.turn += 1;
        self.all.sort_by(|a, b| b.when.cmp(&a.when))
    }
    fn take(&mut self, f: Fresh) {
        // Pause was pressed while this one was on its way.
        if self.paused {
            return;
        }
        let when = self.stamp();
        if let Some(c) = self
            .all
            .iter_mut()
            .find(|c| c.mark == f.mark && c.len == f.len)
        {
            c.when = when;
            c.from = f.from;
            let c = c.clone();
            self.live = Some(c.id);
            self.job(Job::Save(c, None))
        } else {
            let c = Clip {
                id: when,
                when,
                pin: false,
                group: 0,
                from: f.from,
                mark: f.mark,
                len: f.len,
                thing: f.thing,
            };
            self.live = Some(c.id);
            self.all.push(c.clone());
            self.job(Job::Save(c, f.body))
        }
        self.sort()
    }
    pub fn get(&self, id: u64) -> Option<&Clip> {
        self.all.iter().find(|c| c.id == id)
    }
    pub fn group(&self, id: u32) -> Option<&str> {
        self.groups.iter().find(|g| g.0 == id).map(|g| g.1.as_str())
    }
    /// What the bar shows: pinned first, then newest first. `like` is already folded.
    pub fn shown(&self, tab: u32, like: &str) -> Vec<&Clip> {
        let fits = |c: &&Clip| {
            (tab == 0 || c.group == tab)
                && (like.is_empty() || crate::find::fold(&c.words()).contains(like))
        };
        let mut v: Vec<&Clip> = self.all.iter().filter(fits).collect();
        v.sort_by_key(|c| !c.pin);
        v
    }
    pub fn want(&self, id: u64) {
        self.job(Job::Small(id))
    }

    // ---- Changes. Each is saved at once and can be taken back once.
    fn change(&mut self, u: Undo) {
        self.turn += 1;
        self.forget();
        self.undo = Some(u)
    }
    /// The change can not be taken back any more.
    pub fn forget(&mut self) {
        if let Some(u) = self.undo.take().filter(|u| u.gone) {
            for c in u.clips {
                self.job(Job::Purge(c.id))
            }
        }
    }
    fn alter(&mut self, id: u64, f: impl FnOnce(&mut Clip)) {
        let Some(c) = self.all.iter_mut().find(|c| c.id == id) else {
            return;
        };
        let old = c.clone();
        f(c);
        let c = c.clone();
        self.job(Job::Save(c, None));
        self.change(Undo {
            clips: vec![old],
            ..Default::default()
        })
    }
    fn save_groups(&self) {
        self.job(Job::Groups(
            self.groups
                .iter()
                .map(|g| format!("{}\t{}\n", g.0, g.1))
                .collect(),
        ))
    }
    /// Gives a note when it can not be copied.
    pub fn ready(&mut self, id: u64) -> Option<String> {
        let c = self.get(id)?;
        if let Thing::Files(f) = &c.thing {
            if !f.iter().any(|f| Path::new(f).exists()) {
                return Some("This file is not there any more.".into());
            }
        }
        self.job(Job::Ready(c.clone()));
        self.live = Some(id);
        None
    }
    /// What you copied again counts as new.
    pub fn bump(&mut self) {
        let Some(id) = self.live else { return };
        if self.all.first().is_none_or(|c| c.id == id) {
            return;
        }
        let when = self.stamp();
        if let Some(c) = self.all.iter_mut().find(|c| c.id == id) {
            c.when = when;
            let c = c.clone();
            self.job(Job::Save(c, None));
            self.sort()
        }
    }
    pub fn pin(&mut self, id: u64) -> String {
        self.alter(id, |c| c.pin = !c.pin);
        if self.get(id).is_some_and(|c| c.pin) {
            "Pinned to the front."
        } else {
            "Not pinned any more."
        }
        .into()
    }
    pub fn put_in(&mut self, id: u64, g: u32) -> String {
        let old = self.get(id).map_or(0, |c| c.group);
        self.alter(id, |c| c.group = g);
        match (self.group(g), self.group(old)) {
            (Some(n), _) => format!("In {n}."),
            (_, Some(n)) => format!("Out of {n}."),
            _ => String::new(),
        }
    }
    pub fn delete(&mut self, which: impl Fn(&Clip) -> bool) -> String {
        let (gone, stay): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut self.all)
            .into_iter()
            .partition(|c| which(c));
        self.all = stay;
        for c in &gone {
            self.job(Job::Away(c.id))
        }
        self.change(Undo {
            clips: gone,
            gone: true,
            groups: None,
        });
        "Deleted.".into()
    }
    /// A secret that must not stay: gone for good, without a way back. True: it was here.
    pub fn drop_text(&mut self, t: &str) -> bool {
        let is = |c: &Clip| matches!(&c.thing, Thing::Text(x) if x.trim() == t);
        if !self.all.iter().any(is) {
            return false;
        }
        self.delete(is);
        self.forget();
        true
    }
    /// A new group, with this thing in it.
    pub fn make(&mut self, id: Option<u64>) -> u32 {
        let g = self.groups.iter().map(|g| g.0).max().unwrap_or(0) + 1;
        self.groups.push((g, "New group".into()));
        self.save_groups();
        if let Some(id) = id {
            self.alter(id, |c| c.group = g)
        }
        self.forget();
        g
    }
    pub fn rename(&mut self, g: u32, name: &str) {
        let name = name.trim();
        if let Some(x) = self
            .groups
            .iter_mut()
            .find(|x| x.0 == g && !name.is_empty())
        {
            x.1 = name.into();
            self.save_groups()
        }
    }
    pub fn drop_group(&mut self, g: u32) -> String {
        let old = self.groups.clone();
        let name = self.group(g).unwrap_or_default().to_string();
        let was: Vec<Clip> = self.all.iter().filter(|c| c.group == g).cloned().collect();
        self.groups.retain(|x| x.0 != g);
        self.save_groups();
        for c in self.all.iter_mut().filter(|c| c.group == g) {
            c.group = 0
        }
        for c in &was {
            self.job(Job::Save(
                Clip {
                    group: 0,
                    ..c.clone()
                },
                None,
            ))
        }
        self.change(Undo {
            clips: was,
            gone: false,
            groups: Some(old),
        });
        format!("{name} is gone. Its things are in All.")
    }
    pub fn undo(&mut self) {
        let Some(u) = self.undo.take() else { return };
        for c in u.clips {
            if u.gone {
                self.job(Job::Back(c.id))
            } else {
                self.job(Job::Save(c.clone(), None))
            }
            match self.all.iter_mut().find(|x| x.id == c.id) {
                Some(x) => *x = c,
                None => self.all.push(c),
            }
        }
        if let Some(g) = u.groups {
            self.groups = g;
            self.save_groups()
        }
        self.sort()
    }
    /// The whole text, to change it.
    pub fn text(&self, id: u64) -> Option<String> {
        let c = self.get(id)?;
        if !matches!(c.thing, Thing::Text(_)) {
            return None;
        }
        if !c.short() {
            settle()
        }
        String::from_utf8(self.disk.whole(c)?)
            .ok()
            .map(|t| t.replace("\r\n", "\n"))
    }
    pub fn edit(&mut self, id: u64, t: &str) {
        let Some(c) = self.all.iter_mut().find(|c| c.id == id) else {
            return;
        };
        let f = Fresh::text(&t.replace('\n', "\r\n"), c.from.clone());
        c.thing = f.thing;
        c.mark = f.mark;
        c.len = f.len;
        let c = c.clone();
        self.turn += 1;
        self.job(Job::Save(c, f.body));
        self.forget();
        if self.live == Some(id) {
            self.ready(id);
        }
    }
    /// For a drop into another program.
    pub fn carry(&self, id: u64) -> Option<IDataObject> {
        settle();
        let c = self.get(id)?;
        carried(c, self.disk.whole(c)?).ok()
    }
}

/// When it was copied, in plain words.
pub fn when(t: u64, now: u64) -> String {
    let (a, b) = (local(t), local(now));
    let (x, y) = (day(&a), day(&b));
    let days = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    match y - x {
        ..=0 if now < t + 60_000 => "Now".into(),
        ..=0 => format!("{:02}:{:02}", a.wHour, a.wMinute),
        1 => "Yesterday".into(),
        2..=6 => days[a.wDayOfWeek as usize % 7].into(),
        _ => {
            let d = format!(
                "{} {}",
                a.wDay,
                crate::desk::MONTHS[(a.wMonth as usize + 11) % 12]
            );
            if a.wYear == b.wYear {
                d
            } else {
                format!("{d} {}", a.wYear)
            }
        }
    }
}
pub fn local(ms: u64) -> SYSTEMTIME {
    let ticks = (ms + 11_644_473_600_000) * 10_000;
    let f = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&f, &mut u);
        let _ = SystemTimeToTzSpecificLocalTime(None, &u, &mut l);
    }
    l
}
pub fn day(s: &SYSTEMTIME) -> i64 {
    let mut f = FILETIME::default();
    let _ = unsafe { SystemTimeToFileTime(s, &mut f) };
    (((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 864_000_000_000) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gfx::Rect, ui::Act};
    /// A store in a folder of its own, that never touches your clipboard.
    fn store(name: &str) -> (Clips, PathBuf) {
        let d = std::env::temp_dir().join(format!("quanta-{name}-{}", std::process::id()));
        (open_at(&d), d)
    }
    fn open_at(d: &Path) -> Clips {
        let mut c = Clips::at(d.into(), 0, 0);
        let t = Instant::now();
        while !c.collect() && t.elapsed().as_secs() < 5 {
            thread::sleep(Duration::from_millis(2))
        }
        c
    }
    fn copy(c: &mut Clips, t: &str) -> u64 {
        c.take(Fresh::text(t, "app.exe".into()));
        c.live.unwrap()
    }
    fn flushed(c: &Clips) {
        // The counter is shared by all tests, so ask this store itself.
        c.job(Job::Small(0));
        while !matches!(
            c.news.recv_timeout(Duration::from_secs(5)).unwrap(),
            News::Small(0, _)
        ) {}
    }
    #[test]
    fn nothing_gets_lost() {
        let (mut c, d) = store("keep");
        let long = "ستارہ line\r\n".repeat(2000);
        let (a, b) = (copy(&mut c, "one\ttwo\nthree"), copy(&mut c, &long));
        let g = c.make(Some(a));
        c.rename(g, " Study ");
        c.pin(b);
        assert_eq!(
            copy(&mut c, "one\ttwo\nthree"),
            a,
            "the same thing twice is one thing"
        );
        assert_eq!(c.all[0].id, a);
        flushed(&c);
        // On the disk nobody can read it.
        for f in fs::read_dir(&d).unwrap().flatten() {
            let raw = fs::read(f.path()).unwrap();
            assert!(!raw.windows(5).any(|w| w == b"three" || w == b"Study"))
        }
        let n = open_at(&d);
        assert!(n.all == c.all);
        assert_eq!(n.groups, vec![(g, "Study".to_string())]);
        assert_eq!(n.text(b).unwrap(), long.replace("\r\n", "\n"));
        assert_eq!(n.shown(0, "")[0].id, b, "pinned comes first");
        assert_eq!(n.shown(g, "").len(), 1);
        fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn a_damaged_file_harms_only_itself() {
        let (mut c, d) = store("harm");
        let ids: Vec<u64> = (0..5).map(|i| copy(&mut c, &format!("text {i}"))).collect();
        flushed(&c);
        let f = d.join(format!("{}.clip", ids[2]));
        let mut raw = fs::read(&f).unwrap();
        let n = raw.len();
        raw[n - 20] ^= 1;
        fs::write(&f, &raw).unwrap();
        // A power cut in the middle of writing.
        fs::write(d.join(format!("{}.clip.new", ids[3])), "half").unwrap();
        fs::write(d.join("77.body"), "half").unwrap();
        let n = open_at(&d);
        assert_eq!(n.all.len(), 4);
        assert_eq!(
            n.trouble.as_deref(),
            Some("1 saved things could not be opened.")
        );
        assert!(f.exists() && !d.join("77.body").exists());
        assert_eq!(n.text(ids[3]).unwrap(), "text 3");
        fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn delete_and_take_back() {
        let (mut c, d) = store("undo");
        let long = "x".repeat(9000);
        let (a, b) = (copy(&mut c, "a"), copy(&mut c, &long));
        c.pin(a);
        c.delete(|x| !x.pin);
        let fresh = copy(&mut c, "came later");
        c.undo();
        assert_eq!(c.all.len(), 3);
        assert_eq!(c.text(b).unwrap(), long);
        c.delete(|x| x.id == b);
        c.forget();
        flushed(&c);
        assert!(
            !fs::read_dir(&d)
                .unwrap()
                .flatten()
                .any(|f| { f.file_name().to_string_lossy().starts_with(&b.to_string()) })
        );
        let g = c.make(Some(a));
        assert_eq!(c.drop_group(g), "New group is gone. Its things are in All.");
        c.undo();
        assert_eq!((c.groups.len(), c.get(a).unwrap().group), (1, g));
        // Quanta ends right after a delete: the thing stays deleted.
        c.delete(|x| x.id == fresh);
        flushed(&c);
        assert_eq!(open_at(&d).all.len(), 1);
        fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn delete_the_chosen_or_all() {
        let (mut c, d) = store("chosen");
        let ids: Vec<u64> = (0..5).map(|i| copy(&mut c, &format!("n{i}"))).collect();
        let g = c.make(Some(ids[1]));
        c.pin(ids[0]);
        let left = |c: &Clips| -> Vec<usize> { (0..5).filter(|i| c.get(ids[*i]).is_some()).collect() };
        let r = Rect::new(0.0, 0.0, 1040.0, 434.0);
        let mut b = crate::bar::Bar::new(false, (92.0, 30.0), &mut c);
        let mut act = |a: Act, c: &mut Clips| b.act(&a, None, c, r);
        act(Act::Many(1), &mut c);
        // A second click takes it out again. A pinned thing goes too when you choose it.
        for i in [0, 2, 3, 3] {
            act(Act::Clip(ids[i]), &mut c)
        }
        assert_eq!(left(&c), [0, 1, 2, 3, 4], "choosing deletes nothing");
        act(Act::Many(2), &mut c);
        assert_eq!(left(&c), [1, 3, 4]);
        act(Act::Undo, &mut c);
        assert_eq!(left(&c), [0, 1, 2, 3, 4]);
        // In a group only that group goes, and what is pinned stays.
        act(Act::Tab(g), &mut c);
        act(Act::Many(1), &mut c);
        act(Act::Many(3), &mut c);
        assert_eq!(left(&c), [0, 2, 3, 4]);
        act(Act::Tab(0), &mut c);
        act(Act::Many(1), &mut c);
        act(Act::Many(3), &mut c);
        assert_eq!(left(&c), [0]);
        fs::remove_dir_all(d).unwrap()
    }
    /// What File Explorer would do, without a mouse: files go onto the shelf by their real door, and out again.
    #[test]
    fn files_through_the_door() {
        let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
        let all = vec!["C:\\a\\Old notes.txt".to_string(), "D:\\کل.pdf".into()];
        let o = carry_files(&all).unwrap();
        let d = crate::bar::door();
        let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe {
            d.DragEnter(&o, Default::default(), POINTL::default(), &mut e).unwrap();
            assert!(matches!(crate::ui::next(), Some(crate::ui::Ev::Near(true))));
            // Never "move": after that File Explorer would delete them.
            assert_eq!(e, DROPEFFECT_COPY);
            d.Drop(&o, Default::default(), POINTL::default(), &mut e).unwrap();
        }
        assert!(matches!(crate::ui::next(), Some(crate::ui::Ev::Laid(v)) if v == all))
    }
    /// What a browser gives when you drag a link out of it: only the text.
    #[test]
    fn a_link_through_the_door() {
        use crate::ui::{Ev, next};
        let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
        let text = |t: &str| {
            let c = Clip { id: 1, when: 0, pin: false, group: 0, from: String::new(), mark: 0, len: 0, thing: Thing::Text(t.into()) };
            carried(&c, t.as_bytes().to_vec()).unwrap()
        };
        let d = crate::bar::door();
        let mut e = DROPEFFECT_COPY;
        unsafe {
            let o = text("https://a.com/x.zip");
            d.DragEnter(&o, Default::default(), POINTL::default(), &mut e).unwrap();
            assert!(matches!(next(), Some(Ev::NearLink)));
            d.Drop(&o, Default::default(), POINTL::default(), &mut e).unwrap();
            assert!(matches!(next(), Some(Ev::Laid(v)) if v == ["https://a.com/x.zip"]));
            // Words are not a link, and nothing happens.
            e = DROPEFFECT_COPY;
            d.DragEnter(&text("some words"), Default::default(), POINTL::default(), &mut e).unwrap();
            assert!(next().is_none() && e == windows::Win32::System::Ole::DROPEFFECT_NONE);
        }
    }
    #[test]
    fn a_secret_does_not_stay() {
        let (mut c, d) = store("secret");
        let (a, b) = (copy(&mut c, "hello"), copy(&mut c, " sk-0123456789abcdef\n"));
        assert!(!c.drop_text("sk-0123"), "only the whole text");
        assert!(c.drop_text("sk-0123456789abcdef"));
        c.undo();
        assert_eq!((c.get(a).is_some(), c.get(b).is_some()), (true, false));
        flushed(&c);
        assert_eq!(open_at(&d).all.len(), 1);
        fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn tools_beside_the_clipboard() {
        use crate::notch::{Tab, TABS, TALK};
        use std::time::{Duration, Instant};
        let (mut c, d) = store("tabs");
        copy(&mut c, "hello");
        let mut b = crate::bar::Bar::new(true, (92.0, 30.0), &mut c);
        b.act(&Act::Search, None, &mut c, Rect::default());
        b.char('h');
        assert!(b.stays() && b.types());
        // In the timer you type a reminder. While it is there the notch stays.
        b.turn(Tab::Time, &mut c);
        assert!(!b.stays() && !b.types());
        b.char('x');
        assert!(b.stays() && b.types() && b.due.s == "x");
        assert!(b.back() && !b.stays() && b.due.s.is_empty());
        // Files over it hold it open too, and then it stays a moment.
        b.turn(Tab::Files, &mut c);
        b.hangs(true);
        assert!(b.stays() && !b.types());
        b.hangs(false);
        assert!(!b.stays() && b.out_at.is_some());
        // The volume needs no keyboard, and what you type there goes nowhere.
        b.turn(Tab::Loud, &mut c);
        b.char('x');
        assert!(!b.stays() && !b.types() && b.sel == Some(Tab::Loud.act()));
        // It shrank away from under the mouse: that is not leaving.
        b.mouse(false);
        assert!(b.out_at.unwrap() - Instant::now() > Duration::from_secs(2));
        b.mouse(true);
        b.mouse(false);
        assert!(b.out_at.unwrap() - Instant::now() < Duration::from_millis(400));
        b.turn(Tab::Clips, &mut c);
        assert!(b.stays(), "your search is still there");
        assert!(TABS.iter().all(|t| t.act() != TALK));
        fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn a_shorter_text_leaves_nothing_behind() {
        let (mut c, d) = store("edit");
        let a = copy(&mut c, &"secret ".repeat(3000));
        c.live = None;
        c.edit(a, "short\nnow");
        flushed(&c);
        assert!(!d.join(format!("{a}.body")).exists());
        assert_eq!(
            open_at(&d).get(a).unwrap().thing,
            Thing::Text("short\r\nnow".into())
        );
        fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn pictures() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let f = studio().unwrap();
        let (w, h) = (900u32, 300u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [i as u8, 90, 200, 255]).collect();
        let b =
            unsafe { f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, &px) }
                .unwrap();
        let all = png(&f, &b.cast().unwrap()).unwrap();
        let back = pixels(&open(&f, &all).unwrap()).unwrap();
        assert_eq!((&back.0, back.1, back.2), (&px, w, h));
        let s = pixels(&open(&f, &small(&f, &open(&f, &all).unwrap()).unwrap()).unwrap()).unwrap();
        assert_eq!((s.1, s.2), SMALL);
        let d = dib(&back);
        assert_eq!(
            (d.len(), &d[40..44]),
            (40 + px.len(), &px[(w * 299 * 4) as usize..][..4])
        );
    }
    #[test]
    fn times() {
        let h = 3_600_000;
        let noon = 1_766_664_000_000 / (24 * h) * 24 * h + 12 * h - 5 * h;
        assert_eq!(when(noon - 1000, noon), "Now");
        assert_eq!(when(noon - 24 * h, noon), "Yesterday");
        assert_eq!(when(noon - 3 * 24 * h, noon).len() > 5, true);
        assert!(when(noon - 40 * 24 * h, noon).contains(' '));
    }
}
