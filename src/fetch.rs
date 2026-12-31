//! Downloads from YouTube and Instagram: which links are fine, and the helper program that gets them. yt-dlp and FFmpeg do the work, and Quanta starts them only when you ask. The card is in load.rs.
use crate::{safety, shot};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicIsize, Ordering::SeqCst},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Data::Json::*,
    Win32::{
        Foundation::*,
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::{JobObjects::*, Power::*, Threading::*},
        UI::Shell::{FOLDERID_Pictures, FOLDERID_Videos},
    },
    core::*,
};

/// A page that can be downloaded. Its address is always built again from the id, so nothing else of a copied text reaches another program.
#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    pub tube: bool,
    reel: bool,
    id: String,
}
impl Link {
    /// The first one in these words.
    pub fn find(t: &str) -> Option<Link> {
        // A whole book in the clipboard is no link.
        (t.len() < 4000)
            .then(|| t.split_whitespace().find_map(Link::read))
            .flatten()
    }
    fn read(w: &str) -> Option<Link> {
        let w = match w.split_once("://") {
            Some((s, w)) if s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("http") => w,
            Some(_) => return None,
            None => w,
        };
        let w = w.split('#').next()?;
        let (page, ask) = w.split_once('?').unwrap_or((w, ""));
        let (host, path) = page.split_once('/')?;
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let id = |s: &str, long: std::ops::RangeInclusive<usize>| {
            let fine = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_');
            (long.contains(&s.len()) && s.bytes().all(fine)).then(|| s.to_string())
        };
        match &host.to_ascii_lowercase()[..] {
            h @ ("youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com"
            | "youtu.be") => {
                let v = match parts[..] {
                    [v] if h == "youtu.be" => v,
                    ["watch"] => ask.split('&').find_map(|a| a.strip_prefix("v="))?,
                    ["shorts" | "live" | "embed", v] => v,
                    _ => return None,
                };
                Some(Link {
                    tube: true,
                    reel: false,
                    id: id(v, 11..=11)?,
                })
            }
            "instagram.com" | "www.instagram.com" => {
                let (kind, code) = match parts[..] {
                    [k @ ("p" | "reel" | "reels" | "tv"), c, ..] => (k, c),
                    // "share" links hide the real code.
                    [who, k @ ("p" | "reel" | "tv"), c, ..] if who != "share" => (k, c),
                    _ => return None,
                };
                Some(Link {
                    tube: false,
                    reel: kind != "p",
                    id: id(code, 6..=40)?,
                })
            }
            _ => None,
        }
    }
    pub fn url(&self) -> String {
        match (self.tube, self.reel) {
            (true, _) => format!("https://www.youtube.com/watch?v={}", self.id),
            (_, true) => format!("https://www.instagram.com/reel/{}/", self.id),
            _ => format!("https://www.instagram.com/p/{}/", self.id),
        }
    }
    /// The same for every way to write the same link.
    pub fn key(&self) -> String {
        format!("{} {}", self.site(), self.id)
    }
    pub fn site(&self) -> &'static str {
        if self.tube { "YouTube" } else { "Instagram" }
    }
}

// ---- What there is to get
/// One of the versions YouTube has of the picture or the sound.
#[derive(Default, Clone)]
struct Form {
    id: String,
    /// "none": no picture, or no sound.
    v: String,
    a: String,
    /// The shorter side, so an upright video counts the same.
    high: u32,
    fps: u32,
    size: u64,
    rate: f64,
    lang: i32,
    /// In one piece, not in hundreds of small ones.
    whole: bool,
    hdr: bool,
}
#[derive(Default, Debug, PartialEq)]
struct Pick {
    /// For yt-dlp. Empty: it chooses by itself.
    ids: String,
    high: u32,
    size: u64,
}
fn sound(all: &[Form]) -> Option<&Form> {
    let only = |f: &&Form| f.v == "none" && f.a != "none" && !f.id.contains("drc");
    let best = |aac: bool| {
        all.iter()
            .filter(only)
            .filter(|f| !aac || f.a == "mp4a.40.2")
            .max_by(|a, b| {
                (a.lang, a.whole)
                    .cmp(&(b.lang, b.whole))
                    .then(a.rate.total_cmp(&b.rate))
            })
    };
    // AAC plays everywhere.
    best(true).or(best(false))
}
/// Up to 1080p in H.264, which plays everywhere, or `best`: the most there is.
fn pick(all: &[Form], best: bool) -> Pick {
    let v = all
        .iter()
        .filter(|f| f.v != "none" && f.a == "none" && !f.hdr)
        .filter(|f| best || f.v.starts_with("avc1") && f.high <= 1080)
        .max_by(|a, b| {
            let key = |f: &Form| (f.high, f.fps, f.whole, f.v.starts_with("av01"));
            key(a).cmp(&key(b)).then(a.rate.total_cmp(&b.rate))
        });
    match (v, sound(all)) {
        (Some(v), Some(a)) => Pick {
            ids: format!("{}+{}", v.id, a.id),
            high: v.high,
            size: v.size + a.size,
        },
        _ => Pick::default(),
    }
}
/// The address of the whole picture among all its small and cut ones.
fn whole(all: Vec<String>) -> Option<String> {
    let rank = |u: &str| {
        let how = u
            .split_once("stp=")
            .map_or("", |h| h.1.split('&').next().unwrap_or(""));
        let mut most = u32::MAX;
        for p in how.split('_') {
            let n = |s: &str| s.split('x').next().and_then(|n| n.parse().ok());
            match p.split_at_checked(1) {
                // "c0.135.1080.1080a": only a part of it.
                Some(("c", r)) if r.starts_with(|c: char| c.is_ascii_digit()) => return 0,
                Some(("s" | "p", r)) if r.contains('x') => most = n(r).unwrap_or(1),
                _ => {}
            }
        }
        most
    };
    all.into_iter().max_by_key(|u| rank(u))
}
enum Item {
    /// What yt-dlp knows about it.
    Film(JsonObject),
    Photo(String),
}
struct Post {
    title: String,
    by: String,
    secs: u32,
    forms: Vec<Form>,
    items: Vec<Item>,
    /// How the files are called.
    stem: String,
}
/// Not longer than this, and no half word at the end.
fn short(s: &str, most: usize) -> String {
    let Some((end, _)) = s.char_indices().nth(most) else {
        return s.into();
    };
    let cut = &s[..end];
    match cut.rfind(' ') {
        Some(i) if i > end / 2 => cut[..i].into(),
        _ => cut.into(),
    }
}
/// A name Windows takes, from words somebody else wrote.
fn name(words: &str) -> String {
    let fine = |c: char| {
        let turns = matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if c.is_control() || turns || "\\/:*?\"<>|".contains(c) {
            ' '
        } else {
            c
        }
    };
    let s: String = words.chars().map(fine).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = short(&s, 90);
    let s = s.trim_matches(['.', ' ']);
    let first = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let port = |p| {
        first
            .strip_prefix(p)
            .is_some_and(|n: &str| n.chars().count() == 1)
    };
    let kept = matches!(&first[..], "CON" | "PRN" | "AUX" | "NUL") || port("COM") || port("LPT");
    match s {
        "" => "Download".into(),
        s if kept => format!("{s} video"),
        s => s.into(),
    }
}
fn read(link: &Link, j: &JsonObject) -> std::result::Result<Post, &'static str> {
    let word = |o: &JsonObject, k: &str| {
        o.GetNamedString(&HSTRING::from(k))
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let num = |o: &JsonObject, k: &str| o.GetNamedNumber(&HSTRING::from(k)).unwrap_or(0.0);
    let list = |o: &JsonObject, k: &str| -> Vec<JsonObject> {
        let Ok(a) = o.GetNamedArray(&HSTRING::from(k)) else {
            return vec![];
        };
        (0..a.Size().unwrap_or(0))
            .filter_map(|i| a.GetObjectAt(i).ok())
            .collect()
    };
    if matches!(&word(j, "live_status")[..], "is_live" | "is_upcoming") {
        return Err("live");
    }
    let mut all = list(j, "entries");
    if all.is_empty() {
        all.push(j.clone())
    }
    let mut items = vec![];
    for e in all {
        if !list(&e, "formats").is_empty() {
            items.push(Item::Film(e));
            continue;
        }
        // A video that Instagram does not give looks like a photo here.
        if link.tube || link.reel || num(&e, "duration") > 0.0 {
            return Err("private");
        }
        let pics = list(&e, "thumbnails");
        let pics = pics.iter().map(|t| word(t, "url")).collect();
        items.push(Item::Photo(whole(pics).ok_or("private")?))
    }
    let forms = list(j, "formats")
        .iter()
        .map(|f| {
            let size = num(f, "filesize").max(num(f, "filesize_approx"));
            Form {
                id: word(f, "format_id"),
                v: word(f, "vcodec"),
                a: word(f, "acodec"),
                high: num(f, "width").min(num(f, "height")) as u32,
                fps: num(f, "fps") as u32,
                size: size as u64,
                rate: num(f, "tbr"),
                lang: num(f, "language_preference") as i32,
                whole: word(f, "protocol") == "https",
                hdr: !matches!(&word(f, "dynamic_range")[..], "" | "SDR"),
            }
        })
        // These ids become part of a command.
        .filter(|f| {
            f.id.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        })
        .collect();
    let by = match word(j, "channel") {
        c if link.tube || !c.is_empty() => c,
        _ => word(j, "uploader"),
    };
    let words = word(j, "description");
    let line = words
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let title = match (link.tube, line) {
        (true, _) => word(j, "title"),
        (_, "") => format!("Post {}", link.id),
        (_, l) => short(l, 70),
    };
    let stem = if link.tube {
        name(&title)
    } else {
        name(&format!("{by} - {title}"))
    };
    Ok(Post {
        secs: num(j, "duration") as u32,
        title,
        by,
        forms,
        items,
        stem,
    })
}
/// What went wrong, from the last words of yt-dlp.
fn why(said: &str) -> &'static str {
    let s = said.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| s.contains(w));
    match () {
        _ if has(&["no such option", "requested format"]) => "old",
        _ if has(&["errno 28", "no space left"]) => "full",
        _ if has(&["getaddrinfo", "failed to resolve", "timed out", "unable to connect", "connection", "network is"]) => "net",
        _ if has(&["not a bot", "error 429", "rate-limit", "too many requests"]) => "busy",
        _ if has(&["confirm your age", "age-restricted"]) => "age",
        _ if has(&["your country", "geo restrict", "your location"]) => "place",
        _ if has(&["live event", "premieres in", "live stream"]) => "live",
        _ if has(&["private", "login", "log in", "logged-in", "sign in", "members", "join this channel"]) => "private",
        _ if has(&["unavailable", "not available", "removed", "does not exist", "error 404", "terminated"]) => "gone",
        _ => "old",
    }
}

// ---- Your folders
/// Windows' own folder, how it is called, and ours in it.
pub struct Home(GUID, pub &'static str, pub &'static str);
pub const VIDEOS: Home = Home(FOLDERID_Videos, "Videos", "Downloaded Videos");
pub const SOUNDS: Home = Home(FOLDERID_Videos, "Videos", "Downloaded Sounds");
pub const PHOTOS: Home = Home(FOLDERID_Pictures, "Pictures", "Downloaded Photos");
impl Home {
    fn path(&self) -> Option<PathBuf> {
        Some(shot::folder(&self.0)?.join(self.2))
    }
}
/// They are there from the start, so you see them before the first download.
pub fn homes() {
    for d in [VIDEOS, SOUNDS, PHOTOS].iter().filter_map(Home::path) {
        let _ = fs::create_dir_all(d);
    }
}

// ---- The helper program
/// It and everything it started end together.
static JOB: AtomicIsize = AtomicIsize::new(0);
/// Held while something must not be broken off: finished files on their way to your folder, or a new yt-dlp.
static BUSY: Mutex<()> = Mutex::new(());
type Done<T> = std::result::Result<T, &'static str>;

fn say(t: &str) {
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{t}").and_then(|_| o.flush());
}
/// Only from a whole folder in PATH, never from the folder it works in.
fn tool(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|f| f.is_file())
}
fn end_others() {
    let job = HANDLE(JOB.load(SeqCst) as *mut _);
    for _ in 0..40 {
        // Two counts, then the ids.
        let mut b = [0usize; 257];
        let size = size_of_val(&b) as u32;
        let to = b.as_mut_ptr().cast();
        let kind = JobObjectBasicProcessIdList;
        if unsafe { QueryInformationJobObject(Some(job), kind, to, size, None) }.is_err() {
            return;
        }
        let n = (b[0] >> 32).min(256);
        let me = std::process::id();
        let all: Vec<u32> = b[1..=n].iter().map(|p| *p as u32).filter(|p| *p != me).collect();
        if all.is_empty() {
            return;
        }
        for p in all {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p) {
                    let _ = TerminateProcess(h, 1);
                    let _ = CloseHandle(h);
                }
            }
        }
        thread::sleep(Duration::from_millis(50))
    }
}
/// The laptop does not go to sleep while it downloads, but it may while you choose.
pub(crate) fn awake(on: bool) {
    let how = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
    unsafe { SetThreadExecutionState(how) };
}
fn runs(id: u32) -> bool {
    unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).is_ok_and(|h| {
            let mut code = 0;
            let on = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
            let _ = CloseHandle(h);
            on
        })
    }
}
fn wipe(d: &Path) {
    // Windows lets go of the files of an ended program a moment later.
    for _ in 0..20 {
        if fs::remove_dir_all(d).is_ok() || !d.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(100))
    }
}
pub fn helper(url: &str) {
    // Any other file needs none of this.
    if url == "file" {
        return crate::get::helper();
    }
    let Some(link) = Link::find(url) else { return };
    unsafe {
        if let Ok(h) = CreateJobObjectW(None, None) {
            let mut l = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of_val(&l) as u32;
            let kind = JobObjectExtendedLimitInformation;
            let _ = SetInformationJobObject(h, kind, (&raw const l).cast(), size);
            if AssignProcessToJobObject(h, GetCurrentProcess()).is_ok() {
                JOB.store(h.0 as isize, SeqCst)
            }
        }
    }
    let all = safety::mine().join("fetch");
    let work = all.join(std::process::id().to_string());
    // What older ones left when they broke. One that still runs may be busy with an update or your files.
    for d in fs::read_dir(&all).into_iter().flatten().flatten() {
        if !d.file_name().to_str().and_then(|n| n.parse().ok()).is_some_and(runs) {
            let _ = fs::remove_dir_all(d.path());
        }
    }
    let _ = fs::remove_dir_all(&work);
    if fs::create_dir_all(work.join("t")).is_err() {
        return say("bad\tfull");
    }
    let (tx, asked) = channel();
    let mine = work.clone();
    thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(|l| l.ok()) {
            let _ = tx.send(l);
        }
        // Cancel, or Quanta is gone.
        let _wait = BUSY.lock();
        end_others();
        wipe(&mine);
        std::process::exit(1)
    });
    let (mut how, mut fresh) = (None, false);
    while let Err(e) = go(&link, &work, &mut how, &asked) {
        awake(false);
        say(&format!("bad\t{}", if e == "old" && fresh { "odd" } else { e }));
        let Ok(l) = asked.recv() else { return };
        if l == "update" {
            let _wait = BUSY.lock();
            fresh = true;
            if run(&work, &["-U"], |_| {}).is_err() {
                say("bad\tstuck");
                let _ = asked.recv();
            }
        }
    }
    wipe(&work)
}
fn go(link: &Link, work: &Path, how: &mut Option<String>, asked: &Receiver<String>) -> Done<()> {
    if tool("yt-dlp.exe").is_none() || tool("ffmpeg.exe").is_none() {
        return Err("tools");
    }
    say("look");
    let mut said = String::new();
    let url = link.url();
    let mut args = vec!["-J", "--no-playlist"];
    if !link.tube {
        // Without it a post stops at its first photo.
        args.push("--ignore-no-formats-error")
    }
    args.extend(["--", &url]);
    run(work, &args, |l| {
        if l.starts_with('{') {
            said = l.into()
        }
    })?;
    let j = JsonObject::Parse(&HSTRING::from(&said)).map_err(|_| "old")?;
    let p = read(link, &j)?;
    let (normal, best) = (pick(&p.forms, false), pick(&p.forms, true));
    let films = p.items.iter().filter(|i| matches!(i, Item::Film(_))).count();
    let flat = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    say(&format!(
        "post\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{films}\t{}",
        flat(&p.title),
        flat(&p.by),
        p.secs,
        normal.high,
        normal.size,
        best.high,
        best.size,
        p.items.len() - films
    ));
    if link.tube {
        if how.is_none() {
            *how = Some(asked.recv().map_err(|_| "old")?)
        } else {
            // You chose before it broke, so the card must not ask again.
            say("go\t0\t0\t0")
        }
    }
    awake(true);
    let how = how.as_deref().unwrap_or("");
    let (what, size) = match how {
        "sound" => (
            sound(&p.forms).map_or("ba/b".into(), |s| format!("{}/ba/b", s.id)),
            sound(&p.forms).map_or(0, |s| s.size),
        ),
        "best" if !best.ids.is_empty() => (format!("{}/bv*+ba/b", best.ids), best.size),
        "best" => ("bv*+ba/b".into(), 0),
        _ if !normal.ids.is_empty() => (format!("{}/bv*+ba/b", normal.ids), normal.size),
        _ => ("bv*+ba/bv*".into(), 0),
    };
    // The parts and the finished file are there together for a moment.
    let mut free = 0;
    let at = HSTRING::from(work.as_os_str());
    let known = unsafe { GetDiskFreeSpaceExW(&at, Some(&mut free), None, None) }.is_ok();
    if known && free < size * 2 + (200 << 20) {
        return Err("full");
    }
    let mut got = vec![];
    for (i, it) in p.items.iter().enumerate() {
        let d = work.join(i.to_string());
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).map_err(|_| "full")?;
        got.push(match it {
            Item::Photo(u) => {
                say(&format!("go\t{}\t0\t0", i * 1000 / p.items.len()));
                photo(u, &d)?
            }
            Item::Film(j) => {
                let t = j.Stringify().map_err(|_| "old")?.to_string();
                fs::write(work.join("i.json"), t).map_err(|_| "full")?;
                let mut m = Meter {
                    i,
                    n: p.items.len(),
                    size,
                    ..Default::default()
                };
                film(&d, link, i, how, &what, &mut m)?
            }
        })
    }
    say("join");
    place(got, &p.stem, how == "sound")
}
fn film(d: &Path, link: &Link, i: usize, how: &str, what: &str, m: &mut Meter) -> Done<PathBuf> {
    let url = link.url();
    let nth = (i + 1).to_string();
    let mut args = vec!["--newline", "--progress", "--progress-template"];
    args.push("download:Q %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s %(progress.speed)s");
    args.extend(["--progress-template", "postprocess:P"]);
    args.extend(["-f", what, "-o", "v.%(ext)s", "--no-playlist"]);
    if how != "best" {
        args.extend(["-S", "vcodec:h264,res:1080,acodec:m4a"])
    }
    if how == "sound" {
        args.extend(["-x", "--audio-format", "mp3", "--audio-quality", "192K"])
    } else {
        args.extend(["--merge-output-format", "mp4"])
    }
    let known = [&args[..], &["--load-info-json", "../i.json"]].concat();
    // Now and then the site takes back an address it just gave. A new look gets a new one.
    let done = run(d, &known, |l| m.line(l)).or_else(|e| {
        if matches!(e, "net" | "full") {
            return Err(e);
        }
        *m = Meter {
            i,
            n: m.n,
            size: m.size,
            ..Default::default()
        };
        let again = [&args[..], &["--playlist-items", &nth, "--", &url]].concat();
        run(d, &again, |l| m.line(l))
    });
    done?;
    let made = |e: &str| Some(d.join(format!("v.{e}"))).filter(|f| f.is_file());
    ["mp4", "mp3", "webm", "mkv", "m4a", "mov"]
        .into_iter()
        .find_map(made)
        .ok_or("old")
}
/// From the numbers of yt-dlp to one bar for all parts.
#[derive(Default)]
struct Meter {
    i: usize,
    n: usize,
    /// Of picture and sound together, when it is known.
    size: u64,
    before: f64,
    last: f64,
    all: f64,
    said: Option<Instant>,
}
impl Meter {
    /// In thousandths, and bytes in a second.
    fn read(&mut self, l: &str) -> Option<(u32, u64, u64)> {
        let mut n = l.strip_prefix("Q ")?.split(' ').map(|w| w.parse::<f64>().ok());
        let (now, all, about, fast) = (n.next()??, n.next()?, n.next()?, n.next()?);
        if now < self.last {
            // The next part begins.
            self.before += self.all.max(self.last)
        }
        self.last = now;
        self.all = all.or(about).unwrap_or(0.0);
        let most = (self.before + self.all).max(self.size as f64).max(1.0);
        let done = self.before + now;
        let part = (done / most).min(1.0);
        let fast = fast.unwrap_or(0.0);
        let left = if fast > 0.0 { (most - done).max(0.0) / fast } else { 0.0 };
        let n = self.n.max(1) as f64;
        Some((((self.i as f64 + part) / n * 1000.0) as u32, fast as u64, left as u64))
    }
    fn line(&mut self, l: &str) {
        if l.starts_with('P') && self.n <= 1 {
            return say("join");
        }
        let Some((part, fast, left)) = self.read(l) else {
            return;
        };
        if self.said.is_some_and(|t| t.elapsed().as_millis() < 250) {
            return;
        }
        self.said = Some(Instant::now());
        say(&format!("go\t{part}\t{fast}\t{left}"))
    }
}
/// Starts yt-dlp in this folder and gives every line it says.
fn run(at: &Path, args: &[&str], mut each: impl FnMut(&str)) -> Done<()> {
    let me = tool("yt-dlp.exe").ok_or("tools")?;
    // Its own small files go with the folder, also after a cancel.
    let small = safety::mine().join("fetch").join(std::process::id().to_string()).join("t");
    let mut c = Command::new(me)
        .args(["--ignore-config", "--no-plugin-dirs", "--color", "never", "--socket-timeout", "15"])
        .args(args)
        .current_dir(at)
        .env("TEMP", &small)
        .env("TMP", &small)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags((CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS).0)
        .spawn()
        .map_err(|_| "tools")?;
    let (out, mut bad) = (c.stdout.take().unwrap(), c.stderr.take().unwrap());
    let bad = thread::spawn(move || {
        let mut b = vec![];
        let _ = bad.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    for l in BufReader::new(out).split(b'\n').map_while(|l| l.ok()) {
        each(String::from_utf8_lossy(&l).trim_end())
    }
    let fine = c.wait().is_ok_and(|s| s.success());
    let bad = bad.join().unwrap_or_default();
    if fine {
        return Ok(());
    }
    let last = bad.lines().rev().find(|l| l.contains("rror:"));
    let last = last.or(bad.lines().rev().find(|l| l.starts_with("ERROR")));
    Err(why(last.unwrap_or("")))
}
/// Only from the two places where Instagram keeps its pictures.
fn photo(url: &str, d: &Path) -> Done<PathBuf> {
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|u| u.split_once('/'))
        .ok_or("old")?;
    let fine = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.');
    let known = host.ends_with(".cdninstagram.com") || host.ends_with(".fbcdn.net");
    if !known || !host.bytes().all(fine) {
        return Err("old");
    }
    let host = HSTRING::from(host);
    let path = format!("/{path}");
    let get = || crate::weather::load(PCWSTR(host.as_ptr()), &path, 60 << 20);
    let b = get().or_else(get).ok_or("net")?;
    let f = d.join(format!("v.{}", ending(&b).ok_or("old")?));
    fs::write(&f, b).map_err(|_| "full")?;
    Ok(f)
}
/// By what is in it, not by what it says it is.
fn ending(b: &[u8]) -> Option<&'static str> {
    match b {
        [0xFF, 0xD8, 0xFF, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', b'i', ..] => Some("heic"),
        _ => None,
    }
}
/// Into your folders, only now that everything is whole. One file gets the name of the post, several get a folder with it.
fn place(all: Vec<PathBuf>, stem: &str, sound: bool) -> Done<()> {
    let _wait = BUSY.lock();
    let end = |f: &Path| f.extension().map_or(String::new(), |e| e.to_string_lossy().into());
    let pic = |f: &Path| matches!(&end(f)[..], "jpg" | "png" | "webp" | "heic");
    let many = all.len() > 1;
    let mut said = String::from("done");
    for pics in [false, true] {
        let mine: Vec<_> = (all.iter().enumerate()).filter(|f| pic(f.1) == pics).collect();
        if mine.is_empty() {
            said += "\t";
            continue;
        }
        let home = match (pics, sound) {
            (true, _) => PHOTOS,
            (_, true) => SOUNDS,
            _ => VIDEOS,
        };
        let to = home.path().ok_or("full")?;
        let to = if many { fresh(&to, stem).ok_or("full")? } else { to };
        let mut last = to.clone();
        for (i, f) in mine {
            let name = if many { (i + 1).to_string() } else { stem.into() };
            let new = shot::free(&to, &name, &end(f)).ok_or("full")?;
            // Another disk needs a real copy.
            if fs::rename(f, &new).is_err() && fs::copy(f, &new).is_err() {
                let _ = fs::remove_file(&new);
                return Err("full");
            }
            if !many {
                last = new
            }
        }
        said += &format!("\t{}", last.display())
    }
    say(&said);
    Ok(())
}
/// A new folder, never one that is there already.
fn fresh(d: &Path, name: &str) -> Option<PathBuf> {
    fs::create_dir_all(d).ok()?;
    (1..100)
        .map(|n| match n {
            1 => d.join(name),
            n => d.join(format!("{name} ({n})")),
        })
        .find(|f| fs::create_dir(f).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        let url = |t: &str| Link::find(t).map(|l| l.url());
        let v = Some("https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_string());
        for t in [
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://youtu.be/aqz-KE-bpKQ?si=abc&t=3",
            "HTTPS://M.YouTube.com/watch?app=desktop&v=aqz-KE-bpKQ&list=PL6B3#a",
            "http://youtube.com/shorts/aqz-KE-bpKQ",
            "Look at this: https://www.youtube.com/live/aqz-KE-bpKQ?x=1 nice",
            "youtube.com/watch?v=aqz-KE-bpKQ",
        ] {
            assert_eq!(url(t), v, "{t}")
        }
        let p = |k: &str| Some(format!("https://www.instagram.com/{k}/DhYP0sfDbdw/"));
        assert_eq!(url("https://www.instagram.com/p/DhYP0sfDbdw/?igsh=x"), p("p"));
        assert_eq!(url("https://instagram.com/reels/DhYP0sfDbdw"), p("reel"));
        assert_eq!(url("https://www.instagram.com/nasa/p/DhYP0sfDbdw/"), p("p"));
        for t in [
            "",
            "hello",
            "https://www.youtube.com/",
            "https://www.youtube.com/@somebody",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch?v=aqz-KE-bpK\"",
            "https://youtube.com@evil.com/watch?v=aqz-KE-bpKQ",
            "https://youtube.com.evil.com/watch?v=aqz-KE-bpKQ",
            "https://evil.com/?u=https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "file://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://www.instagram.com/nasa/",
            "https://www.instagram.com/stories/nasa/123456789/",
            "https://www.instagram.com/share/reel/DhYP0sfDbdw/",
            "https://www.instagram.com/p/--exec=calc.exe/",
        ] {
            assert_eq!(url(t), None, "{t}")
        }
    }
    #[test]
    fn names_from_strangers() {
        assert_eq!(name("a/b\\c: \"d\"?\n e"), "a b c d e");
        assert_eq!(name("..\\..\\Windows"), "Windows");
        assert_eq!(name("photo\u{202e}gpj.exe"), "photo gpj.exe");
        assert_eq!(name(" ... "), "Download");
        assert_eq!(name("con.x"), "con.x video");
        assert_eq!(name("Com1"), "Com1 video");
        assert_eq!(name(&"ä".repeat(300)).chars().count(), 90);
        assert_eq!(name("سلام دنیا"), "سلام دنیا");
        assert_eq!(short("one two three", 9), "one two");
        assert_eq!(short("one two", 7), "one two");
    }
    #[test]
    fn picks() {
        let f = |id: &str, v: &str, a: &str, high, size, rate| Form {
            id: id.into(),
            v: v.into(),
            a: a.into(),
            high,
            size,
            rate,
            whole: true,
            ..Default::default()
        };
        let mut all = vec![
            f("139", "none", "mp4a.40.5", 0, 4, 48.0),
            f("140", "none", "mp4a.40.2", 0, 10, 129.0),
            f("140-drc", "none", "mp4a.40.2", 0, 10, 130.0),
            f("251", "none", "opus", 0, 11, 140.0),
            f("18", "avc1.42", "mp4a.40.2", 360, 30, 300.0),
            f("136", "avc1.4D", "none", 720, 90, 1000.0),
            f("299", "avc1.64", "none", 1080, 280, 3500.0),
            f("303", "vp9", "none", 1080, 260, 3300.0),
            f("315", "vp9", "none", 2160, 1400, 18000.0),
            f("401", "av01.0", "none", 2160, 700, 8000.0),
        ];
        let p = |ids: &str, high, size| Pick {
            ids: ids.into(),
            high,
            size,
        };
        assert_eq!(pick(&all, false), p("299+140", 1080, 290));
        assert_eq!(pick(&all, true), p("401+140", 2160, 710));
        // The first language of the video goes before a better sound.
        all.push(Form {
            lang: 10,
            ..f("139-1", "none", "mp4a.40.2", 0, 5, 60.0)
        });
        assert_eq!(pick(&all, false).ids, "299+139-1");
        assert_eq!(pick(&[], false), Pick::default());
    }
    #[test]
    fn the_whole_photo() {
        let u = |s: &str| format!("https://x.fbcdn.net/v/a.jpg?stp={s}&_nc=1");
        let all = [
            "c0.135.1080.1080a_dst-jpg_e35_s1080x1080_tt6",
            "dst-jpg_e35_p1080x1080_tt6",
            "dst-jpg_e35_tt6",
            "dst-jpg_e35_s640x640_sh2.08_tt6",
        ];
        assert_eq!(whole(all.map(u).to_vec()), Some(u("dst-jpg_e35_tt6")));
        let small = vec![u(all[3]), u(all[1]), u(all[0])];
        assert_eq!(whole(small), Some(u(all[1])));
        assert_eq!(whole(vec![]), None);
        assert_eq!(ending(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(ending(b"<html>"), None);
        assert_eq!(photo("https://evil.com/a.jpg", Path::new("x")), Err("old"));
        assert_eq!(photo("https://evil.com/.fbcdn.net/", Path::new("x")), Err("old"));
    }
    #[test]
    fn who_still_runs() {
        assert!(runs(std::process::id()));
        let mut c = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        c.wait().unwrap();
        assert!(!runs(c.id()));
    }
    #[test]
    fn one_bar_for_two_parts() {
        let mut m = Meter {
            n: 1,
            size: 1000,
            ..Default::default()
        };
        assert_eq!(m.read("Q 400 800 NA 100"), Some((400, 100, 6)));
        assert_eq!(m.read("Q 800 800 NA NA"), Some((800, 0, 0)));
        assert_eq!(m.read("Q 100 200 NA 100"), Some((900, 100, 1)));
        assert_eq!(m.read("Q 200 200 NA 100"), Some((1000, 100, 0)));
        assert_eq!(m.read("[download] hello"), None);
        let mut m = Meter {
            i: 1,
            n: 2,
            ..Default::default()
        };
        assert_eq!(m.read("Q 5 NA 10 NA").unwrap().0, 750);
    }
    #[test]
    fn posts() {
        let j = |t: &str| JsonObject::Parse(&HSTRING::from(t)).unwrap();
        let post = Link::find("instagram.com/p/DhYP0sfDbdw").unwrap();
        let reel = Link::find("instagram.com/reel/DhYP0sfDbdw").unwrap();
        let pic = r#""thumbnails":[{"url":"https://a.fbcdn.net/1?stp=dst-jpg"}]"#;
        let t = format!(
            r#"{{"channel":"nasa","description":"\nHi: you\nmore","entries":[{{{pic},"formats":[]}},{{"formats":[{{"format_id":"1"}}]}}]}}"#
        );
        let p = read(&post, &j(&t)).ok().unwrap();
        assert_eq!((&p.title[..], &p.stem[..]), ("Hi: you", "nasa - Hi you"));
        assert!(matches!(p.items[..], [Item::Photo(_), Item::Film(_)]));
        // The still picture of a video is not the video.
        assert_eq!(read(&reel, &j(&format!("{{{pic}}}"))).err(), Some("private"));
        let live = r#"{"live_status":"is_live","formats":[{"format_id":"1"}]}"#;
        assert_eq!(read(&post, &j(live)).err(), Some("live"));
    }
    #[test]
    fn reasons() {
        for (t, w) in [
            ("ERROR: [youtube] x: This video is unavailable", "gone"),
            ("ERROR: [youtube] x: Private video. Sign in if", "private"),
            ("ERROR: [Instagram] x: Instagram sent an empty media response. Check if this post is accessible in your browser without being logged-in.", "private"),
            ("ERROR: Sign in to confirm you're not a bot", "busy"),
            ("ERROR: Sign in to confirm your age", "age"),
            ("ERROR: unable to download video data: HTTP Error 403: Forbidden", "old"),
            ("ERROR: Requested format is not available", "old"),
            ("ERROR: Failed to resolve 'www.youtube.com' ([Errno 11001] getaddrinfo failed)", "net"),
            ("ERROR: unable to write data: [Errno 28] No space left on device", "full"),
            ("yt-dlp: error: no such option: --no-plugin-dirs", "old"),
        ] {
            assert_eq!(why(t), w, "{t}")
        }
    }
}
