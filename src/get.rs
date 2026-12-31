//! Downloads of any file: which words are a link, what the server says is behind it, and the helper program that gets it in several parts. It goes on after a lost connection and after a restart. The card is in load.rs.
use crate::{bits, fetch, shot, weather::Open};
use std::{
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::Write,
    os::windows::{
        fs::{FileExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{
            AtomicBool, AtomicU8, AtomicU64, AtomicUsize,
            Ordering::{Relaxed, SeqCst},
        },
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Networking::WinHttp::*,
        Storage::FileSystem::{GetDiskFreeSpaceExW, MoveFileW},
        System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE},
        UI::Shell::FOLDERID_Downloads,
    },
    core::*,
};

// ---- What a link is
/// What can be downloaded.
#[derive(Clone, PartialEq, Debug)]
pub enum What {
    /// YouTube or Instagram: yt-dlp gets it, see fetch.rs.
    Page(fetch::Link),
    File(String),
    /// A magnet link, a link to a .torrent, or such a file. Prism gets it.
    Torrent(String),
}
impl What {
    /// In the clipboard and in Start. A link to a file has to be all there is.
    pub fn find(t: &str) -> Option<What> {
        if let Some(l) = fetch::Link::find(t) {
            return Some(What::Page(l));
        }
        let t = t.trim();
        if t.len() >= 4000 || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        if t.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("magnet:?")) {
            return Some(What::Torrent(t.into()));
        }
        let u = Url::read(t)?;
        let page = u.path.split(['?', '#']).next().unwrap_or("");
        Some(match page.to_ascii_lowercase().ends_with(".torrent") {
            true => What::Torrent(t.into()),
            false => What::File(t.into()),
        })
    }
    /// In the notch's field, where a .torrent file of yours counts too.
    pub fn typed(t: &str) -> Option<What> {
        let f = t.trim().trim_matches('"');
        let torrent = f.to_ascii_lowercase().ends_with(".torrent");
        // Only a whole place on this laptop, "C:\...".
        if torrent && f.get(1..3) == Some(":\\") && Path::new(f).is_file() {
            return Some(What::Torrent(f.into()));
        }
        What::find(t)
    }
    /// Where it comes from, in words.
    pub fn site(&self) -> String {
        match self {
            What::Page(l) => l.site().into(),
            What::File(u) | What::Torrent(u) => Url::read(u).map_or(String::new(), |u| u.host),
        }
    }
    /// To read again with `find`.
    pub fn address(&self) -> String {
        match self {
            What::Page(l) => l.url(),
            What::File(u) | What::Torrent(u) => u.clone(),
        }
    }
    /// The same for every way to write the same thing. It holds no link: some carry a key.
    pub fn key(&self) -> String {
        match self {
            What::Page(l) => l.key(),
            What::File(u) | What::Torrent(u) => {
                let mark = u.split('#').next().unwrap_or("").bytes().fold(0xcbf29ce484222325u64, |h, x| (h ^ x as u64).wrapping_mul(0x100000001b3));
                format!("File {mark:016x}")
            }
        }
    }
}

#[derive(Debug, PartialEq)]
struct Url {
    secure: bool,
    /// Without brackets.
    host: String,
    port: u16,
    /// With what is asked behind "?".
    path: String,
}
impl Url {
    /// Only http and https, and no name or password before the host.
    fn read(u: &str) -> Option<Url> {
        let (scheme, rest) = u.split_once("://")?;
        let secure = match &scheme.to_ascii_lowercase()[..] {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let rest = rest.split('#').next()?;
        let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        if host.contains(['@', '\\', '%']) {
            return None;
        }
        let (host, port) = match host.strip_prefix('[') {
            Some(h) => {
                let (h, after) = h.split_once(']')?;
                (h, after.strip_prefix(':'))
            }
            None => match host.split_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (host, None),
            },
        };
        let port = match port {
            Some(p) => p.parse().ok().filter(|p| *p > 0)?,
            None if secure => 443,
            None => 80,
        };
        if host.is_empty() {
            return None;
        }
        let path = match path.starts_with('/') {
            true => path.into(),
            false => format!("/{path}"),
        };
        Some(Url { secure, host: host.to_ascii_lowercase(), port, path })
    }
}

// ---- Names
/// "%20" back to what it stands for.
pub(crate) fn plain(s: &str) -> String {
    let (b, mut v, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(x), Some(y)) => {
                v.push((x * 16 + y) as u8);
                i += 3
            }
            (c, ..) => {
                v.push(c);
                i += 1
            }
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}
/// A file name Windows takes, from words somebody else wrote. Its ending stays.
fn clean(words: &str) -> String {
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    // Only what is behind the last slash.
    let words = words.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = words
        .chars()
        .map(|c| if c.is_control() || turns(c) || ":*?\"<>|".contains(c) { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches(['.', ' ']);
    let (stem, end) = match s.rsplit_once('.') {
        Some((n, e)) if (1..=10).contains(&e.len()) && e.bytes().all(|c| c.is_ascii_alphanumeric()) => (n, Some(e)),
        _ => (s, None),
    };
    let mut stem: String = stem.chars().take(120).collect();
    stem.truncate(stem.trim_end_matches(['.', ' ']).len());
    let first = stem.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let port = |p| first.strip_prefix(p).is_some_and(|n: &str| n.chars().count() == 1);
    if matches!(&first[..], "CON" | "PRN" | "AUX" | "NUL") || port("COM") || port("LPT") {
        stem.insert(0, '_')
    }
    if stem.is_empty() {
        stem = "download".into()
    }
    match end {
        Some(e) => format!("{stem}.{e}"),
        None => stem,
    }
}
/// What the server calls it, else the end of the address.
fn called(disposition: &str, url: &str) -> String {
    let part = |k: &str| {
        disposition.split(';').map(str::trim).find_map(|p| {
            let (n, v) = p.split_once('=')?;
            n.trim().eq_ignore_ascii_case(k).then(|| v.trim())
        })
    };
    // filename*=UTF-8''na%C3%AFve.txt
    let long = part("filename*").and_then(|v| v.splitn(3, '\'').nth(2)).map(plain);
    let short = part("filename").map(|v| {
        let v = v.trim_matches('"');
        // Some servers send UTF-8 as it is, and Windows reads each byte as a letter.
        let bytes: Option<Vec<u8>> = v.chars().map(|c| u8::try_from(c as u32).ok()).collect();
        bytes.and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| v.into())
    });
    let end = || {
        let u = Url::read(url)?;
        let page = u.path.split(['?', '#']).next()?;
        Some(plain(page.rsplit('/').find(|p| !p.is_empty())?))
    };
    clean(&long.or(short).filter(|n| !n.trim().is_empty()).or_else(end).unwrap_or_default())
}
/// The first name that neither a file nor an unfinished one has. `skip`: names tried before.
fn free(folder: &Path, name: &str) -> Option<String> {
    let (stem, end) = match name.rsplit_once('.') {
        Some((s, e)) => (s, format!(".{e}")),
        None => (name, String::new()),
    };
    (1..1000)
        .map(|n| match n {
            1 => name.to_string(),
            n => format!("{stem} ({n}){end}"),
        })
        .find(|n| !folder.join(n).exists() && !part_of(folder, n).exists())
}
/// The ending of a file that is not whole yet.
pub const PART: &str = ".quanta-part";
fn part_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}{PART}"))
}

// ---- Asking a server
struct Answer {
    // Closed in this order.
    q: Open,
    _to: Open,
    _me: Open,
    code: u32,
}
/// `range`: from this byte, up to and with that one.
fn ask(url: &str, range: Option<(u64, Option<u64>)>, tag: &str) -> std::result::Result<Answer, &'static str> {
    let u = Url::read(url).ok_or("odd")?;
    let ok = |h: *mut c_void| (!h.is_null()).then_some(Open(h)).ok_or("net");
    let why = |e: Error| match (e.code().0 & 0xFFFF) as u32 {
        // It sends you from a safe address to an open one.
        ERROR_WINHTTP_REDIRECT_FAILED => "unsafe",
        ERROR_WINHTTP_SECURE_FAILURE => "cert",
        _ => "net",
    };
    let mut head = String::from("Accept-Encoding: identity\r\n");
    if let Some((a, b)) = range {
        head += &format!("Range: bytes={a}-{}\r\n", b.map_or(String::new(), |b| b.to_string()));
        if !tag.is_empty() {
            head += &format!("If-Range: {tag}\r\n")
        }
    }
    let head: Vec<u16> = head.encode_utf16().collect();
    unsafe {
        let me = ok(WinHttpOpen(w!("Quanta"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(me.0, 10_000, 10_000, 30_000, 30_000).map_err(why)?;
        let to = ok(WinHttpConnect(me.0, &HSTRING::from(&u.host), u.port, 0))?;
        let flags = if u.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let q = ok(WinHttpOpenRequest(to.0, w!("GET"), &HSTRING::from(&u.path), None, None, std::ptr::null(), flags))?;
        let set = |what: u32, v: u32| WinHttpSetOption(Some(q.0), what, Some(&v.to_ne_bytes())).map_err(why);
        set(WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP)?;
        // Never your Windows login, not even at home.
        set(WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH)?;
        // Nor a certificate of yours. Without this answer Windows gives up where a server asks for one.
        let _ = WinHttpSetOption(Some(q.0), WINHTTP_OPTION_CLIENT_CERT_CONTEXT, None);
        WinHttpSendRequest(q.0, Some(&head), None, 0, 0, 0).map_err(why)?;
        WinHttpReceiveResponse(q.0, std::ptr::null_mut()).map_err(why)?;
        let (mut code, mut n) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(q.0, what, None, Some((&raw mut code).cast()), &mut n, std::ptr::null_mut()).map_err(why)?;
        Ok(Answer { q, _to: to, _me: me, code })
    }
}
impl Answer {
    fn head(&self, what: u32) -> String {
        let mut b = [0u16; 2048];
        let mut n = size_of_val(&b) as u32;
        let to = b.as_mut_ptr().cast();
        let got = unsafe { WinHttpQueryHeaders(self.q.0, what, None, Some(to), &mut n, std::ptr::null_mut()) };
        got.map_or(String::new(), |_| String::from_utf16_lossy(&b[..n as usize / 2]))
    }
    /// Where it was sent on to.
    fn url(&self) -> Option<String> {
        let mut b = [0u16; 4200];
        let mut n = size_of_val(&b) as u32;
        let to = b.as_mut_ptr().cast();
        unsafe { WinHttpQueryOption(self.q.0, WINHTTP_OPTION_URL, Some(to), &mut n) }.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize / 2]).trim_end_matches('\0').into())
    }
    /// None: the connection broke. 0: that was all.
    fn read(&self, b: &mut [u8]) -> Option<usize> {
        let mut n = 0;
        unsafe { WinHttpReadData(self.q.0, b.as_mut_ptr().cast(), b.len() as u32, &mut n) }.ok()?;
        Some(n as usize)
    }
    /// "bytes 5-9/100": where it starts, and how long the whole file is.
    fn range(&self) -> Option<(u64, u64)> {
        let t = self.head(WINHTTP_QUERY_CONTENT_RANGE);
        let (span, all) = t.trim().strip_prefix("bytes ")?.split_once('/')?;
        Some((span.split_once('-')?.0.parse().ok()?, all.parse().ok()?))
    }
    /// What tells one version of a file from another: a strong ETag, else when it was changed.
    fn tag(&self) -> String {
        let t = self.head(WINHTTP_QUERY_ETAG);
        let t = match t.is_empty() || t.starts_with("W/") {
            true => self.head(WINHTTP_QUERY_LAST_MODIFIED),
            false => t,
        };
        t.replace(|c: char| c.is_control(), "")
    }
}
/// What is behind a link.
#[derive(Debug)]
struct Found {
    /// Where it really is.
    at: String,
    /// 0 is also: it does not say.
    size: u64,
    tag: String,
    /// It gives any part of the file, and says which version it is: several parts at once, and going on later.
    parts: bool,
    name: String,
}
fn look(url: &str) -> std::result::Result<Found, &'static str> {
    // One byte: the answer says how long the whole file is, and whether parts work.
    let mut a = ask(url, Some((0, Some(0))), "")?;
    // An empty file has no first byte.
    if a.code == 416 {
        a = ask(url, None, "")?
    }
    match a.code {
        200 | 206 => {}
        401 | 403 | 407 => return Err("login"),
        404 | 410 => return Err("gone"),
        429 => return Err("busy"),
        500.. => return Err("server"),
        _ => return Err("odd"),
    }
    let kind = a.head(WINHTTP_QUERY_CONTENT_TYPE).to_ascii_lowercase();
    let disposition = a.head(WINHTTP_QUERY_CONTENT_DISPOSITION);
    if kind.starts_with("text/html") && !disposition.to_ascii_lowercase().starts_with("attachment") {
        return Err("page");
    }
    let range = (a.code == 206).then(|| a.range()).flatten();
    let size = match range {
        Some((_, all)) => all,
        None => a.head(WINHTTP_QUERY_CONTENT_LENGTH).parse().unwrap_or(0),
    };
    let tag = a.tag();
    let at = a.url().unwrap_or_else(|| url.into());
    Ok(Found {
        name: called(&disposition, &at),
        parts: range.is_some() && size > 0 && !tag.is_empty(),
        at,
        size,
        tag,
    })
}

// ---- What is kept, to go on later
#[cfg(not(test))]
const KEPT: &str = "get.txt";
/// One part of the file: from this byte, up to before that one, and how many of them are there.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Span {
    from: u64,
    /// u64::MAX: nobody knows.
    to: u64,
    done: u64,
}
#[derive(Default, PartialEq, Debug)]
struct Kept {
    url: String,
    folder: PathBuf,
    name: String,
    size: u64,
    tag: String,
    paused: bool,
    secs: u64,
    spans: Vec<Span>,
}
impl Kept {
    fn write(&self) -> String {
        let folder = self.folder.to_string_lossy();
        let mut t = format!("1\t{}\t{folder}\t{}\t{}\t{}\t{}\t{}", self.url, self.name, self.size, self.tag, self.paused as u8, self.secs);
        for s in &self.spans {
            t += &format!("\n{}\t{}\t{}", s.from, s.to, s.done)
        }
        t
    }
    fn read(t: &str) -> Option<Kept> {
        let mut lines = t.lines();
        let w: Vec<&str> = lines.next()?.split('\t').collect();
        let &["1", url, folder, name, size, tag, paused, secs] = &w[..] else {
            return None;
        };
        let spans = lines
            .map(|l| {
                let mut n = l.split('\t').map(|n| n.parse().ok());
                Some(Span { from: n.next()??, to: n.next()??, done: n.next()?? })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Kept {
            url: url.into(),
            folder: folder.into(),
            // Only a name, never a place.
            name: (!name.is_empty() && !name.contains(['/', '\\', ':']) && name != "..").then(|| name.into())?,
            size: size.parse().ok()?,
            tag: tag.into(),
            paused: paused == "1",
            secs: secs.parse().ok()?,
            spans: (!spans.is_empty()).then_some(spans)?,
        })
    }
    fn part(&self) -> PathBuf {
        part_of(&self.folder, &self.name)
    }
    fn done(&self) -> u64 {
        self.spans.iter().map(|s| s.done).sum()
    }
}
/// What is waiting from before: its link and name, how far it is, and whether you paused it.
pub struct Before {
    pub url: String,
    pub name: String,
    pub done: u64,
    pub size: u64,
    /// Of each part, in thousandths.
    pub parts: Vec<u32>,
    pub paused: bool,
}
fn kept() -> Option<Kept> {
    Kept::read(&std::fs::read_to_string(kept_file()).ok()?)
}
#[cfg(not(test))]
fn kept_file() -> PathBuf {
    crate::safety::mine().join(KEPT)
}
/// Each test keeps its own, never yours.
#[cfg(test)]
fn kept_file() -> PathBuf {
    tests::KEPT_AT.with_borrow(|p| p.clone())
}
pub fn before() -> Option<Before> {
    let k = kept()?;
    let parts = k.spans.iter().map(|s| thousandths(s.done, s.to - s.from)).collect();
    Some(Before { done: k.done(), url: k.url, name: k.name, size: k.size, parts, paused: k.paused })
}
/// Cancel: nothing of it stays.
pub fn forget() {
    if let Some(k) = kept() {
        let _ = fs::remove_file(k.part());
    }
    let _ = fs::remove_file(kept_file());
}
fn thousandths(done: u64, all: u64) -> u32 {
    if all == 0 || all == u64::MAX { 0 } else { (done as u128 * 1000 / all as u128).min(1000) as u32 }
}

// ---- Getting it
const MOST_PARTS: u64 = 8;
/// Smaller parts are not worth a connection of their own.
const LEAST_PART: u64 = 4 << 20;
fn spans(size: u64, parts: bool) -> Vec<Span> {
    if size == 0 {
        return vec![Span { from: 0, to: u64::MAX, done: 0 }];
    }
    let n = if parts { (size / LEAST_PART).clamp(1, MOST_PARTS) } else { 1 };
    (0..n).map(|i| Span { from: size / n * i, to: if i + 1 == n { size } else { size / n * (i + 1) }, done: 0 }).collect()
}
const GO: u8 = 0;
/// The address does not work any more: look again.
const STALE: u8 = 1;
/// The server has another version now.
const CHANGED: u8 = 2;
/// It cannot be written.
const FULL: u8 = 3;
/// A server without parts broke off too often.
const BROKE: u8 = 4;
const PAUSE: u8 = 5;
/// What the parts share.
struct Run {
    at: String,
    tag: String,
    /// Several parts, and each can go on where it broke.
    parts: bool,
    spans: Vec<Span>,
    done: Vec<AtomicU64>,
    full: Vec<AtomicBool>,
    file: File,
    stop: AtomicU8,
    /// How many parts wait to try again.
    waits: AtomicUsize,
    /// How many parts got whole. Some servers allow only a few connections: the next one is then free.
    freed: AtomicUsize,
}
fn get_part(run: &Run, i: usize) {
    let span = run.spans[i];
    let mut b = vec![0u8; 64 << 10];
    let (mut wait, mut broke) = (1u64, 0);
    let stop = |why| {
        let _ = run.stop.compare_exchange(GO, why, SeqCst, SeqCst);
    };
    while run.stop.load(SeqCst) == GO {
        let mut done = run.done[i].load(SeqCst);
        if !run.parts {
            // It cannot go on in the middle: from the start again.
            done = 0;
            run.done[i].store(0, SeqCst)
        }
        let from = span.from + done;
        let range = run.parts.then(|| (from, Some(span.to - 1)));
        let tag = if run.parts { &run.tag[..] } else { "" };
        match ask(&run.at, range, tag) {
            Ok(a) => {
                let whole = run.spans.last().map_or(0, |s| s.to);
                let fine = match a.code {
                    206 if run.parts => match a.range() {
                        Some((at, all)) if at == from && all == whole && a.tag() == run.tag => true,
                        _ => return stop(CHANGED),
                    },
                    // You asked for a part and got all of it: it is not the same file any more.
                    200 if run.parts => return stop(CHANGED),
                    200 => true,
                    401 | 403 | 404 | 410 | 416 => return stop(STALE),
                    _ => false,
                };
                let (mut at, mut ended) = (from, false);
                while fine && at < span.to {
                    let room = (span.to - at).min(b.len() as u64) as usize;
                    let Some(n) = a.read(&mut b[..room]) else { break };
                    if n == 0 {
                        ended = true;
                        break;
                    }
                    if run.stop.load(SeqCst) != GO {
                        return;
                    }
                    if write_at(&run.file, &b[..n], at).is_err() {
                        return stop(FULL);
                    }
                    at += n as u64;
                    run.done[i].store(at - span.from, SeqCst);
                    wait = 1;
                }
                // When nobody said how long it is, a clean end is the end.
                if at >= span.to || ended && span.to == u64::MAX {
                    run.full[i].store(true, SeqCst);
                    run.freed.fetch_add(1, SeqCst);
                    return;
                }
                if !run.parts && at > 0 {
                    broke += 1;
                    if broke >= 5 {
                        return stop(BROKE);
                    }
                }
            }
            Err("unsafe" | "cert") => return stop(STALE),
            Err(_) => {}
        }
        run.waits.fetch_add(1, SeqCst);
        let freed = run.freed.load(SeqCst);
        wait = (wait * 2).min(8);
        for _ in 0..wait * 5 {
            if run.stop.load(Relaxed) != GO {
                break;
            }
            if run.freed.load(Relaxed) != freed {
                wait = 1;
                break;
            }
            thread::sleep(Duration::from_millis(100))
        }
        run.waits.fetch_sub(1, SeqCst);
    }
}
fn write_at(f: &File, mut b: &[u8], mut at: u64) -> std::io::Result<()> {
    while !b.is_empty() {
        let n = f.seek_write(b, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        (b, at) = (&b[n..], at + n as u64)
    }
    Ok(())
}
/// A file with holes takes no time to make long. FAT disks cannot, and do without.
fn sparse(f: &File, on: bool) {
    let how = on as u8;
    let h = HANDLE(f.as_raw_handle());
    let mut n = 0;
    let _ = unsafe { DeviceIoControl(h, FSCTL_SET_SPARSE, Some((&raw const how).cast()), 1, None, 0, Some(&mut n), None) };
}
fn room(folder: &Path, need: u64) -> bool {
    let mut free = 0;
    let at = HSTRING::from(folder.as_os_str());
    let known = unsafe { GetDiskFreeSpaceExW(&at, Some(&mut free), None, None) }.is_ok();
    !known || free >= need.saturating_add(100 << 20)
}
/// The unfinished file. `new`: nothing of it is there yet.
fn open(k: &Kept, new: bool) -> std::io::Result<File> {
    let part = k.part();
    if new {
        File::create_new(&part)?;
        // Windows then warns before it runs something from the internet.
        let _ = fs::write(format!("{}:Zone.Identifier", part.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    // Nobody else writes into it meanwhile. One that just paused may need a moment to let go.
    let get = || OpenOptions::new().read(true).write(true).share_mode(1 | 4).open(&part);
    let mut got = get();
    for _ in 0..20 {
        if got.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        got = get()
    }
    let f = got?;
    if new && k.size > 0 {
        sparse(&f, true);
        f.set_len(k.size)?
    }
    Ok(f)
}
/// Held while what is kept is written, and for good once you cancelled.
static GONE: Mutex<()> = Mutex::new(());
fn keep(k: &Kept) {
    let _held = GONE.lock();
    let _ = bits::save_to(&kept_file(), k.write());
}
type Say<'a> = &'a mut dyn FnMut(String);
fn report(say: Say, word: &str, k: &Kept, fast: u64, parts: bool) {
    let (done, size) = (k.done(), k.size);
    let left = if fast > 0 && size > done { (size - done) / fast } else { 0 };
    let all: Vec<String> = k.spans.iter().map(|s| thousandths(s.done, s.to - s.from).to_string()).collect();
    say(format!("{word}\t{}\t{fast}\t{left}\t{done}\t{size}\t{}\t{}", thousandths(done, size), all.join(","), parts as u8))
}
/// Gets what `k` says until it is whole, or you pause it. `new`: nothing of it is there yet. `flag`: you press pause.
/// Ok(true): it is there. Ok(false): paused.
fn fetch_all(mut k: Kept, mut new: bool, pause: &AtomicBool, say: Say) -> std::result::Result<bool, &'static str> {
    let began = Instant::now();
    let before = k.secs;
    let (mut changed, mut stale, mut wait) = (0, 0, 1);
    loop {
        // What is behind the link now.
        let f = loop {
            if pause.load(SeqCst) {
                k.paused = true;
                if !new {
                    keep(&k)
                }
                return Ok(false);
            }
            match look(&k.url) {
                Ok(f) => break f,
                Err("net" | "server" | "busy") => {
                    report(say, "wait", &k, 0, false);
                    thread::sleep(Duration::from_secs(wait));
                    wait = (wait * 2).min(8)
                }
                Err(e) => return Err(e),
            }
        };
        wait = 1;
        // Not the same file, or it cannot go on where it was: from the start, never two files in one.
        let same = f.parts && f.size == k.size && f.tag == k.tag && fs::metadata(k.part()).is_ok_and(|m| m.len() == k.size);
        if new || !same {
            let parts = f.parts && changed < 2;
            if !new {
                let _ = fs::remove_file(k.part());
            }
            (k.size, k.tag, k.secs) = (f.size, f.tag.clone(), 0);
            k.spans = spans(f.size, parts);
        }
        let parts = f.parts && changed < 2;
        if !room(&k.folder, k.size.saturating_sub(k.done())) {
            return Err("full");
        }
        let fresh = new || !same;
        let file = open(&k, fresh).map_err(|_| "full")?;
        new = false;
        k.paused = false;
        keep(&k);
        let run = Arc::new(Run {
            at: f.at,
            tag: f.tag,
            parts,
            spans: k.spans.clone(),
            done: k.spans.iter().map(|s| AtomicU64::new(s.done)).collect(),
            full: k.spans.iter().map(|s| AtomicBool::new(s.done >= s.to - s.from)).collect(),
            file,
            stop: AtomicU8::new(GO),
            waits: AtomicUsize::new(0),
            freed: AtomicUsize::new(0),
        });
        for i in 0..run.spans.len() {
            if !run.full[i].load(SeqCst) {
                let run = run.clone();
                thread::spawn(move || get_part(&run, i));
            }
        }
        let (mut last, mut then, mut fast, mut told, mut idle) = (k.done(), Instant::now(), 0.0, None, Instant::now());
        let why = loop {
            thread::sleep(Duration::from_millis(100));
            if pause.load(SeqCst) {
                let _ = run.stop.compare_exchange(GO, PAUSE, SeqCst, SeqCst);
            }
            let stop = run.stop.load(SeqCst);
            let whole = run.full.iter().all(|f| f.load(SeqCst));
            if stop == GO && !whole && told.is_some_and(|t: Instant| t.elapsed() < Duration::from_millis(1000)) {
                continue;
            }
            // Only what is really on the disk counts.
            let got: Vec<u64> = run.done.iter().map(|d| d.load(SeqCst)).collect();
            if run.file.sync_data().is_err() {
                break FULL;
            }
            for (s, d) in k.spans.iter_mut().zip(got) {
                s.done = d
            }
            k.secs = before + began.elapsed().as_secs();
            k.paused = stop == PAUSE;
            keep(&k);
            let now = k.done();
            if now > last {
                (idle, stale) = (Instant::now(), 0);
            }
            let t = then.elapsed().as_secs_f64().max(0.001);
            let new_fast = now.saturating_sub(last) as f64 / t;
            fast = if fast > 0.0 && new_fast > 0.0 { (fast + new_fast) / 2.0 } else { new_fast };
            (last, then) = (now, Instant::now());
            if whole {
                return finish(k, run, before + began.elapsed().as_secs(), say).map(|_| true);
            }
            if stop != GO {
                break stop;
            }
            let working = run.full.iter().filter(|f| !f.load(SeqCst)).count();
            let waits = run.waits.load(SeqCst) >= working && idle.elapsed() > Duration::from_secs(3);
            report(say, if waits { "wait" } else { "go" }, &k, if waits { 0 } else { fast as u64 }, parts);
            told = Some(Instant::now())
        };
        if why == PAUSE {
            return Ok(false);
        }
        // Parts that still hang on the old address must be gone before the file is opened again.
        while Arc::strong_count(&run) > 1 {
            thread::sleep(Duration::from_millis(100))
        }
        drop(run);
        match why {
            FULL => return Err("full"),
            BROKE => return Err("broke"),
            CHANGED => {
                changed += 1;
                // Forget what there is: the next look starts it again.
                k.tag.clear()
            }
            _ => {
                stale += 1;
                if stale > 3 {
                    return Err("login");
                }
                thread::sleep(Duration::from_secs(stale))
            }
        }
    }
}
/// Under its real name, and never over another file.
fn finish(k: Kept, run: Arc<Run>, secs: u64, say: Say) -> std::result::Result<(), &'static str> {
    let size = match k.size {
        0 => k.done(),
        n => n,
    };
    run.file.set_len(size).map_err(|_| "full")?;
    sparse(&run.file, false);
    run.file.sync_all().map_err(|_| "full")?;
    let part = HSTRING::from(k.part().as_os_str());
    let mut name = k.name.clone();
    for _ in 0..20 {
        // Somebody else may have made a file of this name meanwhile.
        if k.folder.join(&name).exists() {
            name = free(&k.folder, &k.name).ok_or("full")?
        }
        let to = k.folder.join(&name);
        // This one never writes over a file.
        if unsafe { MoveFileW(&part, &HSTRING::from(to.as_os_str())) }.is_ok() {
            let _ = fs::remove_file(kept_file());
            say(format!("done\t{}\t\t{size}\t{secs}", to.display()));
            return Ok(());
        }
        thread::sleep(Duration::from_millis(200))
    }
    Err("full")
}

// ---- The helper program
fn say(t: String) {
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{t}").and_then(|_| o.flush());
}
/// What the desktop tells it first: "new" and a link, or "resume". Then "go" and a folder, "pause", "cancel".
/// When the desktop is gone it ends, and what it has stays for the next time.
pub fn helper() {
    let (tx, asked) = std::sync::mpsc::channel();
    let pause = Arc::new(AtomicBool::new(false));
    let flag = pause.clone();
    thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(|l| l.ok()) {
            match &l[..] {
                "cancel" => {
                    let _held = GONE.lock();
                    forget();
                    std::process::exit(0)
                }
                "pause" => flag.store(true, SeqCst),
                _ => {
                    let _ = tx.send(l);
                }
            }
        }
        std::process::exit(1)
    });
    let Ok(first) = asked.recv() else { return };
    let url = match first.split_once('\t') {
        Some(("new", url)) => Some(url.to_string()),
        _ => None,
    };
    loop {
        let done = match &url {
            Some(url) => new_one(url, &asked, &pause),
            None => go_on(&pause),
        };
        fetch::awake(false);
        match done {
            Ok(()) => return,
            Err(e) => say(format!("bad\t{e}")),
        }
        // "Try again".
        if asked.recv().is_err() {
            return;
        }
        // What is kept goes on, else it looks at the link once more.
        if url.is_none() || before().map(|b| b.url) == url {
            if let Err(e) = go_on(&pause) {
                say(format!("bad\t{e}"))
            }
            return;
        }
    }
}
fn told(word: String) {
    fetch::awake(!word.starts_with("wait"));
    say(word)
}
fn go_on(pause: &AtomicBool) -> std::result::Result<(), &'static str> {
    let k = kept().ok_or("lost")?;
    say("look".into());
    fetch_all(k, false, pause, &mut told).map(|_| ())
}
fn new_one(url: &str, asked: &std::sync::mpsc::Receiver<String>, pause: &AtomicBool) -> std::result::Result<(), &'static str> {
    say("look".into());
    let f = look(url)?;
    let host = Url::read(&f.at).map_or(String::new(), |u| u.host);
    say(format!("ready\t{}\t{}\t{host}", f.name, f.size));
    // Nothing is saved before you say where.
    let folder = loop {
        let Ok(l) = asked.recv() else { return Ok(()) };
        if let Some(("go", d)) = l.split_once('\t') {
            break PathBuf::from(d);
        }
    };
    let folder = match folder.as_os_str().is_empty() {
        true => shot::folder(&FOLDERID_Downloads).ok_or("full")?,
        false => folder,
    };
    fs::create_dir_all(&folder).map_err(|_| "full")?;
    // A paused one from before gives way.
    forget();
    let k = Kept {
        url: url.into(),
        name: free(&folder, &f.name).ok_or("full")?,
        folder,
        size: f.size,
        tag: f.tag,
        spans: spans(f.size, f.parts),
        ..Default::default()
    };
    fetch_all(k, true, pause, &mut told).map(|_| ())
}

#[cfg(test)]
mod tests;
