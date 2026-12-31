//! The card of a download: which quality or folder, how far it is, and where it went. The work itself is in a helper program: fetch.rs for YouTube and Instagram, get.rs for any other file. Torrents go to Prism, see prism.rs.
use crate::{
    fetch::{Home, PHOTOS, SOUNDS, VIDEOS},
    get::{self, What},
    notch::Dl,
    gfx::*,
    ring::weigh,
    sheet::{Sheet, Want},
    start::Kit,
    ui::*,
};
use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    rc::Rc,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*, System::Threading::CREATE_NO_WINDOW, UI::WindowsAndMessaging::PostMessageW,
};

pub const NAME: &str = "Download";
pub const ICON: &str =
    "M10 3.2v8.8M6.3 8.5L10 12.2l3.7-3.7M3.6 13.4v1a2.4 2.4 0 0 0 2.4 2.4h8a2.4 2.4 0 0 0 2.4-2.4v-1";
/// How somebody without them gets the two programs. It is Windows' own way.
const GET: &str = "winget install yt-dlp.yt-dlp";

/// What you downloaded before, the newest at the end: link, video or sound, photos, title.
const LIST: &str = "downloads.txt";
const KEPT: usize = 5000;
/// The newest that is still there. Of several files only those that are.
// shortcut: a file you moved or renamed counts as gone, follow it by its file number when that is missed
fn have(list: &str, key: &str, there: impl Fn(&str) -> bool) -> Option<[String; 3]> {
    list.lines().rev().find_map(|l| {
        let w: Vec<&str> = l.split('\t').collect();
        let &[k, a, b, title] = &w[..] else {
            return None;
        };
        if k != key {
            return None;
        }
        let keep = |p: &str| if there(p) { p.into() } else { String::new() };
        let (a, b): (String, String) = (keep(a), keep(b));
        (!(a.is_empty() && b.is_empty())).then(|| [a, b, title.into()])
    })
}
fn remember(key: &str, a: &str, b: &str, title: &str) {
    let old = crate::bits::load(LIST).unwrap_or_default();
    let mut all: Vec<&str> = old.lines().collect();
    let new = format!("{key}\t{a}\t{b}\t{title}");
    all.push(&new);
    let from = all.len().saturating_sub(KEPT);
    let _ = crate::bits::save(LIST, &all[from..].join("\n"));
}

#[derive(PartialEq)]
enum Is {
    /// You downloaded it before. Nothing has started yet.
    Have(String, String),
    Looking,
    Choosing,
    /// A file: you see what it is and choose the folder. Nothing is saved yet.
    Ready,
    /// A torrent that was not sent to Prism yet.
    Torrent,
    /// The connection is gone, it goes on by itself.
    Waiting,
    Paused,
    /// Thousandths, bytes in a second, seconds left.
    Going(u32, u64, u64),
    Joining,
    Updating,
    /// The videos or the sound, and the photos.
    Done(String, String),
    Bad(String),
}
/// What the helper found behind the link.
#[derive(Default)]
struct Post {
    title: String,
    by: String,
    secs: u64,
    /// How high it is and how big: up to 1080p, and the most there is.
    normal: (u64, u64),
    best: (u64, u64),
    films: u64,
    photos: u64,
}
/// What any other file adds to it.
#[derive(Default)]
struct Info {
    size: u64,
    /// What is on the disk already.
    done: u64,
    /// Where it comes from.
    host: String,
    /// None: your Downloads folder.
    folder: Option<PathBuf>,
    /// Of each part, in thousandths.
    parts: Vec<u32>,
    /// It can go on where it stops.
    can_pause: bool,
    secs: u64,
    /// Prism is on this laptop.
    prism: bool,
}
/// How it shows in the notch.
pub struct Own {
    pub name: String,
    pub note: String,
    /// In parts of 1. None: nobody knows how long it is.
    pub part: Option<f32>,
    /// Bytes in a second.
    pub fast: u64,
    /// Some(true): paused. None: it cannot pause.
    pub pause: Option<bool>,
    /// What the pill says. None: nothing moves.
    pub pill: Option<Dl>,
    /// What the X does, in words.
    pub off: &'static str,
}
pub struct Load {
    what: What,
    tell: isize,
    /// The helper, when it runs.
    to: Option<ChildStdin>,
    news: Option<Receiver<String>>,
    /// Into `news`, for the folder window and for Prism.
    into: Option<Sender<String>>,
    is: Is,
    file: Info,
    /// The window to choose a folder is open.
    picking: bool,
    /// It was, and now the card comes back.
    pub back: bool,
    /// It just got finished.
    pub ticked: bool,
    /// Another link came while this one was on its way.
    pub second: bool,
    since: Instant,
    post: Post,
    sound: bool,
    /// No small card: you saw the end, or closed the small one.
    pub quiet: bool,
}
/// There is one at a time. The desktop and the card look at the same one.
// shortcut: one download at a time, make a list of them when somebody wants to queue many
pub type Shared = Rc<RefCell<Option<Load>>>;
impl Load {
    /// `tell`: the window that hears of news. Dropping it stops the helper, and that takes its unfinished files with it.
    pub fn new(what: What, tell: isize) -> Load {
        let list = crate::bits::load(LIST).unwrap_or_default();
        let old = have(&list, &what.key(), |p| !p.is_empty() && Path::new(p).exists());
        let mut l = Load::empty(what, tell);
        if let What::Torrent(u) = &l.what {
            l.post.title = torrent_name(u);
            l.file.prism = crate::prism::exe().is_some();
            l.is = Is::Torrent;
            return l;
        }
        match old {
            Some([a, b, title]) => {
                l.post.title = title;
                l.is = Is::Have(a, b)
            }
            None => l.begin(),
        }
        l
    }
    fn empty(what: What, tell: isize) -> Load {
        Load {
            what,
            tell,
            to: None,
            news: None,
            into: None,
            is: Is::Looking,
            since: Instant::now(),
            post: Post::default(),
            file: Info::default(),
            sound: false,
            quiet: false,
            picking: false,
            back: false,
            ticked: false,
            second: false,
        }
    }
    /// The file that was on its way when Quanta or the laptop ended. It goes on, unless you had paused it.
    pub fn resume(tell: isize) -> Option<Load> {
        let b = get::before()?;
        let mut l = Load::empty(What::File(b.url), tell);
        l.post.title = b.name;
        l.file = Info { size: b.size, done: b.done, parts: b.parts, can_pause: true, ..Default::default() };
        match b.paused {
            true => l.is = Is::Paused,
            false => l.begin(),
        }
        Some(l)
    }
    /// Cancel: what is not whole goes away.
    pub fn cancel(all: &Shared) {
        let Some(mut l) = all.borrow_mut().take() else { return };
        if matches!(l.what, What::File(_)) && !matches!(l.is, Is::Have(..) | Is::Done(..)) {
            // With no helper to do it, or one that is just ending, it happens here.
            if (!l.tell("cancel") || l.is == Is::Paused) && !cfg!(test) {
                get::forget()
            }
        }
    }
    fn begin(&mut self) {
        self.since = Instant::now();
        self.is = match self.start() {
            Ok(()) => Is::Looking,
            Err(_) => Is::Bad("odd".into()),
        }
    }
    fn start(&mut self) -> std::io::Result<()> {
        if cfg!(test) {
            // The program of a test is not Quanta.
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        // The link of a file goes through the pipe: some carry a key, and other programs can read a command line.
        let (arg, first) = match &self.what {
            What::Page(l) => (l.url(), None),
            What::File(u) => {
                let kept = get::before().is_some_and(|b| b.url == *u);
                ("file".into(), Some(if kept { "resume".into() } else { format!("new\t{u}") }))
            }
            What::Torrent(_) => return Err(std::io::ErrorKind::Unsupported.into()),
        };
        let mut c = Command::new(std::env::current_exe()?)
            .args(["fetch", &arg])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        let (to, from) = (c.stdin.take().unwrap(), c.stdout.take().unwrap());
        let (tx, news) = channel();
        let tell = self.tell;
        self.into = Some(tx.clone());
        thread::spawn(move || {
            // The "bad" at the end is only heard when it ended without a word.
            let all = BufReader::new(from).lines().map_while(std::io::Result::ok);
            for l in all.chain(["bad\todd".into()]) {
                let _ = tx.send(l);
                let to = Some(HWND(tell as *mut _));
                let _ = unsafe { PostMessageW(to, NEWS, WPARAM(0), LPARAM(0)) };
            }
            let _ = c.wait();
        });
        (self.to, self.news) = (Some(to), Some(news));
        if let Some(t) = first {
            self.tell(&t);
        }
        Ok(())
    }
    /// False: the helper is not there, or not any more.
    fn tell(&mut self, t: &str) -> bool {
        (self.to.as_mut()).is_some_and(|to| writeln!(to, "{t}").and_then(|_| to.flush()).is_ok())
    }
    /// Hands a torrent to Prism, and hears how far it is.
    fn send(&mut self) {
        let What::Torrent(link) = &self.what else { return };
        let (tx, news) = channel();
        let tell = self.tell;
        if !cfg!(test) {
            crate::prism::send(link.clone(), move |l| {
                let heard = tx.send(l).is_ok();
                let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), NEWS, WPARAM(0), LPARAM(0)) };
                heard
            });
        }
        self.news = Some(news);
        self.is = Is::Going(0, 0, 0)
    }
    /// True: something changed.
    pub fn hear(&mut self) -> bool {
        let mut any = false;
        while let Some(l) = self.news.as_ref().and_then(|n| n.try_recv().ok()) {
            any |= self.line(&l)
        }
        any
    }
    fn line(&mut self, l: &str) -> bool {
        let w: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| w.get(i).and_then(|w| w.parse().ok()).unwrap_or(0u64);
        let s = |i: usize| w.get(i).map_or(String::new(), |w| w.to_string());
        // Its pipe ends after the last word.
        if matches!(self.is, Is::Done(..) | Is::Bad(_)) && w[0] == "bad" {
            return false;
        }
        self.is = match w[0] {
            "look" => {
                self.since = Instant::now();
                Is::Looking
            }
            "ready" => {
                self.post = Post { title: s(1), ..Default::default() };
                (self.file.size, self.file.host) = (n(2), s(3));
                Is::Ready
            }
            "folder" => {
                self.picking = false;
                self.back = true;
                if !s(1).is_empty() {
                    self.file.folder = Some(s(1).into())
                }
                return true;
            }
            "post" => {
                self.post = Post {
                    title: s(1),
                    by: s(2),
                    secs: n(3),
                    normal: (n(4), n(5)),
                    best: (n(6), n(7)),
                    films: n(8),
                    photos: n(9),
                };
                if matches!(&self.what, What::Page(l) if l.tube) {
                    Is::Choosing
                } else {
                    Is::Going(0, 0, 0)
                }
            }
            w @ ("go" | "wait") => {
                // yt-dlp's helper says only the first three.
                if let Some(parts) = s(6).split(',').map(|p| p.parse().ok()).collect() {
                    (self.file.done, self.file.size, self.file.parts) = (n(4), n(5), parts);
                } else {
                    (self.file.done, self.file.size) = (n(4), n(5));
                    self.file.parts.clear()
                }
                if w == "go" {
                    self.file.can_pause = n(7) == 1;
                    Is::Going(n(1) as u32, n(2), n(3))
                } else {
                    Is::Waiting
                }
            }
            "join" => Is::Joining,
            "done" => {
                if let What::File(_) | What::Torrent(_) = self.what {
                    (self.file.size, self.file.secs) = (n(3), n(4));
                    self.post.title = crate::bits::file_name(&s(1));
                }
                remember(&self.what.key(), &s(1), &s(2), &self.post.title);
                self.ticked = true;
                Is::Done(s(1), s(2))
            }
            "bad" => Is::Bad(s(1)),
            _ => return false,
        };
        // The end is always told.
        self.quiet &= !self.over();
        true
    }
    /// The window to choose a folder is open.
    pub fn picking(&self) -> bool {
        self.picking
    }
    pub fn over(&self) -> bool {
        matches!(self.is, Is::Done(..) | Is::Bad(_))
    }
    /// A new link has to wait for it.
    pub fn busy(&self) -> bool {
        // Prism goes on by itself, so a torrent holds nothing up.
        !matches!(self.what, What::Torrent(_)) && matches!(self.is, Is::Going(..) | Is::Joining | Is::Waiting | Is::Paused)
    }
    /// What the small card says while the big one is closed. None: this ends with the big one. The helper finishes an update by itself.
    pub fn small(&self) -> Option<(String, String)> {
        let post = || self.post.title.clone();
        if self.picking {
            return None;
        }
        Some(match &self.is {
            Is::Ready => ("Download this file?".into(), "Nothing is saved yet. Click here to choose.".into()),
            Is::Torrent => ("This is a torrent".into(), "Click here to send it to Prism.".into()),
            Is::Waiting => ("Waiting for the internet".into(), post()),
            Is::Paused => ("Download paused".into(), post()),
            Is::Looking => ("Looking at the link".into(), "It takes a few seconds.".into()),
            Is::Choosing => (
                "Choose the quality".into(),
                "Nothing is downloaded yet. Click here to choose.".into(),
            ),
            Is::Going(part, _, left) => {
                let left = if *left > 0 { format!("{} left", time(*left)) } else { String::new() };
                let all = self.file.size == 0 && matches!(self.what, What::File(_));
                let far = if all { "Downloading".into() } else { format!("Downloading {}%", part / 10) };
                (both(&far, &left), post())
            }
            Is::Joining => ("Almost done".into(), post()),
            Is::Done(a, b) => {
                let one = |h: Home| format!("In {}, in the folder {}.", h.1, h.2);
                let at = match (&a[..], &b[..]) {
                    _ if !matches!(self.what, What::Page(_)) => format!("In {}.", folder_of(a)),
                    ("", _) => one(PHOTOS),
                    (_, "") if self.sound => one(SOUNDS),
                    (_, "") => one(VIDEOS),
                    _ => format!("In the folders {} and {}.", VIDEOS.2, PHOTOS.2),
                };
                (format!("Downloaded: {}", post()), format!("{at} Click to see it."))
            }
            Is::Bad(w) if !self.quiet => {
                let (title, text) = self.wrong(w);
                (title.into(), text)
            }
            Is::Bad(_) | Is::Have(..) | Is::Updating => return None,
        })
    }
    /// For the notch's list. None: nothing is on its way.
    pub fn row(&self) -> Option<Own> {
        let (size, done) = (self.file.size, self.file.done);
        let so_far = || match size {
            0 => format!("{} so far", weigh(done)),
            _ => format!("{} of {}", weigh(done), weigh(size)),
        };
        let file = !matches!(self.what, What::Page(_));
        let (note, part, fast) = match &self.is {
            Is::Going(part, fast, left) if file => {
                let speed = if *fast > 0 { format!("{}/s", weigh(*fast)) } else { String::new() };
                let left = if *left > 0 { format!("{} left", spell(*left, false)) } else { String::new() };
                (both(&both(&so_far(), &speed), &left), (size > 0).then(|| *part as f32 / 1000.0), *fast)
            }
            Is::Going(part, fast, left) => {
                let left = if *left > 0 { format!("{} left", time(*left)) } else { String::new() };
                (both(&format!("{}%", part / 10), &left), Some(*part as f32 / 1000.0), *fast)
            }
            Is::Joining => ("Almost done".into(), Some(1.0), 0),
            Is::Waiting | Is::Paused => {
                let why = if self.is == Is::Paused { "paused" } else { "waiting for the internet" };
                let part = (size > 0).then(|| (done as f64 / size as f64) as f32);
                (both(&so_far(), why), part, 0)
            }
            _ => return None,
        };
        let can = self.file.can_pause && matches!(self.what, What::File(_));
        let pause = can.then_some(self.is == Is::Paused);
        let far = part.map(|k| (k * 1000.0) as u16);
        let pill = match self.is {
            Is::Going(..) => Some(Dl::Fast(fast, far)),
            Is::Waiting => Some(Dl::Waiting(far)),
            Is::Joining => Some(Dl::Saving),
            _ => None,
        };
        // Prism goes on with a torrent whatever you do here.
        let off = if matches!(self.what, What::Torrent(_)) { "Take it off this list" } else { "Stop this download" };
        Some(Own { name: self.post.title.clone(), note, part, fast, pause, pill, off })
    }
    /// Pauses a file, or goes on with it.
    pub fn pause(&mut self) {
        if !matches!(self.what, What::File(_)) || !self.file.can_pause {
            return;
        }
        if self.is == Is::Paused {
            self.begin()
        } else if matches!(self.is, Is::Going(..) | Is::Waiting) {
            self.tell("pause");
            // What it still says is old.
            self.news = None;
            self.is = Is::Paused
        }
    }
    /// What is on your disk: the videos or the sound, and the photos.
    fn files(&self) -> Option<(&str, &str)> {
        match &self.is {
            Is::Have(a, b) | Is::Done(a, b) => Some((a, b)),
            _ => None,
        }
    }
    fn went(&self) -> String {
        let (f, p) = (self.post.films, self.post.photos);
        let one = |n: u64, what: &str, home: Home| {
            let sub = format!("in {}, in the folder {}.", home.1, home.2);
            match n {
                0 => String::new(),
                1 if f + p == 1 => format!("The {what} is {sub}"),
                1 => format!("1 {what} is {sub}"),
                n => format!("{n} {what}s are {sub}"),
            }
        };
        if self.sound {
            return one(1, "sound", SOUNDS).replace("1 sound", "The sound");
        }
        let t = format!("{} {}", one(f, "video", VIDEOS), one(p, "photo", PHOTOS));
        t.trim().into()
    }
    fn wrong(&self, w: &str) -> (&'static str, String) {
        let site = self.what.site();
        let tube = matches!(&self.what, What::Page(l) if l.tube);
        let file = !matches!(self.what, What::Page(_));
        let (a, b) = match w {
            "page" => ("That is a web page, not a file", "Nothing was saved. If it needs a login: Quanta never uses yours."),
            "login" => ("The server says no", "It may need a login, and Quanta never uses yours."),
            "gone" if file => ("It is not there any more", "The link is wrong, old, or the file was removed."),
            "busy" if file => ("Too many at once", "The server wants a break. Try again in an hour."),
            "server" => ("The server has a problem", "Try again later."),
            "unsafe" => ("This is not safe", "The server sends you from a safe address to an open one."),
            "cert" => ("This is not safe", "The server's safety certificate is wrong."),
            "broke" => ("It keeps breaking off", "This server cannot go on where it stopped."),
            "lost" => ("It could not go on", "The unfinished file is gone."),
            "off" => ("Prism says no", "Prism, Settings, MCP & CLI, switch on \"Let AI agents and scripts use Prism\"."),
            "prism" => ("Prism could not do it", "Look in Prism itself."),
            "tools" => (
                "Two free programs are missing",
                "Downloads need yt-dlp and FFmpeg. Copy the command, run it in Terminal, then restart the laptop.",
            ),
            "private" if tube => (
                "This video is private",
                "Only people with a login can see it, and Quanta never uses yours.",
            ),
            "private" => (
                "This post is private or gone",
                "Only public posts work. Quanta never uses your login.",
            ),
            "gone" => ("It is not there any more", "The link is wrong or the video was removed."),
            "live" => ("This one is live", "Try again when the live video is over."),
            "age" => ("Only for adults", "It needs a login, and Quanta never uses yours."),
            "place" => ("Not in your country", "The owner blocked it where you are."),
            "net" => ("No internet", "The connection broke. Check it and try again."),
            "full" => (
                "It could not be saved",
                "Your disk is almost full, or the folder cannot be written.",
            ),
            "busy" => {
                return (
                    "Too many at once",
                    format!("{site} wants a break. Try again in an hour."),
                );
            }
            "old" => {
                return (
                    "This did not work",
                    format!("{site} may have changed something. An update of yt-dlp often helps."),
                );
            }
            "stuck" => (
                "The update did not work",
                "yt-dlp could not change itself. Update it the way you installed it.",
            ),
            _ => (
                "This did not work",
                "Try again later, or try another link.",
            ),
        };
        (a, b.into())
    }
    fn rows(&self) -> Vec<(&'static str, &'static str, String)> {
        let p = &self.post;
        let size = |b: u64| if b > 0 { weigh(b) } else { String::new() };
        let normal = match p.normal {
            (0, _) => String::new(),
            (h, b) => both(&format!("{h}p"), &size(b)),
        };
        let mut v = vec![("normal", "Video, plays everywhere", normal)];
        if p.best.0 > p.normal.0 {
            v.push(("best", "Best quality", both(&format!("{}p", p.best.0), &size(p.best.1))))
        }
        v.push(("sound", "Only the sound", both("MP3", &size(p.secs * 24_000))));
        v
    }
}

const PICK: u8 = 0;
const WORD: u8 = 1;
const FOLDER: u8 = 2;
const FOLDER_ICON: &str = "M3.4 6.2a1.4 1.4 0 0 1 1.4-1.4h3l1.8 1.9h5.6a1.4 1.4 0 0 1 1.4 1.4v6a1.4 1.4 0 0 1-1.4 1.4H4.8a1.4 1.4 0 0 1-1.4-1.4z";
/// The buttons at the bottom.
#[derive(Clone, Copy)]
enum Do {
    Cancel,
    Close,
    Film,
    Photos,
    Show,
    Update,
    Again,
    Copy,
    Last,
    Download,
    Pause,
    Continue,
    Send,
}
pub struct Card {
    load: Shared,
    /// Your newest download that is still there.
    last: Option<String>,
}
const WIDE: f32 = 430.0;
const ROW: f32 = 46.0;
impl Card {
    pub fn new(load: Shared) -> Card {
        let list = crate::bits::load(LIST).unwrap_or_default();
        let last = list.lines().rev().find_map(|l| {
            let w: Vec<&str> = l.split('\t').collect();
            let mut files = w.get(1..3)?.iter().filter(|p| !p.is_empty());
            files.find(|p| std::path::Path::new(p).exists()).map(|p| p.to_string())
        });
        Card { load, last }
    }
    /// The last one is the bright one.
    fn words(&self) -> Vec<(Do, &'static str)> {
        let l = self.load.borrow();
        let Some(l) = &*l else {
            let mut v = vec![(Do::Close, "Close")];
            v.extend(self.last.as_ref().map(|_| (Do::Last, "Show my last download")));
            return v;
        };
        match &l.is {
            // The bright one starts nothing.
            Is::Have(a, _) => vec![
                (Do::Again, "Download again"),
                (Do::Show, "Show in folder"),
                (if a.is_empty() { Do::Photos } else { Do::Film }, "Open"),
            ],
            Is::Looking | Is::Choosing => vec![(Do::Cancel, "Cancel")],
            Is::Ready => vec![(Do::Cancel, "Cancel"), (Do::Download, "Download")],
            Is::Torrent if l.file.prism => vec![(Do::Cancel, "Cancel"), (Do::Send, "Send to Prism")],
            Is::Torrent => vec![(Do::Cancel, "Close")],
            // Prism has it, so there is nothing to cancel here.
            Is::Going(..) if matches!(l.what, What::Torrent(_)) => vec![(Do::Close, "Close, it goes on")],
            Is::Going(..) if l.file.can_pause && matches!(l.what, What::File(_)) => {
                vec![(Do::Cancel, "Cancel"), (Do::Pause, "Pause"), (Do::Close, "Close, it goes on")]
            }
            Is::Going(..) | Is::Joining => vec![(Do::Cancel, "Cancel"), (Do::Close, "Close, it goes on")],
            Is::Waiting => vec![(Do::Cancel, "Cancel"), (Do::Close, "Close, it waits")],
            Is::Paused => vec![(Do::Cancel, "Cancel"), (Do::Close, "Close"), (Do::Continue, "Continue")],
            Is::Updating => vec![(Do::Close, "Close")],
            Is::Done(a, b) if !a.is_empty() && !b.is_empty() => {
                vec![(Do::Photos, "Open the photos"), (Do::Film, "Open the videos")]
            }
            Is::Done(a, _) if l.post.films + l.post.photos > 1 => {
                let d = if a.is_empty() { Do::Photos } else { Do::Film };
                vec![(d, "Open the folder")]
            }
            Is::Done(a, _) => {
                let play = if matches!(l.what, What::Page(_)) { "Play" } else { "Open" };
                let d = if a.is_empty() { (Do::Photos, "Open") } else { (Do::Film, play) };
                vec![(Do::Show, "Show in folder"), d]
            }
            Is::Bad(w) => {
                let more = match &w[..] {
                    "tools" => (Do::Copy, "Copy the command"),
                    "old" => (Do::Update, "Update yt-dlp"),
                    "gone" | "private" | "age" | "place" | "stuck" | "page" | "login" | "unsafe" | "cert" => {
                        return vec![(Do::Cancel, "Close")];
                    }
                    _ => (Do::Again, "Try again"),
                };
                vec![(Do::Cancel, "Close"), more]
            }
        }
    }
    fn tall(&self) -> f32 {
        match &*self.load.borrow() {
            None => 178.0,
            Some(l) => match l.is {
                Is::Choosing => 164.0 + l.rows().len() as f32 * ROW,
                Is::Looking | Is::Updating => 128.0,
                Is::Ready => 212.0,
                Is::Going(..) | Is::Waiting | Is::Paused if !matches!(l.what, What::Page(_)) => 206.0,
                Is::Going(..) | Is::Joining => 196.0,
                Is::Done(ref a, ref b) if !a.is_empty() && !b.is_empty() => 178.0,
                _ => 158.0,
            },
        }
    }
    /// "Change": Windows' own window for a folder. The card goes and comes back.
    fn folder(&self) {
        let mut l = self.load.borrow_mut();
        let Some(l) = l.as_mut().filter(|l| l.is == Is::Ready) else { return };
        let Some(tx) = l.into.clone() else { return };
        l.picking = true;
        let tell = l.tell;
        thread::spawn(move || {
            let f = crate::watch::pick_folder(tell).unwrap_or_default();
            let _ = tx.send(format!("folder\t{f}"));
            let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), NEWS, WPARAM(0), LPARAM(0)) };
        });
    }
    fn choose(&self, i: usize) {
        let mut l = self.load.borrow_mut();
        let Some(l) = l.as_mut().filter(|l| l.is == Is::Choosing) else {
            return;
        };
        let Some((how, ..)) = l.rows().into_iter().nth(i) else {
            return;
        };
        l.sound = how == "sound";
        l.tell(how);
        l.is = Is::Going(0, 0, 0)
    }
}
impl Sheet for Card {
    fn name(&self) -> String {
        NAME.into()
    }
    fn place(&self, w: f32, h: f32) -> Rect {
        Rect::new(((w - WIDE) / 2.0).round(), (h * 0.3).round(), WIDE, self.tall())
    }
    fn first(&self) -> Option<Act> {
        let choosing = (self.load.borrow().as_ref()).is_some_and(|l| l.is == Is::Choosing);
        Some(if choosing {
            Act::Do(PICK, 0)
        } else {
            Act::Do(WORD, self.words().len() - 1)
        })
    }
    fn wake(&self) -> Option<Instant> {
        let l = self.load.borrow();
        let waits = matches!(l.as_ref()?.is, Is::Looking | Is::Updating | Is::Joining);
        waits.then(|| Instant::now() + Duration::from_millis(400))
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        let word = match *a {
            Act::Do(FOLDER, _) => {
                self.folder();
                return vec![Want::Gone];
            }
            Act::Do(PICK, i) => {
                self.choose(i);
                return self.first().map(Want::Focus).into_iter().collect();
            }
            Act::Do(WORD, i) => self.words().get(i).map(|w| w.0),
            _ => None,
        };
        let Some(word) = word else { return vec![] };
        let made = |photos: bool| {
            let l = self.load.borrow();
            let (a, b) = l.as_ref().and_then(Load::files).unwrap_or_default();
            PathBuf::from(if photos { b } else { a })
        };
        match word {
            Do::Close => vec![Want::Close],
            Do::Cancel => {
                Load::cancel(&self.load);
                vec![Want::Close]
            }
            Do::Download | Do::Pause | Do::Continue | Do::Send => {
                if let Some(l) = &mut *self.load.borrow_mut() {
                    match word {
                        Do::Download => {
                            let to = l.file.folder.clone().unwrap_or_default();
                            l.tell(&format!("go\t{}", to.display()));
                            l.is = Is::Going(0, 0, 0)
                        }
                        Do::Send => l.send(),
                        _ => l.pause(),
                    }
                }
                self.first().map(Want::Focus).into_iter().collect()
            }
            Do::Film => vec![Want::Open(made(false))],
            Do::Photos => vec![Want::Open(made(true))],
            Do::Show => {
                let f = made(made(false).as_os_str().is_empty());
                crate::apps::show_in_folder(&f.to_string_lossy());
                vec![Want::Gone]
            }
            Do::Last => {
                crate::apps::show_in_folder(self.last.as_deref().unwrap_or_default());
                vec![Want::Gone]
            }
            Do::Copy => {
                crate::bits::copy(GET);
                vec![Want::Close]
            }
            Do::Update | Do::Again => {
                if let Some(l) = &mut *self.load.borrow_mut() {
                    let update = matches!(word, Do::Update);
                    // A torrent has no helper: it goes to Prism once more.
                    if matches!(l.what, What::Torrent(_)) {
                        l.send()
                    } else if l.tell(if update { "update" } else { "again" }) {
                        l.since = Instant::now();
                        l.is = if update { Is::Updating } else { Is::Looking }
                    } else {
                        l.begin()
                    }
                }
                self.first().map(Want::Focus).into_iter().collect()
            }
        }
    }
    fn paint(&mut self, p: &mut Page, r: Rect, _: &Kit) {
        self.face(p, r)
    }
}
impl Card {
    fn face(&mut self, p: &mut Page, r: Rect) {
        let (g, x, w) = (p.g, r.x + 22.0, r.w - 44.0);
        let head = |t: &str| {
            g.text(t, Rect::new(x, r.y + 12.0, w, 26.0), 14.5, 500, Align::Left, (INK, 1.0))
        };
        let small = |t: &str, y: f32| {
            g.text(t, Rect::new(x, r.y + y, w, 20.0), 12.5, 400, Align::Left, (DIM, 1.0))
        };
        let long = |t: &str| g.lines(t, Rect::new(x, r.y + 42.0, w, 42.0), 13.5, 20.0, (SOFT, 1.0));
        let shared = self.load.clone();
        match &*shared.borrow() {
            None => {
                head("Download");
                long("Copy a link to a file, YouTube or Instagram, press Win+V and click Download. Or paste it into Start or the notch.");
                small("Files go to Downloads, videos and photos to Videos and Pictures.", 90.0)
            }
            Some(l) => {
                let dots = ".".repeat((l.since.elapsed().as_millis() / 400 % 4) as usize);
                let title = |t: &str| {
                    let b = Rect::new(x, r.y + 42.0, w, 24.0);
                    g.text(t, b, 13.5, 400, if rtl(t) { Align::Right } else { Align::Left }, (SOFT, 1.0))
                };
                let info = || {
                    let q = &l.post;
                    let more = match (q.secs, q.films, q.photos) {
                        (0, f, n) if f + n > 1 => format!("{} things", f + n),
                        (0, ..) => String::new(),
                        (s, ..) => time(s),
                    };
                    both(&q.by, &more)
                };
                if l.second {
                    let b = Rect::new(x, r.y + 12.0, w, 26.0);
                    g.text("One download at a time", b, 12.5, 400, Align::Right, (DIM, 1.0))
                }
                let file = !matches!(l.what, What::Page(_));
                match &l.is {
                    Is::Ready => {
                        head("Download");
                        title(&l.post.title);
                        let size = if l.file.size > 0 { weigh(l.file.size) } else { String::new() };
                        let from = if size.is_empty() { "From" } else { "from" };
                        small(&both(&size, &format!("{from} {}", l.file.host)), 64.0);
                        let b = Rect::new(x, r.y + 98.0, w, 42.0);
                        let k = p.item(Act::Do(FOLDER, 0), b, "Change the folder", Kind::Button);
                        g.pill(b, 11.0, (WHITE, 0.045));
                        p.light(b, 11.0, k);
                        g.icon(FOLDER_ICON, b.x + 22.0, b.y + 21.0, 17.0, 1.4, (SOFT, 1.0), false);
                        let name = l.file.folder.as_deref().map_or("Downloads".into(), |f| crate::bits::file_name(&f.to_string_lossy()));
                        g.text(&name, Rect::new(b.x + 42.0, b.y, b.w - 130.0, b.h), 13.5, 400, Align::Left, (INK, 1.0));
                        let t = Rect::new(b.x + b.w - 90.0, b.y, 74.0, b.h);
                        g.text("Change", t, 12.5, 400, Align::Right, (mix(DIM, WHITE, k), 1.0))
                    }
                    Is::Torrent => {
                        head("This is a torrent");
                        title(&l.post.title);
                        let t = if l.file.prism {
                            "Quanta gives it to Prism and shows how far it is."
                        } else {
                            "Torrents need Prism Download Manager, which is not installed."
                        };
                        g.lines(t, Rect::new(x, r.y + 66.0, w, 40.0), 12.5, 18.0, (DIM, 1.0))
                    }
                    Is::Going(..) | Is::Waiting | Is::Paused if file => {
                        let (part, fast, left) = match l.is {
                            Is::Going(a, b, c) => (a, b, c),
                            _ => (0, 0, 0),
                        };
                        let going = matches!(l.is, Is::Going(..));
                        head(match l.is {
                            Is::Waiting => "Waiting for the internet",
                            Is::Paused => "Paused",
                            _ if matches!(l.what, What::Torrent(_)) => "Prism is downloading",
                            _ => "Downloading",
                        });
                        title(&l.post.title);
                        let (size, done) = (l.file.size, l.file.done);
                        let mut far = match size {
                            _ if done == 0 && size == 0 => "Starting".into(),
                            0 => format!("{} so far", weigh(done)),
                            _ => format!("{} of {}", weigh(done), weigh(size)),
                        };
                        if !going && size > 0 {
                            far += " are safe"
                        }
                        small(&far, 64.0);
                        let whole = [part];
                        let parts = if l.file.parts.is_empty() { &whole[..] } else { &l.file.parts[..] };
                        let n = parts.len() as f32;
                        let wide = (w - 4.0 * (n - 1.0)) / n;
                        for (i, k) in parts.iter().enumerate() {
                            let b = Rect::new(x + i as f32 * (wide + 4.0), r.y + 98.0, wide, 6.0);
                            g.pill(b, 3.0, (WHITE, 0.16));
                            let at = wide * (*k).min(1000) as f32 / 1000.0;
                            if at < 1.0 {
                                continue;
                            }
                            let at = at.max(6.0);
                            if going && *k < 1000 {
                                g.pill(Rect::new(b.x, b.y, at, 6.0), 3.0, (GREEN, 1.0));
                                g.pill(Rect::new(b.x, b.y, (at - 5.0).max(3.0), 6.0), 3.0, (INK, 1.0))
                            } else {
                                g.pill(Rect::new(b.x, b.y, at, 6.0), 3.0, (if going { INK } else { DIM }, 1.0))
                            }
                        }
                        match l.is {
                            Is::Waiting if l.file.can_pause => small("It goes on by itself.", 112.0),
                            Is::Waiting => small("It starts again when the internet is back.", 112.0),
                            Is::Paused => small("It waits until you press Continue.", 112.0),
                            _ => {
                                let mut t = String::new();
                                if fast > 0 {
                                    t = format!("{}/s", weigh(fast))
                                }
                                if left > 0 {
                                    t = both(&t, &format!("{} left", spell(left, false)))
                                }
                                let mut at = x;
                                if size > 0 {
                                    let p = format!("{}%", part / 10);
                                    let wide = g.width(&p, 12.5, 700).ceil();
                                    g.text(&p, Rect::new(x, r.y + 112.0, wide + 4.0, 20.0), 12.5, 700, Align::Left, (INK, 1.0));
                                    at += wide;
                                    if !t.is_empty() {
                                        t = format!(", {t}")
                                    }
                                }
                                g.text(&t, Rect::new(at, r.y + 112.0, w - (at - x), 20.0), 12.5, 400, Align::Left, (DIM, 1.0))
                            }
                        }
                    }
                    Is::Looking => {
                        head(&format!("Looking at the link{dots}"));
                        small("It takes a few seconds.", 40.0)
                    }
                    Is::Updating => {
                        head(&format!("Updating yt-dlp{dots}"));
                        small("It comes from its own page on GitHub, about 20 MB.", 40.0)
                    }
                    Is::Choosing => {
                        head("Download");
                        title(&l.post.title);
                        small(&info(), 66.0);
                        for (i, (_, name, more)) in l.rows().into_iter().enumerate() {
                            let b = Rect::new(r.x + 12.0, r.y + 100.0 + i as f32 * ROW, r.w - 24.0, ROW - 4.0);
                            let k = p.item(Act::Do(PICK, i), b, &both(name, &more), Kind::Button);
                            p.light(b, 11.0, 0.35 + k);
                            let c = (mix(INK, WHITE, k), 1.0);
                            let t = Rect::new(b.x + 14.0, b.y, 200.0, b.h);
                            g.text(name, t, 13.5, 400, Align::Left, c);
                            let t = Rect::new(b.x + 200.0, b.y, b.w - 214.0, b.h);
                            g.text(&more, t, 12.5, 400, Align::Right, (DIM, 1.0))
                        }
                    }
                    Is::Going(..) | Is::Joining | Is::Waiting | Is::Paused => {
                        let (part, fast, left) = match l.is {
                            Is::Going(a, b, c) => (a, b, c),
                            _ => (1000, 0, 0),
                        };
                        head("Downloading");
                        title(&l.post.title);
                        small(&info(), 66.0);
                        let b = Rect::new(x, r.y + 98.0, w, 6.0);
                        g.pill(b, 3.0, (WHITE, 0.16));
                        let at = (b.w * part as f32 / 1000.0).max(6.0);
                        g.pill(Rect::new(b.x, b.y, at, b.h), 3.0, (INK, 1.0));
                        g.dot(b.x + at - 3.0, b.y + 3.0, 5.0, (GREEN, 1.0));
                        let mut t = match l.is {
                            Is::Joining if l.sound => format!("Making the MP3{dots}"),
                            Is::Joining => format!("Putting it together{dots}"),
                            _ => format!("{}%", part / 10),
                        };
                        if fast > 0 {
                            t += &format!(", {} a second", weigh(fast))
                        }
                        if left > 0 {
                            t += &format!(", {} left", time(left))
                        }
                        small(&t, 112.0)
                    }
                    Is::Have(a, b) => {
                        head(&format!("You already have {}", if file { "this file" } else { what(a, b) }));
                        title(&l.post.title);
                        let at = |p: &str| {
                            let d = std::path::Path::new(p).parent()?.file_name()?;
                            Some(d.to_string_lossy().into_owned())
                        };
                        let all: Vec<_> = [a, b].into_iter().filter_map(|p| at(p)).collect();
                        let when = file.then(|| when(a)).flatten().map_or(String::new(), |t| format!(", from {t}"));
                        small(&format!("It is in {}{when}.", all.join(" and ")), 66.0)
                    }
                    Is::Done(..) => {
                        head("Downloaded");
                        title(&l.post.title);
                        let t = match &l.is {
                            Is::Done(a, _) if file => {
                                let took = if l.file.secs > 0 { format!(" in {}", spell(l.file.secs, true)) } else { String::new() };
                                format!("{}{took}. It is in {}.", weigh(l.file.size), folder_of(a))
                            }
                            _ => l.went(),
                        };
                        g.lines(&t, Rect::new(x, r.y + 66.0, w, 40.0), 12.5, 18.0, (DIM, 1.0))
                    }
                    Is::Bad(why) => {
                        let (t, more) = l.wrong(why);
                        head(t);
                        long(&more)
                    }
                }
            }
        }
        let all = self.words();
        let mut at = r.x + r.w - 18.0;
        for (i, (d, name)) in all.iter().enumerate().rev() {
            let wide = g.width(name, 13.5, 400) + 32.0;
            let b = Rect::new(at - wide, r.y + r.h - 54.0, wide, 38.0);
            let bright = i + 1 == all.len() && !matches!(d, Do::Cancel | Do::Close);
            p.button(Act::Do(WORD, i), b, name, bright);
            at -= wide + 8.0
        }
    }
}
/// With a comma, when there are two.
fn both(a: &str, b: &str) -> String {
    let all = [a, b].into_iter().filter(|t| !t.is_empty());
    all.collect::<Vec<_>>().join(", ")
}
fn folder_of(file: &str) -> String {
    let d = Path::new(file).parent().and_then(|d| d.file_name());
    d.map_or("Downloads".into(), |d| d.to_string_lossy().into_owned())
}
/// "yesterday at 18:20", when the file is still there.
fn when(file: &str) -> Option<String> {
    let made = std::fs::metadata(file).ok()?.created().ok()?;
    let ms = made.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
    Some(crate::remind::say(ms, crate::clips::now()).replace("Yesterday", "yesterday").replace("Today", "today"))
}
/// "2 min", or with `exact` "2 min 58 s".
fn spell(s: u64, exact: bool) -> String {
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) if exact => format!("{m} min {s} s"),
        (0, m, _) => format!("{m} min"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}
/// What a torrent is called: what the magnet link says, else the end of the address.
fn torrent_name(u: &str) -> String {
    let said = u.split(['?', '&']).find_map(|p| p.strip_prefix("dn="));
    let end = || u.split(['?', '#']).next().unwrap_or(u).rsplit(['/', '\\']).next().unwrap_or(u);
    let name = match said {
        Some(n) => get::plain(&n.replace('+', " ")),
        None if u.starts_with("magnet:") => "A magnet link".into(),
        None => get::plain(end()),
    };
    name.chars().filter(|c| !c.is_control()).take(120).collect()
}
/// What these files are. Several of a kind are in a folder.
fn what(a: &str, b: &str) -> &'static str {
    let one = |p: &str, ends: &[&str]| ends.iter().any(|e| p.ends_with(e));
    match (a, b) {
        (a, "") if a.ends_with(".mp3") => "the sound of this",
        (a, "") if one(a, &[".mp4", ".webm", ".mkv", ".mov"]) => "this video",
        (_, "") => "these videos",
        ("", b) if one(b, &[".jpg", ".png", ".webp", ".heic"]) => "this photo",
        ("", _) => "these photos",
        _ => "this post",
    }
}
/// 1:02:03, or 4:05.
fn time(s: u64) -> String {
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn had_it_before() {
        let list = "YouTube a\tv1\t\tOld\nInstagram b\tv2\tp2\tPost\nYouTube a\tv3\t\tNew\nbroken";
        let find = |k: &str, gone: &str| have(list, k, |p| !p.is_empty() && p != gone);
        let is = |a: &str, b: &str, t: &str| Some([a, b, t].map(String::from));
        assert_eq!(find("YouTube a", ""), is("v3", "", "New"));
        // You deleted the newer one.
        assert_eq!(find("YouTube a", "v3"), is("v1", "", "Old"));
        assert_eq!(find("Instagram b", "v2"), is("", "p2", "Post"));
        assert_eq!(have(list, "YouTube a", |_| false), None);
        assert_eq!(find("YouTube c", ""), None);
        // Every way to write the link is the same video.
        let key = |t: &str| What::find(t).unwrap().key();
        assert_eq!(key("https://youtu.be/aqz-KE-bpKQ?si=x"), key("youtube.com/shorts/aqz-KE-bpKQ"));
        assert_eq!(key("instagram.com/reel/DhYP0sfDbdw"), key("instagram.com/p/DhYP0sfDbdw"));
    }
    /// Each button of each page can be pressed. "Download again" once stopped the desktop.
    #[test]
    fn buttons() {
        let pages = || {
            let (a, b) = (|| "C:\\none\\a.mp4".to_string(), || "C:\\none\\b.jpg".to_string());
            let bad = ["tools", "old", "net", "odd"].map(|w| Is::Bad(w.into()));
            let mut all = vec![Is::Have(a(), String::new()), Is::Have(String::new(), b()), Is::Have(a(), b())];
            all.extend([Is::Looking, Is::Choosing, Is::Going(1, 2, 3), Is::Joining, Is::Updating]);
            all.extend([Is::Done(a(), String::new()), Is::Done(a(), b())]);
            all.extend(bad);
            all
        };
        for n in 0..pages().len() {
            for i in 0..4 {
                let mut l = Load::new(What::find("https://youtu.be/aqz-KE-bpKQ").unwrap(), 0);
                l.is = pages().remove(n);
                let mut c = Card::new(Rc::new(RefCell::new(Some(l))));
                // Show opens Explorer and Copy takes the clipboard.
                let word = c.words().get(i).map(|w| matches!(w.0, Do::Show | Do::Copy | Do::Last));
                if word == Some(false) {
                    assert!(!c.act(&Act::Do(WORD, i)).is_empty(), "page {n}, button {i}")
                }
            }
        }
    }
    #[test]
    fn small_card() {
        let mut l = Load::new(What::find("https://youtu.be/aqz-KE-bpKQ").unwrap(), 0);
        let says = |l: &Load| l.small().map_or(String::new(), |s| s.0);
        l.is = Is::Looking;
        l.line("post\tA film\tMe\t60\t1080\t1\t1080\t1\t1\t0");
        assert_eq!(says(&l), "Choose the quality");
        l.line("go\t455\t1000\t32");
        assert_eq!(says(&l), "Downloading 45%, 0:32 left");
        // You closed the small one. The end is told all the same.
        l.quiet = true;
        l.line("go\t500\t1000\t30");
        assert!(l.quiet);
        l.line("bad\tnet");
        assert!(!l.quiet);
        assert_eq!(says(&l), "No internet");
        // Seen once is enough.
        l.quiet = true;
        assert_eq!(says(&l), "");
        l.is = Is::Done("C:\\V\\a.mp4".into(), String::new());
        assert_eq!(says(&l), "Downloaded: A film");
        let at = |l: &Load| l.small().unwrap().1;
        assert_eq!(at(&l), "In Videos, in the folder Downloaded Videos. Click to see it.");
        l.sound = true;
        assert_eq!(at(&l), "In Videos, in the folder Downloaded Sounds. Click to see it.");
        assert_eq!(l.went(), "The sound is in Videos, in the folder Downloaded Sounds.");
        l.is = Is::Done(String::new(), "C:\\P\\a.jpg".into());
        assert_eq!(at(&l), "In Pictures, in the folder Downloaded Photos. Click to see it.");
    }
    #[test]
    fn words_for_files() {
        assert_eq!(what("C:\\V\\a.mp4", ""), "this video");
        assert_eq!(what("C:\\V\\a post", ""), "these videos");
        assert_eq!(what("C:\\M\\a.mp3", ""), "the sound of this");
        assert_eq!(what("", "C:\\P\\a.jpg"), "this photo");
        assert_eq!(what("", "C:\\P\\a post. Two"), "these photos");
        assert_eq!(what("C:\\V\\a post", "C:\\P\\a post"), "this post");
        assert_eq!(both("1080p", ""), "1080p");
        assert_eq!(both("1080p", "38 MB"), "1080p, 38 MB");
    }
    /// The helper ended, and then you press "Try again".
    #[test]
    fn again_without_a_helper() {
        let mut l = Load::new(What::find("https://youtu.be/aqz-KE-bpKQ").unwrap(), 0);
        let mut gone = Command::new("cmd").args(["/c", "exit"]).stdin(Stdio::piped()).spawn().unwrap();
        l.to = gone.stdin.take();
        gone.wait().unwrap();
        l.is = Is::Bad("full".into());
        let all: Shared = Rc::new(RefCell::new(Some(l)));
        let mut c = Card::new(all.clone());
        c.act(&Act::Do(WORD, 1));
        // A new one was asked for. In a test there is none, and it says so.
        assert!(all.borrow().as_ref().unwrap().is == Is::Bad("odd".into()));
    }
    /// By hand: the new cards, the pill and the Downloads tab as pictures in the folder QUANTA_LOOK.
    #[test]
    #[ignore]
    fn looks_at_downloads() {
        use crate::{bits, drawer::{Drawer, Got}, notch, pics};
        let to = PathBuf::from(std::env::var_os("QUANTA_LOOK").unwrap());
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let g = Gfx::new().unwrap();
        let save = |name: &str, w: f32, h: f32, draw: &mut dyn FnMut(&mut Page)| {
            let mut flow = Flow::new(false);
            flow.still = true;
            let b = g.keep((w * 1.5) as u32, (h * 1.5) as u32, || {
                g.at(1.5, 0.0, 0.0, || {
                    g.fill(Rect::new(0.0, 0.0, w, h), (SPACE, 1.0));
                    draw(&mut Page { g: &g, flow: &mut flow, hover: None, down: None, items: vec![], clip: None })
                })
            });
            let (px, w, h) = g.pixels(&b.unwrap()).unwrap();
            let px = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            std::fs::write(to.join(format!("{name}.png")), pics::png(&pics::Img { w, h, px }).ok().unwrap()).unwrap();
        };
        // ---- The cards
        let file = |is: Is, f: &dyn Fn(&mut Load)| {
            let mut l = Load::empty(What::find("https://files.example.com/course-material.zip").unwrap(), 0);
            l.post.title = "course-material.zip".into();
            l.file = Info { size: 4_509_715_660, done: 1_932_735_283, host: "files.example.com".into(), parts: vec![560, 540, 520, 480, 440, 420, 340, 270], can_pause: true, secs: 178, prism: true, folder: None };
            l.is = is;
            f(&mut l);
            l
        };
        let torrent = |prism: bool| {
            let mut l = Load::new(What::find("https://files.example.com/open-film-2160p.torrent").unwrap(), 0);
            l.file.prism = prism;
            l
        };
        let here = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let all = [
            file(Is::Ready, &|_| {}),
            file(Is::Going(420, 25_794_560, 120), &|_| {}),
            file(Is::Waiting, &|_| {}),
            file(Is::Done("C:\\Users\\you\\Downloads\\course-material.zip".into(), String::new()), &|_| {}),
            file(Is::Have(here.clone(), String::new()), &|_| {}),
            torrent(true),
            file(Is::Paused, &|_| {}),
            torrent(false),
            file(Is::Bad("page".into()), &|_| {}),
            file(Is::Going(1000, 3_000_000, 0), &|l| {
                l.file.parts = vec![];
                l.file.size = 0;
                l.second = true
            }),
        ];
        let cards: Vec<RefCell<Card>> = all.into_iter().map(|l| RefCell::new(Card::new(Rc::new(RefCell::new(Some(l)))))).collect();
        save("cards", 900.0, 5.0 * 230.0 + 20.0, &mut |p| {
            for (i, c) in cards.iter().enumerate() {
                let mut c = c.borrow_mut();
                let r = Rect::new(10.0 + (i % 2) as f32 * 450.0, 10.0 + (i / 2) as f32 * 230.0, WIDE, c.tall());
                p.g.panel(r, 22.0, 0.5);
                c.face(p, r)
            }
        });
        // ---- The pill
        let runs = |load, focus| notch::Runs { load, focus, ..Default::default() };
        let pills = [
            notch::Runs::default(),
            runs(Some(Dl::Fast(25_794_560, Some(420))), None),
            runs(Some(Dl::Fast(25_794_560, Some(420))), Some((1452, 25))),
            runs(Some(Dl::Done), None),
            runs(Some(Dl::Fast(980_000, None)), None),
            runs(Some(Dl::Waiting(Some(700))), None),
        ];
        save("pills", 620.0, 130.0, &mut |p| {
            for (i, r) in pills.iter().enumerate() {
                let (w, h) = notch::pill_size(p.g, r);
                let b = Rect::new(20.0 + (i % 3) as f32 * 205.0, 10.0 + (i / 3) as f32 * 60.0, w, h);
                notch::body(p.g, b, || notch::pill(p.g, r, b))
            }
        });
        // ---- The Downloads tab
        let got = |name: &str, size, part| Got { name: name.into(), path: name.into(), size, part, when: crate::clips::now() };
        let icons = bits::Shelf::new(0, 0);
        let mut drawer = Drawer::load();
        for (name, loads, own, fast, line, text) in [
            ("tab-copied", vec![got("lab-report.pdf", 2_200_000, false)], None, 0, "You copied this link. Press Enter to download it.", "https://files.example.com/course-material.zip"),
            ("tab-going", vec![got("holiday-photos.zip", 327_155_712, true)], file(Is::Going(420, 25_794_560, 120), &|_| {}).row(), 32_715_571, "", ""),
            ("tab-paused", vec![], file(Is::Paused, &|_| {}).row(), 0, "", ""),
        ] {
            drawer.loads = loads;
            let text = bits::Text::new(text, 4000);
            let sees = notch::Sees { runs: Default::default(), what: 0, drawer: &drawer, own, fast, line: !line.is_empty(), voices: &[], vol: None, dues: &[], icons: &icons };
            let (w, h) = notch::room(notch::Tab::Loads, &sees, (0.0, 0.0));
            save(name, w + 40.0, h + 20.0, &mut |p| {
                let r = Rect::new(20.0, 0.0, w, h);
                notch::body(p.g, r, || {
                    notch::head(p, notch::Tab::Loads, r);
                    notch::page(p, notch::Tab::Loads, &sees, (&text, !text.s.is_empty(), line), false, r)
                })
            });
        }
    }
    #[test]
    fn times() {
        assert_eq!((time(5), time(635), time(3723)), ("0:05".into(), "10:35".into(), "1:02:03".into()))
    }
}
