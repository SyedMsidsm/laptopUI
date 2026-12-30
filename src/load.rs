//! The card of a download: which quality, how far it is, and where it went. The work itself is in fetch.rs, in a helper program.
use crate::{
    fetch::{Home, Link, PHOTOS, SOUNDS, VIDEOS},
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
    path::PathBuf,
    process::{ChildStdin, Command, Stdio},
    rc::Rc,
    sync::mpsc::{Receiver, channel},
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
pub struct Load {
    link: Link,
    tell: isize,
    /// The helper, when it runs.
    to: Option<ChildStdin>,
    news: Option<Receiver<String>>,
    is: Is,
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
    pub fn new(link: Link, tell: isize) -> Load {
        let list = crate::bits::load(LIST).unwrap_or_default();
        let old = have(&list, &link.key(), |p| {
            !p.is_empty() && std::path::Path::new(p).exists()
        });
        let mut l = Load {
            link,
            tell,
            to: None,
            news: None,
            is: Is::Looking,
            since: Instant::now(),
            post: Post::default(),
            sound: false,
            quiet: false,
        };
        match old {
            Some([a, b, title]) => {
                l.post.title = title;
                l.is = Is::Have(a, b)
            }
            None => l.begin(),
        }
        l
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
        let mut c = Command::new(std::env::current_exe()?)
            .args(["fetch", &self.link.url()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        let (to, from) = (c.stdin.take().unwrap(), c.stdout.take().unwrap());
        let (tx, news) = channel();
        let tell = self.tell;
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
        Ok(())
    }
    /// False: the helper is not there, or not any more.
    fn tell(&mut self, t: &str) -> bool {
        (self.to.as_mut()).is_some_and(|to| writeln!(to, "{t}").and_then(|_| to.flush()).is_ok())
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
                if self.link.tube {
                    Is::Choosing
                } else {
                    Is::Going(0, 0, 0)
                }
            }
            "go" => Is::Going(n(1) as u32, n(2), n(3)),
            "join" => Is::Joining,
            "done" => {
                remember(&self.link.key(), &s(1), &s(2), &self.post.title);
                Is::Done(s(1), s(2))
            }
            "bad" => Is::Bad(s(1)),
            _ => return false,
        };
        // The end is always told.
        self.quiet &= !self.over();
        true
    }
    pub fn over(&self) -> bool {
        matches!(self.is, Is::Done(..) | Is::Bad(_))
    }
    /// A new link has to wait for it.
    pub fn busy(&self) -> bool {
        matches!(self.is, Is::Going(..) | Is::Joining)
    }
    /// What the small card says while the big one is closed. None: this ends with the big one. The helper finishes an update by itself.
    pub fn small(&self) -> Option<(String, String)> {
        let post = || self.post.title.clone();
        Some(match &self.is {
            Is::Looking => ("Looking at the link".into(), "It takes a few seconds.".into()),
            Is::Choosing => (
                "Choose the quality".into(),
                "Nothing is downloaded yet. Click here to choose.".into(),
            ),
            Is::Going(part, _, left) => {
                let left = if *left > 0 { format!("{} left", time(*left)) } else { String::new() };
                (both(&format!("Downloading {}%", part / 10), &left), post())
            }
            Is::Joining => ("Almost done".into(), post()),
            Is::Done(a, b) => {
                let one = |h: Home| format!("In {}, in the folder {}.", h.1, h.2);
                let at = match (&a[..], &b[..]) {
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
    /// For the notch: its name, how far it is in words, and in parts of 1. None: nothing is on its way.
    pub fn row(&self) -> Option<(String, String, f32)> {
        let (note, k) = match &self.is {
            Is::Going(part, _, left) => {
                let left = if *left > 0 { format!("{} left", time(*left)) } else { String::new() };
                (both(&format!("{}%", part / 10), &left), *part as f32 / 1000.0)
            }
            Is::Joining => ("Almost done".into(), 1.0),
            _ => return None,
        };
        Some((self.post.title.clone(), note, k))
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
        let site = self.link.site();
        let (a, b) = match w {
            "tools" => (
                "Two free programs are missing",
                "Downloads need yt-dlp and FFmpeg. Copy the command, run it in Terminal, then restart the laptop.",
            ),
            "private" if self.link.tube => (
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
            Is::Going(..) | Is::Joining => vec![(Do::Cancel, "Cancel"), (Do::Close, "Close, it goes on")],
            Is::Updating => vec![(Do::Close, "Close")],
            Is::Done(a, b) if !a.is_empty() && !b.is_empty() => {
                vec![(Do::Photos, "Open the photos"), (Do::Film, "Open the videos")]
            }
            Is::Done(a, _) if l.post.films + l.post.photos > 1 => {
                let d = if a.is_empty() { Do::Photos } else { Do::Film };
                vec![(d, "Open the folder")]
            }
            Is::Done(a, _) => {
                let d = if a.is_empty() { (Do::Photos, "Open") } else { (Do::Film, "Play") };
                vec![(Do::Show, "Show in folder"), d]
            }
            Is::Bad(w) => {
                let more = match &w[..] {
                    "tools" => (Do::Copy, "Copy the command"),
                    "old" => (Do::Update, "Update yt-dlp"),
                    "gone" | "private" | "age" | "place" | "stuck" => return vec![(Do::Cancel, "Close")],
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
                Is::Going(..) | Is::Joining => 196.0,
                Is::Done(ref a, ref b) if !a.is_empty() && !b.is_empty() => 178.0,
                _ => 158.0,
            },
        }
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
                *self.load.borrow_mut() = None;
                vec![Want::Close]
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
                    if l.tell(if update { "update" } else { "again" }) {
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
                long("Copy a link from YouTube or Instagram, press Win+V and click Download on it. Or paste the link into Start.");
                small("You find them in Videos and Pictures, in the Downloaded folders.", 90.0)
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
                match &l.is {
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
                    Is::Going(..) | Is::Joining => {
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
                        head(&format!("You already have {}", what(a, b)));
                        title(&l.post.title);
                        let at = |p: &str| {
                            let d = std::path::Path::new(p).parent()?.file_name()?;
                            Some(d.to_string_lossy().into_owned())
                        };
                        let all: Vec<_> = [a, b].into_iter().filter_map(|p| at(p)).collect();
                        small(&format!("It is in {}.", all.join(" and ")), 66.0)
                    }
                    Is::Done(..) => {
                        head("Downloaded");
                        title(&l.post.title);
                        g.lines(&l.went(), Rect::new(x, r.y + 66.0, w, 40.0), 12.5, 18.0, (DIM, 1.0))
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
        let key = |t: &str| Link::find(t).unwrap().key();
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
                let mut l = Load::new(Link::find("https://youtu.be/aqz-KE-bpKQ").unwrap(), 0);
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
        let mut l = Load::new(Link::find("https://youtu.be/aqz-KE-bpKQ").unwrap(), 0);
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
        let mut l = Load::new(Link::find("https://youtu.be/aqz-KE-bpKQ").unwrap(), 0);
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
    #[test]
    fn times() {
        assert_eq!((time(5), time(635), time(3723)), ("0:05".into(), "10:35".into(), "1:02:03".into()))
    }
}
