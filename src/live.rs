//! What comes fresh from the internet for the three live cards: NASA, GitHub and the news.
//! Each service has a thread of its own, so a slow or broken one never holds up the others or the desktop.
//! No key and no account. Nothing about you is sent.
use crate::{apps, bits, gfx::Gfx, pics, weather};
use std::{
    path::Path,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*, Graphics::Direct2D::ID2D1Bitmap, System::Com::*,
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::*,
};

/// Places in every list here.
pub const NASA: usize = 0;
pub const CODE: usize = 1;
pub const PRESS: usize = 2;
pub const NAMES: [&str; 3] = ["NASA", "GitHub", "News"];
/// Minutes until each one is asked again.
const EVERY: [u64; 3] = [180, 60, 20];
pub const TABS: [&str; 3] = ["India", "World", "Tech"];
/// The Hindu, a newspaper from India: one live feed for each tab, and where its stories live. A story from another part of the paper stays out.
const PAPER: &str = "https://www.thehindu.com";
const FEEDS: [(PCWSTR, &[&str]); 3] = [
    (w!("/news/national/feeder/default.rss"), &["/news/national/", "/news/cities/"]),
    (w!("/news/international/feeder/default.rss"), &["/news/international/"]),
    (w!("/sci-tech/technology/feeder/default.rss"), &["/sci-tech/technology/"]),
];
/// The newest of each feed, and the most repos. The rest of the list comes when you turn the wheel.
const STORIES: usize = 20;
const REPOS: usize = 25;

#[derive(Clone, Debug, PartialEq)]
pub struct Story {
    pub title: String,
    pub link: String,
    /// Seconds since 1970.
    pub at: i64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    /// Owner and name, like "rust-lang/rust".
    pub name: String,
    /// What it is about.
    pub skill: String,
    /// The stars it got this week.
    pub stars: u32,
}
impl Repo {
    pub fn short(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }
}
/// An asteroid that comes close to the Earth.
#[derive(Clone, Debug, PartialEq)]
pub struct Rock {
    pub name: String,
    pub at: i64,
    /// How far away it passes. 1: as far as the Moon.
    pub moons: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    pub title: String,
    pub link: String,
    /// Like "29 Dec".
    pub day: String,
    /// Where the small picture is.
    src: String,
}
type Pixels = (Vec<u8>, u32, u32);
enum Got {
    Nasa(Option<Vec<Photo>>, Option<Vec<Rock>>),
    /// One picture, and where it was.
    Glass(String, Option<Pixels>),
    Code(Option<Vec<Repo>>),
    Press([Option<Vec<Story>>; 3]),
}
/// How far a list is turned, in the units of its card.
struct Roll {
    /// Where the wheel wants it, and where it is on the way there.
    want: f32,
    at: f32,
    seen: Instant,
}
/// One notch of the wheel.
const NOTCH: [f32; 2] = [2.0 * REPO, 84.0];
/// The height of one repo. The list stops only at whole ones.
pub const REPO: f32 = 33.5;

/// Something on the cards that you can press.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    /// The keys of the NASA machine, its screen, and "Open page".
    Photo,
    Rock,
    Older,
    Newer,
    Screen,
    Page,
    Repo(usize),
    Tab(usize),
    Story(usize),
}
impl Hit {
    /// The card it stands on.
    pub fn card(self) -> usize {
        match self {
            Hit::Repo(_) => CODE,
            Hit::Tab(_) | Hit::Story(_) => PRESS,
            _ => NASA,
        }
    }
}
/// One service: when it is asked next, and how it went.
struct Line {
    /// With an address: only this picture.
    ask: Sender<Option<String>>,
    next: Instant,
    /// It works on an answer.
    busy: bool,
    tries: u32,
    /// The last time it all worked.
    good: Option<Instant>,
}
pub struct Live {
    /// The newest first, each with its picture once you have seen it.
    pub photos: Vec<(Photo, Option<ID2D1Bitmap>)>,
    /// Which of them the screen shows, or the next asteroid instead.
    pub day: usize,
    pub radar: bool,
    /// The picture that is on its way.
    wants: Option<String>,
    /// Not before this, after one that failed.
    wants_at: Instant,
    pub rocks: Vec<Rock>,
    pub repos: Vec<Repo>,
    pub press: [Vec<Story>; 3],
    pub tab: usize,
    /// Another number each time something is new.
    pub turn: u32,
    /// The lists of GitHub and of the news.
    rolls: [Roll; 2],
    lines: [Line; 3],
    news: Receiver<Got>,
}
impl Live {
    pub fn new(tell: isize, message: u32) -> Live {
        let (say, news) = channel();
        let lines = std::array::from_fn(|i| {
            let (ask, asked) = channel::<Option<String>>();
            let say = say.clone();
            thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                while let Ok(one) = asked.recv() {
                    let got = match (i, one) {
                        (NASA, Some(src)) => {
                            let px = picture(&src);
                            Got::Glass(src, px)
                        }
                        (NASA, None) => Got::Nasa(photos(), rocks()),
                        (CODE, _) => Got::Code(repos()),
                        _ => Got::Press(std::array::from_fn(stories)),
                    };
                    if say.send(got).is_err() {
                        return;
                    }
                    let to = Some(HWND(tell as *mut _));
                    let _ = unsafe { PostMessageW(to, message, WPARAM(0), LPARAM(0)) };
                }
            });
            Line { ask, next: Instant::now(), busy: false, tries: 0, good: None }
        });
        Live {
            photos: vec![],
            day: 0,
            radar: false,
            wants: None,
            wants_at: Instant::now(),
            rocks: vec![],
            repos: vec![],
            press: Default::default(),
            tab: 0,
            turn: 0,
            rolls: std::array::from_fn(|_| Roll { want: 0.0, at: 0.0, seen: Instant::now() }),
            lines,
            news,
        }
    }
    /// Asks whoever is due. It comes every second, while you can see the desktop.
    pub fn look(&mut self, on: [bool; 3]) {
        for (l, _) in self.lines.iter_mut().zip(on).filter(|x| x.1) {
            if !l.busy && l.next <= Instant::now() {
                l.busy = l.ask.send(None).is_ok()
            }
        }
        if on[NASA] {
            self.want()
        }
    }
    /// Now, whatever the time is.
    pub fn again(&mut self) {
        for l in &mut self.lines {
            l.next = Instant::now()
        }
    }
    /// True: there is something new to draw.
    pub fn collect(&mut self, g: &Gfx) -> bool {
        let mut any = false;
        while let Ok(got) = self.news.try_recv() {
            any = true;
            let (i, good) = match got {
                Got::Nasa(p, r) => {
                    let good = p.is_some() && r.is_some();
                    if let Some(all) = p {
                        let mut old = std::mem::take(&mut self.photos);
                        let seen = |p: &Photo| old.iter().position(|o| o.0.src == p.src);
                        let at: Vec<_> = all.iter().map(seen).collect();
                        // A new picture of the day comes to the front by itself.
                        if at.first() != Some(&Some(0)) {
                            self.day = 0
                        }
                        let had = at.into_iter().map(|i| i.and_then(|i| old[i].1.take()));
                        let had: Vec<_> = had.collect();
                        self.photos = all.into_iter().zip(had).collect();
                        self.day = self.day.min(self.photos.len().saturating_sub(1))
                    }
                    self.rocks = r.unwrap_or(std::mem::take(&mut self.rocks));
                    (NASA, good)
                }
                Got::Glass(src, px) => {
                    self.wants = None;
                    if px.is_none() {
                        self.wants_at = Instant::now() + rest(NASA, 1)
                    }
                    if let Some(p) = self.photos.iter_mut().find(|p| p.0.src == src) {
                        p.1 = px.and_then(|(px, w, h)| g.bitmap(&px, w, h))
                    }
                    continue;
                }
                Got::Code(r) => {
                    let good = r.is_some();
                    self.repos = r.unwrap_or(std::mem::take(&mut self.repos));
                    (CODE, good)
                }
                Got::Press(all) => {
                    let good = all.iter().all(Option::is_some);
                    for (old, new) in self.press.iter_mut().zip(all) {
                        if let Some(new) = new {
                            *old = new
                        }
                    }
                    (PRESS, good)
                }
            };
            let l = &mut self.lines[i];
            l.busy = false;
            l.tries = if good { 0 } else { l.tries + 1 };
            if good {
                l.good = Some(Instant::now())
            }
            l.next = Instant::now() + rest(i, l.tries)
        }
        if any {
            self.turn += 1;
            self.want()
        }
        any
    }
    /// Asks for the picture on the screen, when it is not here yet.
    fn want(&mut self) {
        let Some((p, None)) = self.photos.get(self.day) else { return };
        if self.wants.is_none() && self.wants_at <= Instant::now() {
            self.wants = Some(p.src.clone());
            let _ = self.lines[NASA].ask.send(self.wants.clone());
        }
    }
    /// What to say about a card with nothing on it.
    pub fn why(&self, i: usize) -> &'static str {
        if self.lines[i].tries == 0 { "Loading" } else { "No answer yet. It tries again by itself." }
    }
    /// How many hours old a card is, when it could not be renewed for long.
    pub fn old(&self, i: usize) -> Option<u64> {
        let l = &self.lines[i];
        let h = l.good?.elapsed().as_secs() / 3600;
        (l.tries > 0 && h > 0).then_some(h)
    }
    /// The next asteroid that is still to come.
    pub fn rock(&self, now: i64) -> Option<&Rock> {
        self.rocks.iter().find(|r| r.at > now)
    }
    /// The web page behind something on a card. For NASA it is what its screen shows.
    fn page(&self, part: usize, i: usize) -> Option<String> {
        match part {
            NASA if self.radar => self.rock(now()).map(|r| {
                format!("https://ssd.jpl.nasa.gov/tools/sbdb_lookup.html#/?sstr={}", bits::web(&r.name))
            }),
            NASA => self.photos.get(self.day).map(|p| p.0.link.clone()),
            CODE => self.repos.get(i).map(|r| format!("https://github.com/{}", r.name)),
            _ => self.press[self.tab].get(i).map(|s| s.link.clone()),
        }
    }
    /// What a click on a card does.
    pub fn press(&mut self, hit: Hit) {
        self.turn += 1;
        let last = self.photos.len().saturating_sub(1);
        match hit {
            Hit::Photo => self.radar = false,
            Hit::Rock => self.radar = true,
            Hit::Older => self.day = (self.day + 1).min(last),
            Hit::Newer => self.day = self.day.saturating_sub(1),
            Hit::Tab(i) => {
                self.tab = i.min(TABS.len() - 1);
                self.rolls[1] = Roll { want: 0.0, at: 0.0, seen: Instant::now() }
            }
            Hit::Screen | Hit::Page => self.open(NASA, 0),
            Hit::Repo(i) => self.open(CODE, i),
            Hit::Story(i) => self.open(PRESS, i),
        }
        self.want()
    }
    /// The wheel over the list of a card. `over`: how much of the list does not fit.
    pub fn wheel(&mut self, card: usize, n: f32, over: f32) {
        let Some(i) = card.checked_sub(CODE) else { return };
        let r = &mut self.rolls[i];
        r.want = (r.want.min(over) - n * NOTCH[i]).clamp(0.0, over);
        if (r.at - r.goal(i)).abs() < 0.5 {
            r.seen = Instant::now()
        }
    }
    /// One step of the way. True: a list still moves. `still`: it is there at once.
    pub fn glide(&mut self, still: bool) -> bool {
        let mut any = false;
        for (i, r) in self.rolls.iter_mut().enumerate() {
            let goal = r.goal(i);
            let time = r.seen.elapsed().as_secs_f32().min(0.05);
            r.seen = Instant::now();
            // Fast at first and slower at the end, without a bounce.
            r.at += (goal - r.at) * (1.0 - (-time / 0.055).exp());
            if still || (r.at - goal).abs() < 0.5 {
                r.at = goal
            }
            any |= r.at != goal
        }
        any
    }
    pub fn gliding(&self) -> bool {
        self.rolls.iter().enumerate().any(|(i, r)| r.at != r.goal(i))
    }
    /// How far the list of a card is turned now.
    pub fn roll(&self, card: usize) -> f32 {
        self.rolls[card - CODE].at
    }
    fn open(&self, part: usize, i: usize) {
        if let Some(p) = self.page(part, i) {
            apps::open(Path::new(&p))
        }
    }
}
impl Roll {
    fn goal(&self, i: usize) -> f32 {
        if i == 0 { (self.want / REPO).round() * REPO } else { self.want }
    }
}
/// Soon again when it did not work: right after a start the Wi-Fi may still be joining.
fn rest(i: usize, tries: u32) -> Duration {
    Duration::from_secs(match tries {
        0 => EVERY[i] * 60,
        1..=3 => 20,
        _ => 300,
    })
}
pub fn now() -> i64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH);
    d.map_or(0, |d| d.as_secs() as i64)
}
fn get(host: PCWSTR, path: &str, most: usize) -> Option<String> {
    Some(String::from_utf8_lossy(&weather::load(host, path, most)?).into_owned())
}

// ---- Reading what comes
/// What stands between two marks, and what comes after it.
fn between<'a>(t: &'a str, from: &str, to: &str) -> Option<(&'a str, &'a str)> {
    let t = &t[t.find(from)? + from.len()..];
    let end = t.find(to)?;
    Some((&t[..end], &t[end + to.len()..]))
}
/// Plain words: no tags, no signs written as names, no double spaces.
fn plain(t: &str) -> String {
    let t = t.trim();
    let t = t.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")).unwrap_or(t);
    let (mut out, mut rest) = (String::new(), t);
    while let Some(i) = rest.find(['<', '&']) {
        out += &rest[..i];
        rest = &rest[i..];
        let end = if rest.starts_with('<') { rest.find('>') } else { rest.find(';').filter(|n| *n < 10) };
        let Some(end) = end else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
            continue;
        };
        if rest.starts_with('&') {
            let name = &rest[1..end];
            let sign = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name.strip_prefix('#').and_then(|n| {
                    let n = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16),
                        None => n.parse(),
                    };
                    char::from_u32(n.ok()?)
                }),
            };
            match sign {
                Some(c) => out.push(c),
                None => out += &rest[..=end],
            }
        }
        rest = &rest[end + 1..]
    }
    out += rest;
    out.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}
fn tag(item: &str, name: &str) -> Option<String> {
    let (t, _) = between(item, &format!("<{name}>"), &format!("</{name}>"))?;
    Some(plain(t)).filter(|t| !t.is_empty())
}
/// Days from 1 January 1970.
fn day(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719468
}
fn month(t: &str) -> Option<i64> {
    let all = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    all.iter().position(|m| *m == t).map(|i| i as i64 + 1)
}
/// "07:28:01" or "07:28", in seconds.
fn clock(t: &str) -> Option<i64> {
    let v: Vec<i64> = t.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [h, m, ..] = v[..] else { return None };
    Some(h * 3600 + m * 60 + v.get(2).unwrap_or(&0))
}
/// A time as feeds write it, like "Wed, 30 Dec 2026 07:28:01 +0530".
fn stamp(t: &str) -> Option<i64> {
    let v: Vec<&str> = t.split_whitespace().filter(|w| !w.ends_with(',')).collect();
    let [d, m, y, at, ..] = v[..] else { return None };
    let ahead = v.get(4).and_then(|z| {
        let n: i64 = z.get(1..)?.parse().ok()?;
        let s = (n / 100 * 60 + n % 100) * 60;
        match z.as_bytes()[0] {
            b'+' => Some(s),
            b'-' => Some(-s),
            _ => None,
        }
    });
    Some(day(y.parse().ok()?, month(m)?, d.parse().ok()?) * 86400 + clock(at)? - ahead.unwrap_or(0))
}
fn words(t: &str) -> String {
    let t = t.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " ");
    format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "))
}

// ---- News
/// Only news from India, from the world and about technology. Now and then sport hides among them.
const SPORT: [&str; 44] = [
    "sport", "sports", "cricket", "cricketer", "cricketers", "ipl", "wpl", "bcci", "t20", "odi", "odis", "test match", "wicket",
    "wickets", "batter", "bowler", "ranji", "football", "footballer", "fifa", "soccer", "hockey", "tennis",
    "wimbledon", "badminton", "kabaddi", "olympic", "olympics", "paralympics", "asian games", "commonwealth games",
    "world cup", "grand slam", "premier league", "champions league", "formula 1", "f1", "athlete", "athletes",
    "athletics", "wrestler", "wrestlers", "grandmaster", "isl",
];
fn sporty(t: &str) -> bool {
    let t = words(t);
    SPORT.iter().any(|s| t.contains(&format!(" {s} ")))
}
fn stories(tab: usize) -> Option<Vec<Story>> {
    let (path, parts) = FEEDS[tab];
    let t = get(w!("www.thehindu.com"), &unsafe { path.to_string() }.ok()?, 1 << 20)?;
    read_stories(&t, parts, now())
}
fn read_stories(t: &str, parts: &[&str], now: i64) -> Option<Vec<Story>> {
    let mut v: Vec<Story> = vec![];
    let mut rest = t;
    while let Some((item, next)) = between(rest, "<item>", "</item>") {
        rest = next;
        let (Some(title), Some(link), Some(at)) =
            (tag(item, "title"), tag(item, "link"), tag(item, "pubDate").and_then(|d| stamp(&d)))
        else {
            continue;
        };
        let ours = link.strip_prefix(PAPER).is_some_and(|p| parts.iter().any(|x| p.starts_with(x)));
        // A clock can be a little wrong, but a story from tomorrow is a mistake.
        if ours && at < now + 3600 && !sporty(&title) && !sporty(&link) && v.iter().all(|s| s.link != link) {
            v.push(Story { title, link, at })
        }
    }
    v.sort_by_key(|s| -s.at);
    v.truncate(STORIES);
    (!v.is_empty()).then_some(v)
}

// ---- GitHub
/// What a repo teaches or needs, from the words it says about itself. The first line that fits counts.
/// Which of them are booming comes from the stars of this week, not from this list.
const SKILLS: [(&str, &[&str]); 13] = [
    ("Agent skills", &["skill", "skills"]),
    ("Cyber security", &["hacking", "hacker", "red team", "security", "pentest", "pentesting", "exploit", "vulnerability", "vulnerabilities", "sandbox", "sandboxing", "malware"]),
    ("Trading and finance", &["trading", "finance", "financial", "stock", "stocks", "quant"]),
    ("Video and motion", &["video", "videos", "motion", "film", "films", "deepfake", "animation"]),
    ("3D and games", &["3d", "game", "games", "godot", "unity", "bevy", "unreal"]),
    ("Voice AI", &["voice", "speech", "tts", "transcription", "transcribe"]),
    ("Documents and RAG", &["rag", "retrieval", "pdf", "pdfs", "documents", "ocr", "embeddings", "vector"]),
    ("Machine learning", &["pytorch", "machine learning", "deep learning", "ml", "training", "fine tuning", "neural", "inference"]),
    ("Robots and hardware", &["robot", "robots", "robotics", "esp32", "arduino", "raspberry", "firmware"]),
    ("Servers and cloud", &["docker", "kubernetes", "self hosted", "homelab", "cloud", "devops"]),
    ("AI agents", &["agent", "agents", "agentic", "mcp", "claude", "codex", "computer use"]),
    ("AI tools", &["ai", "llm", "llms", "gpt", "chatgpt", "model", "models"]),
    ("Web design", &["ui", "ux", "css", "react", "frontend", "design", "tailwind"]),
];
fn repos() -> Option<Vec<Repo>> {
    // The page is long, but only about 50 KB travel.
    booming(trending(&get(w!("github.com"), "/trending?since=weekly", 3 << 20)?))
}
fn number(t: &str) -> Option<u32> {
    t.replace(',', "").parse().ok()
}
/// The repos on GitHub's own page "Trending this week".
fn trending(t: &str) -> Vec<Repo> {
    let one = |a: &str| {
        let (head, rest) = between(a, "<h2", "</h2>")?;
        let (name, _) = between(head, "href=\"/", "\"")?;
        let good = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let (owner, repo) = name.split_once('/')?;
        if owner.is_empty() || repo.is_empty() || !(owner.to_string() + repo).chars().all(good) {
            return None;
        }
        let about = between(rest, "<p class=\"col-9", "</p>").and_then(|p| p.0.split_once('>'));
        let about = about.map(|p| plain(p.1)).unwrap_or_default();
        let lang = between(rest, "programmingLanguage\">", "<").map(|l| plain(l.0)).unwrap_or_default();
        let before = rest[..rest.find(" stars this week")?].rsplit(|c: char| !c.is_ascii_digit() && c != ',').next();
        let stars = number(before?)?;
        let said = words(&format!("{name} {about}"));
        let skill = SKILLS.iter().find(|s| s.1.iter().any(|w| said.contains(&format!(" {w} "))));
        let skill = skill.map_or(if lang.is_empty() { "Other" } else { &lang }, |s| s.0).to_string();
        Some(Repo { name: name.into(), skill, stars })
    };
    t.split("<article").skip(1).filter_map(one).collect()
}
/// The most new stars first.
fn booming(mut v: Vec<Repo>) -> Option<Vec<Repo>> {
    v.sort_by_key(|r| std::cmp::Reverse(r.stars));
    v.truncate(REPOS);
    (!v.is_empty()).then_some(v)
}

// ---- NASA
/// NASA's Images of the Day, the newest first. The pictures come one by one, when you look at them.
fn photos() -> Option<Vec<Photo>> {
    read_photos(&get(w!("www.nasa.gov"), "/feeds/iotd-feed/", 1 << 20)?)
}
fn picture(src: &str) -> Option<Pixels> {
    let b = weather::load(w!("www.nasa.gov"), src.strip_prefix(SPACE)?, 4 << 20)?;
    let i = pics::read(&b).ok()?.fit(560);
    Some((pics::blue_first(&i.px, 4), i.w, i.h))
}
const DAYS: usize = 5;
const SPACE: &str = "https://www.nasa.gov";
fn read_photos(t: &str) -> Option<Vec<Photo>> {
    let (mut v, mut rest) = (vec![], t);
    while let Some((item, next)) = between(rest, "<item>", "</item>") {
        rest = next;
        let src = between(item, "<enclosure", ">").and_then(|e| between(e.0, "url=\"", "\"")).map(|u| plain(u.0));
        let (Some(title), Some(link), Some(src)) = (tag(item, "title"), tag(item, "link"), src) else { continue };
        let ours = |u: &str| u.starts_with("https://www.nasa.gov/");
        if ours(&link) && ours(&src) {
            // Its own server makes it small: 40 KB instead of 3 MB.
            let src = format!("{}?w=600", src.split('?').next().unwrap_or_default());
            // Like "Tue, 29 Dec 2026 15:25 GMT".
            let date = tag(item, "pubDate").unwrap_or_default();
            let day = date.split(' ').skip(1).take(2).collect::<Vec<_>>().join(" ");
            v.push(Photo { title, link, day: day.trim_start_matches('0').into(), src })
        }
    }
    v.truncate(DAYS);
    (!v.is_empty()).then_some(v)
}
/// Close asteroids of the next days, from NASA's Jet Propulsion Laboratory.
fn rocks() -> Option<Vec<Rock>> {
    let t = get(w!("ssd-api.jpl.nasa.gov"), "/cad.api?date-min=now&date-max=%2B14&dist-max=0.05&sort=date&limit=40", 1 << 18)?;
    read_rocks(&t)
}
/// The Moon is this many times nearer than the Sun.
const MOONS: f32 = 389.17;
fn read_rocks(t: &str) -> Option<Vec<Rock>> {
    use windows::Data::Json::*;
    let j = JsonObject::Parse(&HSTRING::from(t)).ok()?;
    let fields = j.GetNamedArray(h!("fields")).ok()?;
    let at = |name: &str| (0..fields.Size().unwrap_or(0)).find(|i| fields.GetStringAt(*i).is_ok_and(|f| f == name));
    let (des, cd, dist) = (at("des")?, at("cd")?, at("dist")?);
    let all = j.GetNamedArray(h!("data")).ok()?;
    let one = |i| {
        let r = all.GetArrayAt(i).ok()?;
        let get = |i| r.GetStringAt(i).ok().map(|s| s.to_string());
        let (date, dist) = (get(cd)?, get(dist)?.parse::<f32>().ok()?);
        // Like "2026-Dec-30 07:07".
        let (d, time) = date.split_once(' ')?;
        let d: Vec<&str> = d.split('-').collect();
        let [y, m, d] = d[..] else { return None };
        let at = day(y.parse().ok()?, month(m)?, d.parse().ok()?) * 86400 + clock(time)?;
        Some(Rock { name: plain(&get(des)?), at, moons: dist * MOONS })
    };
    Some((0..all.Size().ok()?).filter_map(one).collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times_and_words() {
        assert_eq!((day(1970, 1, 1), day(2000, 3, 1), day(2026, 12, 28)), (0, 11017, 20815));
        assert_eq!(stamp("Wed, 30 Dec 2026 07:28:01 +0530"), stamp("30 Dec 2026 01:58:01 GMT"));
        assert_eq!(stamp("Mon, 28 Dec 2026 06:40 GMT"), Some(1798440000));
        assert_eq!(stamp("Mon, 27 Dec 2026 23:40:00 -0700"), Some(1798440000));
        assert_eq!((stamp(""), stamp("a b c d"), stamp("1 Jan 2026 x GMT")), (None, None, None));
        assert_eq!(plain("<![CDATA[A &amp; B&#8217;s <b>big</b>\n  day]]>"), "A & B\u{2019}s big day");
        assert_eq!(plain("R&D; 5 < 6 & more"), "R&D; 5 < 6 & more")
    }
    #[test]
    fn only_the_right_news() {
        let item = |title: &str, link: &str, at: &str| {
            format!("<item><title><![CDATA[{title}]]></title><link><![CDATA[https://www.thehindu.com{link}]]></link><pubDate><![CDATA[{at}]]></pubDate></item>")
        };
        let n = "/news/national/";
        let at = "Wed, 30 Dec 2026 07:00:00 +0530";
        let t = [
            item("Old", &format!("{n}a"), "Tue, 29 Dec 2026 07:00:00 +0530"),
            item("New", &format!("{n}b"), at),
            item("India win the T20 series", &format!("{n}c"), at),
            item("A film", "/entertainment/movies/d", at),
            item("A match", "/sport/cricket/e", at),
            item("From tomorrow", &format!("{n}f"), "Fri, 01 Jan 2027 07:00:00 +0530"),
            item("New", &format!("{n}b"), at),
            item("Elsewhere", ".evil.example/news/national/", at),
        ];
        let now = stamp("Wed, 30 Dec 2026 08:00:00 +0530").unwrap();
        let v = read_stories(&t.concat(), FEEDS[0].1, now).unwrap();
        assert_eq!(v.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["New", "Old"]);
        assert_eq!(read_stories("<html>", FEEDS[0].1, now), None);
        assert!(sporty("Hockey: a big day") && sporty("/sport/tennis/x"));
        assert!(!sporty("Passport rules and a transport strike"))
    }
    #[test]
    fn what_booms() {
        let one = |name: &str, about: &str, stars: &str| {
            format!("<article class=\"Box-row\"><a href=\"/login\">Star</a><h2 class=\"h3\"><a class=\"Link\" href=\"/{name}\">x</a></h2><p class=\"col-9 my-1\">\n {about}\n</p><span itemprop=\"programmingLanguage\">Rust</span><a href=\"/{name}/stargazers\">23,861</a><span><svg></svg>\n        {stars} stars this week</span></article>")
        };
        let t = [
            one("a/one", "Skills for your agent", "900"),
            one("b/two", "An AI <b>agent</b>", "2,000"),
            one("c/three", "Another agent &amp; more", "1,500"),
            one("d/four", "A fast list", "100"),
            one("e/five\\x", "agent", "9,999"),
            one("f/six", "agent", "many"),
        ];
        let v = booming(trending(&t.concat())).unwrap();
        let v: Vec<_> = v.iter().map(|r| (r.short(), r.skill.as_str(), r.stars)).collect();
        assert_eq!(v, [("two", "AI agents", 2000), ("three", "AI agents", 1500), ("one", "Agent skills", 900), ("four", "Rust", 100)]);
        assert_eq!(booming(trending("<html>")), None)
    }
    #[test]
    fn from_nasa() {
        let t = r#"<channel><title>NASA</title><link>https://www.nasa.gov/</link><item><title>Orion &#038; more</title><link>https://www.nasa.gov/image-detail/a/</link><enclosure url="https://www.nasa.gov/a.jpg?x=1" length="3" type="image/jpeg" /><pubDate>Wed, 09 Dec 2026 15:25 GMT</pubDate></item></channel>"#;
        let p = &read_photos(t).unwrap()[0];
        assert_eq!((p.title.as_str(), p.day.as_str(), p.src.as_str()), ("Orion & more", "9 Dec", "https://www.nasa.gov/a.jpg?w=600"));
        assert_eq!(read_photos(&t.replace("www.nasa.gov/image", "example.com/image")), None);
        let t = r#"{"count":"2","fields":["des","orbit_id","jd","cd","dist"],"data":[["2026 YA3","1","2","2026-Dec-28 06:40","0.005"],["x","1","2","soon","0.1"]]}"#;
        let v = read_rocks(t).unwrap();
        assert_eq!((v.len(), v[0].name.as_str(), v[0].at), (1, "2026 YA3", 1798440000));
        assert!((v[0].moons - 1.946).abs() < 0.01);
        assert_eq!(read_rocks("upstream connect error"), None)
    }
    #[test]
    fn what_a_click_opens() {
        let mut l = Live::new(0, 0);
        assert_eq!((l.page(NASA, 0), l.page(CODE, 0), l.page(PRESS, 0)), (None, None, None));
        l.press(Hit::Older);
        assert_eq!(l.day, 0);
        let p = |n: &str| Photo { title: n.into(), link: format!("https://www.nasa.gov/{n}/"), day: "1 Dec".into(), src: n.into() };
        l.photos = vec![(p("a"), None), (p("b"), None)];
        l.repos = vec![Repo { name: "a/b".into(), skill: "AI agents".into(), stars: 1 }];
        l.press[1] = vec![Story { title: "x".into(), link: format!("{PAPER}/news/international/x"), at: 1 }];
        l.rocks = vec![Rock { name: "2020 AB".into(), at: 1, moons: 1.0 }, Rock { name: "2026 XO9".into(), at: now() + 60, moons: 2.0 }];
        l.press(Hit::Older);
        l.press(Hit::Older);
        assert_eq!(l.page(NASA, 0).unwrap(), "https://www.nasa.gov/b/");
        l.press(Hit::Rock);
        // The first one is over already.
        assert_eq!(l.page(NASA, 0).unwrap(), "https://ssd.jpl.nasa.gov/tools/sbdb_lookup.html#/?sstr=2026%20XO9");
        l.press(Hit::Photo);
        l.press(Hit::Newer);
        assert_eq!(l.page(NASA, 0).unwrap(), "https://www.nasa.gov/a/");
        assert_eq!(l.page(CODE, 0).unwrap(), "https://github.com/a/b");
        assert_eq!(l.page(PRESS, 0), None);
        l.press(Hit::Tab(1));
        assert_eq!(l.page(PRESS, 0).unwrap(), "https://www.thehindu.com/news/international/x")
    }
    #[test]
    fn lists_turn() {
        let mut l = Live::new(0, 0);
        // NASA has no list, and nothing goes past the ends.
        l.wheel(NASA, -1.0, 500.0);
        l.wheel(PRESS, 2.0, 500.0);
        assert!(!l.gliding());
        l.wheel(PRESS, -100.0, 500.0);
        assert!(l.gliding() && l.roll(PRESS) == 0.0);
        std::thread::sleep(Duration::from_millis(20));
        assert!(l.glide(false) && (1.0..499.0).contains(&l.roll(PRESS)), "{}", l.roll(PRESS));
        assert!(!l.glide(true) && l.roll(PRESS) == 500.0);
        // A shorter list came: it goes back from its new end.
        l.wheel(PRESS, 1.0, 100.0);
        assert!(!l.glide(true) && l.roll(PRESS) == 16.0);
        l.press(Hit::Tab(2));
        assert!(!l.gliding() && l.roll(PRESS) == 0.0);
        // GitHub stops at whole repos, also after a touchpad's small steps.
        l.wheel(CODE, -0.3, 502.5);
        l.wheel(CODE, -0.3, 502.5);
        l.glide(true);
        assert_eq!(l.roll(CODE), REPO);
        assert_eq!((Hit::Repo(1).card(), Hit::Tab(0).card(), Hit::Page.card()), (CODE, PRESS, NASA))
    }
    #[test]
    fn asks_again() {
        assert_eq!(rest(PRESS, 0).as_secs(), 1200);
        assert_eq!((rest(NASA, 1).as_secs(), rest(CODE, 9).as_secs()), (20, 300))
    }
    /// By hand, with the real internet: what the cards would show now.
    #[test]
    #[ignore]
    fn looks_at_the_real_feeds() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        for (i, name) in TABS.iter().enumerate() {
            for s in stories(i).unwrap() {
                println!("{name} | {} min ago | {} | {}", (now() - s.at) / 60, s.title, s.link)
            }
        }
        for r in repos().unwrap() {
            println!("{r:?}")
        }
        for p in photos().unwrap() {
            println!("{p:?} {:?}", picture(&p.src).map(|p| (p.1, p.2)))
        }
        for r in rocks().unwrap().iter().take(3) {
            println!("{r:?}")
        }
    }
}
