//! The task manager: what every app uses, now and in the last 30 days, ending an app, and which program holds a file.
//! The numbers come from `watch`. Nothing here ends anything by itself.
use crate::{
    apps,
    bits::{List, Shelf},
    clips,
    gfx::*,
    ui::*,
    watch::*,
};
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Ole::*, SystemServices::MODIFIERKEYS_FLAGS},
        UI::{Input::KeyboardAndMouse::*, Shell::*},
    },
    core::*,
};

pub const WIDE: f32 = 600.0;
const PLOT_Y: f32 = 142.0;
const PLOT_W: f32 = 538.0;
/// The two rules of the plot: the most, and zero.
const TOP: f32 = 26.0;
const ZERO: f32 = 130.0;
const LIST_Y: f32 = 342.0;
const FOOT: f32 = 57.0;
/// How many points a long line has: one every 2 pixels.
const FINE: usize = 269;
const SPANS: [(&str, u64); 4] = [
    ("1 minute", 60_000),
    ("24 hours", DAY),
    ("7 days", 7 * DAY),
    ("30 days", 30 * DAY),
];
const METERS: [&str; 5] = ["CPU", "Memory", "Disk", "Network", "GPU"];
const LOGO: &str = "M12.02 17.43A7.7 7.7 0 1 1 17.43 12.02A3.85 3.85 0 0 0 16.2 11.36A5.33 5.33 0 1 0 11.36 16.2A3.85 3.85 0 0 0 12.02 17.43Z";
const PAGE: &str = "M7 2.8h4.6l4 4v7.6a2.8 2.8 0 0 1-2.8 2.8H7a2.8 2.8 0 0 1-2.8-2.8V5.6A2.8 2.8 0 0 1 7 2.8zM11.4 3v2.6a1.4 1.4 0 0 0 1.4 1.4h2.6";

const DEEP: u8 = 60;
pub enum Do {
    Nothing,
    Close,
    /// Quanta itself.
    Off,
    Open(String),
    Show(String),
    /// One of the deeper pages.
    Deep(usize),
}
#[derive(Clone, Debug)]
struct Pt {
    t: u64,
    /// 0 to 1.
    x: f32,
    /// None: the laptop or Quanta was off.
    v: Option<f32>,
    i: usize,
}
struct Held {
    path: String,
    by: Option<Vec<u16>>,
    /// Something holds it that Windows does not name.
    hidden: bool,
    ask_at: Option<Instant>,
}
struct Say {
    text: String,
    until: Option<Instant>,
    again: Option<String>,
}
struct Row {
    id: u16,
    v: f32,
    mem: f32,
    n: u16,
}
pub struct Tasks {
    still: bool,
    meter: usize,
    span: usize,
    /// The moment you chose. None: now.
    at: Option<u64>,
    mx: Option<f32>,
    drag: bool,
    warn: Option<(u16, &'static str)>,
    /// The question just came: bring it into view.
    asks: bool,
    file: Option<Held>,
    pub hang: bool,
    /// The window to choose a file is open.
    pub picking: bool,
    note: Option<Say>,
    order: Vec<u16>,
    sorted: Instant,
    same: (usize, usize, Option<u64>, bool),
    held: bool,
    list: List,
    changed: Instant,
    /// Just ended, but still in the last numbers: which one, and when.
    gone: Vec<(u16, u64)>,
    /// Where the keyboard should go next.
    pub want: Option<Act>,
}

// ---- Words
fn speed(v: f32) -> String {
    match v {
        v if v < 0.05 => "0 MB/s".into(),
        v if v < 9.95 => format!("{v:.1} MB/s"),
        v => format!("{v:.0} MB/s"),
    }
}
fn size(mb: f32) -> String {
    if mb < 995.0 {
        format!("{:.0} MB", (mb / 10.0).round().max(1.0) * 10.0)
    } else {
        format!("{:.1} GB", mb / 1024.0)
    }
}
fn total(m: usize, v: Option<f32>) -> String {
    match v {
        None => "Off".into(),
        Some(v) if m == DISK || m == NET => speed(v),
        Some(v) => format!("{v:.0}%"),
    }
}
fn amount(m: usize, v: f32) -> String {
    match m {
        MEM => size(v),
        DISK | NET => speed(v),
        _ if v < 0.05 => "0%".into(),
        _ if v < 1.0 => "<1%".into(),
        _ => format!("{v:.0}%"),
    }
}
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
fn when(span: usize, t: u64, now: u64) -> String {
    if span == 0 {
        return match (now.saturating_sub(t) + 500) / 1000 {
            0 => "Now".into(),
            1 => "1 second ago".into(),
            s => format!("{s} seconds ago"),
        };
    }
    let (a, b) = (clips::local(t), clips::local(now));
    let day = match clips::day(&b) - clips::day(&a) {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => DAYS[a.wDayOfWeek as usize % 7].to_string(),
        _ => format!("{} {}", a.wDay, month(a.wMonth)),
    };
    format!("{day} at {:02}:{:02}", a.wHour, a.wMinute)
}
fn month(m: u16) -> &'static str {
    crate::desk::MONTHS[(m as usize + 11) % 12]
}
/// Where the words under the line stand: from 0 to 1.
fn ticks(span: usize, now: u64) -> Vec<(f32, String)> {
    let s = clips::local(now);
    let clock = (s.wHour as i64 * 60 + s.wMinute as i64) * 60_000
        + s.wSecond as i64 * 1000
        + s.wMilliseconds as i64;
    // Windows counts days from 1601, the rest of the world from 1970.
    let here = (clips::day(&s) - 134_774) * DAY as i64 + clock;
    let zone = here - now as i64;
    let long = SPANS[span].1 as i64;
    let (step, noon) = [
        (1, 0),
        (DAY as i64 / 4, 0),
        (DAY as i64, DAY as i64 / 2),
        (5 * DAY as i64, DAY as i64 / 2),
    ][span];
    let mut t = (here - long - noon).div_euclid(step) * step + noon;
    let mut v = vec![];
    while t < here {
        let x = (t - (here - long)) as f32 / long as f32;
        if x > 0.03 && x < 0.97 {
            let l = clips::local((t - zone) as u64);
            let text = match span {
                1 => format!("{:02}:{:02}", l.wHour, l.wMinute),
                2 => DAYS[l.wDayOfWeek as usize % 7][..3].into(),
                _ => format!("{} {}", l.wDay, &month(l.wMonth)[..3]),
            };
            v.push((x, text))
        }
        t += step
    }
    v
}

// ---- Numbers
/// One point for every 2 pixels. Each is the highest moment in its stretch, so a short spike never gets lost.
fn points(s: &Shared, span: usize, m: usize, now: u64) -> Vec<Pt> {
    let Some(last) = s.log.back() else {
        return vec![];
    };
    if span == 0 {
        return s
            .log
            .iter()
            .enumerate()
            .map(|(i, l)| Pt {
                t: l.t,
                x: 1.0 - last.t.saturating_sub(l.t) as f32 / 60_000.0,
                v: Some(l.all[m]),
                i,
            })
            .filter(|p| p.x > -0.04)
            .collect();
    }
    // The newest five minutes are written a little after they end.
    let end = (now - 30_000) / SLOT * SLOT;
    let long = SPANS[span].1;
    let from = end - long;
    let mut v: Vec<Pt> = (0..FINE)
        .map(|i| Pt {
            t: from + i as u64 * long / FINE as u64,
            x: i as f32 / FINE as f32,
            v: None,
            i: 0,
        })
        .collect();
    for (i, l) in s.past.iter().enumerate() {
        if l.t < from || l.t >= end {
            continue;
        }
        let p = &mut v[((l.t - from) as u128 * FINE as u128 / long as u128) as usize];
        if p.v.is_none_or(|x| l.all[m] > x) {
            *p = Pt {
                t: l.t,
                x: p.x,
                v: Some(l.all[m]),
                i,
            }
        }
    }
    v.push(Pt {
        t: last.t,
        x: 1.0,
        v: Some(last.all[m]),
        i: s.log.len() - 1,
    });
    v
}
fn most(m: usize, pts: &[Pt]) -> f32 {
    let v = pts.iter().filter_map(|p| p.v).fold(0.0, f32::max);
    if m != DISK && m != NET {
        return 100.0;
    }
    [
        1.0, 2.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0,
    ]
    .into_iter()
    .find(|n| *n >= v)
    .unwrap_or(10_000.0)
}
/// The highest moments that clearly stand out, not too close to each other.
fn peaks(pts: &[Pt], top: f32) -> Vec<usize> {
    let mut all: Vec<f32> = pts.iter().filter_map(|p| p.v).collect();
    if all.len() < 3 {
        return vec![];
    }
    all.sort_by(f32::total_cmp);
    let usual = all[all.len() / 2];
    let mut by: Vec<usize> = (0..pts.len() - 1)
        .filter(|i| {
            pts[*i]
                .v
                .is_some_and(|v| v > top * 0.3 && v > usual + top * 0.15)
                && pts[*i].x * PLOT_W > 44.0
        })
        .collect();
    by.sort_by(|a, b| pts[*b].v.unwrap().total_cmp(&pts[*a].v.unwrap()));
    let mut v: Vec<usize> = vec![];
    for i in by {
        if v.len() < 6 && v.iter().all(|k| k.abs_diff(i) > 15) {
            v.push(i)
        }
    }
    v
}

impl Tasks {
    pub fn new(still: bool) -> Tasks {
        Tasks {
            still,
            meter: CPU,
            span: 0,
            at: None,
            mx: None,
            drag: false,
            warn: None,
            asks: false,
            file: None,
            hang: false,
            picking: false,
            note: None,
            order: vec![],
            sorted: Instant::now(),
            same: (9, 0, None, false),
            held: false,
            list: List::default(),
            changed: Instant::now() - Duration::from_secs(1),
            gone: vec![],
            want: None,
        }
    }
    pub fn moving(&self) -> bool {
        !self.still && self.changed.elapsed().as_millis() < 210
    }
    pub fn wake(&self) -> Option<Instant> {
        let a = self.note.as_ref().and_then(|n| n.until);
        let b = self.file.as_ref().and_then(|f| f.ask_at);
        a.into_iter().chain(b).min()
    }
    /// A note is over, or it is time to look again who has the file.
    pub fn due(&mut self, w: &Watch) {
        let now = Instant::now();
        self.note.take_if(|n| n.until.is_some_and(|u| u <= now));
        if let Some(f) = &mut self.file {
            if f.ask_at.is_some_and(|t| t <= now) {
                f.ask_at = None;
                w.ask(Order::File(f.path.clone()))
            }
        }
    }
    fn say(&mut self, text: String, secs: Option<u64>, again: Option<String>) {
        self.note = Some(Say {
            text,
            until: secs.map(|s| Instant::now() + Duration::from_secs(s)),
            again,
        })
    }
    pub fn look_at(&mut self, path: String, w: &Watch) {
        self.hang = false;
        if Path::new(&path).is_dir() {
            return self.say(
                "Choose one file. A whole folder does not work yet.".into(),
                Some(6),
                None,
            );
        }
        w.ask(Order::File(path.clone()));
        self.file = Some(Held {
            path,
            by: None,
            hidden: false,
            ask_at: None,
        });
        self.at = None;
        self.warn = None;
        self.list.scroll = 0.0
    }
    fn index(&self, pts: &[Pt]) -> usize {
        let end = pts.len().saturating_sub(1);
        self.at.map_or(end, |t| {
            (0..pts.len())
                .min_by_key(|i| pts[*i].t.abs_diff(t))
                .unwrap_or(end)
        })
    }
    fn go(&mut self, pts: &[Pt], i: usize) {
        self.at = (i + 1 < pts.len()).then(|| pts[i].t);
        self.warn = None;
        self.file = None
    }
    fn past(&self) -> bool {
        self.span > 0 && self.at.is_some()
    }
    /// Only what runs now can be ended.
    fn may(&self) -> bool {
        self.file.is_some() || self.at.is_none()
    }
    fn sample<'a>(&self, s: &'a Shared, pts: &[Pt], i: usize) -> Option<&'a Sample> {
        if self.span > 0 && i + 1 < pts.len() {
            pts[i].v?;
            s.past.get(pts[i].i)
        } else {
            s.log.get(pts.get(i)?.i)
        }
    }
    /// The program behind a moment, when one of them clearly is.
    fn blame(&self, s: &Shared, pts: &[Pt], i: usize) -> String {
        let Some(l) = self.sample(s, pts, i) else {
            return String::new();
        };
        let sum: f32 = l.apps.iter().map(|a| a.1[self.meter]).sum();
        l.apps
            .iter()
            .max_by(|a, b| a.1[self.meter].total_cmp(&b.1[self.meter]))
            .filter(|a| a.1[self.meter] > sum * 0.4)
            .map_or(String::new(), |a| {
                format!(", mostly {}", s.book.all[a.0 as usize].name)
            })
    }
    fn rows(&self, s: &Shared, pts: &[Pt], here: usize) -> Vec<Row> {
        let m = self.meter;
        if let Some(f) = &self.file {
            return f
                .by
                .iter()
                .flatten()
                .map(|id| Row {
                    id: *id,
                    v: 0.0,
                    mem: 0.0,
                    n: 1,
                })
                .collect();
        }
        let Some(l) = self.sample(s, pts, here) else {
            return vec![];
        };
        if self.past() {
            return l
                .apps
                .iter()
                .filter(|a| a.1[m] > 0.0)
                .map(|a| Row {
                    id: a.0,
                    v: a.1[m],
                    mem: a.1[MEM],
                    n: 1,
                })
                .collect();
        }
        // The average of five seconds, or the list would jump around all the time.
        let five: Vec<&Sample> = s
            .log
            .iter()
            .filter(|x| x.t <= l.t && x.t + 4500 > l.t)
            .collect();
        let mut sum: HashMap<u16, f32> = HashMap::new();
        for a in five.iter().flat_map(|x| &x.apps) {
            *sum.entry(a.0).or_default() += a.1[m]
        }
        l.apps
            .iter()
            .filter(|a| m == NET || s.book.all[a.0 as usize].kind != Sort::Rest)
            .filter(|a| !self.gone.iter().any(|g| g.0 == a.0 && l.t < g.1))
            .map(|a| Row {
                id: a.0,
                v: sum[&a.0] / five.len() as f32,
                mem: a.1[MEM],
                n: a.2,
            })
            .collect()
    }
    /// The order stays for five seconds, and for as long as your mouse or keyboard is in the list, so you never end the wrong one.
    fn sort(&mut self, rows: &mut [Row], s: &Shared, busy: bool) {
        let name = |id: u16| &s.book.all[id as usize].name;
        rows.sort_by(|a, b| {
            (b.v.total_cmp(&a.v))
                .then(b.mem.total_cmp(&a.mem))
                .then_with(|| name(a.id).cmp(name(b.id)))
        });
        let same = (self.meter, self.span, self.at, self.file.is_some());
        let stay = same == self.same
            && (busy
                || self.held
                || self.warn.is_some()
                || self.sorted.elapsed().as_millis() < 5000);
        if stay {
            let at = |id: u16| self.order.iter().position(|o| *o == id).unwrap_or(999);
            rows.sort_by_key(|r| at(r.id))
        } else {
            self.sorted = Instant::now()
        }
        if same != self.same {
            self.list.scroll = 0.0
        }
        self.same = same;
        self.order = rows.iter().map(|r| r.id).collect()
    }

    // ---- What you do
    /// The point under the mouse, or the clear spike right beside it.
    fn near(&self, pts: &[Pt], x: f32) -> usize {
        let i = (0..pts.len())
            .min_by(|a, b| (pts[*a].x - x).abs().total_cmp(&(pts[*b].x - x).abs()))
            .unwrap_or(0);
        let mut k = i;
        if self.span > 0 {
            for j in i.saturating_sub(3)..=(i + 3).min(pts.len().saturating_sub(1)) {
                if pts[j].v.is_some_and(|v| v > pts[k].v.unwrap_or(0.0) * 1.15) {
                    k = j
                }
            }
        }
        k
    }
    fn choose(&mut self, s: &Shared, x: f32) {
        let pts = points(s, self.span, self.meter, clips::now());
        let i = self.near(&pts, x);
        self.go(&pts, i)
    }
    /// True: that was all it meant.
    pub fn press(&mut self, hit: Option<&Item>, x: f32, r: Rect, s: &Shared) -> bool {
        self.drag = hit.is_some_and(|i| i.act == Act::Plot);
        if self.drag {
            self.choose(s, (x - r.x - 31.0) / PLOT_W)
        }
        self.drag
    }
    pub fn release(&mut self) {
        self.drag = false
    }
    pub fn mouse(&mut self, x: f32, y: f32, hit: Option<&Item>, r: Rect, s: &Shared) {
        self.held = self.list.view.has(x, y);
        let f = (x - r.x - 31.0) / PLOT_W;
        self.mx = (self.drag || hit.is_some_and(|i| i.act == Act::Plot)).then_some(f);
        if self.drag {
            self.choose(s, f)
        }
    }
    pub fn leave(&mut self) {
        self.held = false;
        self.mx = None
    }
    /// A screen reader puts the moment somewhere, 0 to 100.
    pub fn set(&mut self, v: u8, s: &Shared) {
        self.choose(s, v as f32 / 100.0)
    }
    pub fn scroll(&mut self, d: f32) {
        self.list.move_by(d)
    }
    /// Esc. True: there was something to step back from.
    pub fn back(&mut self) -> bool {
        if let Some((id, _)) = self.warn.take() {
            self.want = Some(Act::Prog(id));
            return true;
        }
        self.file.take().is_some() | self.at.take().is_some()
    }
    pub fn act(&mut self, a: &Act, w: &Watch) -> Do {
        match *a {
            Act::Span(n) => {
                self.span = n as usize;
                self.at = None;
                self.mx = None;
                self.changed = Instant::now()
            }
            Act::Meter(n) => {
                self.meter = n as usize;
                self.changed = Instant::now()
            }
            Act::Moment(t) => {
                self.at = Some(t);
                self.warn = None;
                self.file = None
            }
            Act::ToNow => {
                self.at = None;
                self.file = None;
                self.warn = None;
                self.want = Some(Act::Plot)
            }
            Act::No => {
                if let Some((id, _)) = self.warn.take() {
                    self.want = Some(Act::Prog(id))
                }
            }
            Act::End(id) => self.end(id, w),
            Act::Yes(id) => {
                self.warn = None;
                self.want = Some(Act::Prog(id));
                let s = w.look();
                if s.book.all[id as usize].kind == Sort::Ours {
                    return Do::Off;
                }
                let (name, again) = (
                    s.book.all[id as usize].name.clone(),
                    s.book.all[id as usize].again(),
                );
                drop(s);
                self.say(
                    if again {
                        format!("Restarting {name}…")
                    } else {
                        format!("Ending {name}…")
                    },
                    None,
                    None,
                );
                w.ask(Order::End(id, true))
            }
            Act::Choose => {
                if !self.picking {
                    self.picking = true;
                    return Do::Nothing;
                }
            }
            Act::Again => {
                if let Some(id) = self.note.take().and_then(|n| n.again) {
                    return Do::Open(id);
                }
            }
            Act::ShowIt => {
                if let Some(f) = &self.file {
                    return Do::Show(f.path.clone());
                }
            }
            Act::Close => return Do::Close,
            Act::Do(DEEP, i) => return Do::Deep(i),
            _ => {}
        }
        Do::Nothing
    }
    fn warn(&mut self, id: u16, why: &'static str) {
        self.warn = Some((id, why));
        self.asks = true;
        self.want = Some(Act::No)
    }
    fn end(&mut self, id: u16, w: &Watch) {
        let p = w.look().book.all[id as usize].clone();
        if !self.may() || !p.can_end() {
            return;
        }
        match p.kind {
            Sort::Ours => self.warn(id, "The normal Windows taskbar comes back."),
            Sort::Windows => self.warn(id, "Your folder windows close. A running copy stops."),
            _ => {
                self.warn = None;
                self.say(format!("Asked {} to close.", p.name), None, None);
                w.ask(Order::End(id, false))
            }
        }
    }
    pub fn news(&mut self, r: Reply, s: &Shared, focus: Option<&Act>) {
        let name = |id: u16| s.book.all[id as usize].name.clone();
        match r {
            Reply::Silent(id) => {
                self.note = None;
                self.warn(id, "It has no window to ask. Unsaved work is lost.")
            }
            Reply::Still(id, window) => {
                self.note = None;
                if window {
                    self.say(
                        format!("{} is still open. It may be asking you to save.", name(id)),
                        Some(12),
                        None,
                    )
                }
                self.warn(
                    id,
                    if window {
                        "It is still open. Unsaved work is lost."
                    } else {
                        "Its window closed, but it still runs."
                    },
                )
            }
            Reply::Ended(id, again) => {
                let mem = s
                    .log
                    .back()
                    .and_then(|l| l.of(id))
                    .map_or(0.0, |a| a.1[MEM]);
                self.say(
                    if mem > 0.0 {
                        format!("{} ended. {} of memory is free again.", name(id), size(mem))
                    } else {
                        format!("{} ended.", name(id))
                    },
                    Some(6),
                    again,
                );
                self.gone.retain(|g| g.1 > clips::now());
                self.gone.push((id, clips::now() + 1500));
                self.warn.take_if(|w| w.0 == id);
                if matches!(focus, Some(Act::Prog(i) | Act::End(i) | Act::Yes(i)) if *i == id) {
                    let i = self.order.iter().position(|o| *o == id).unwrap_or(0);
                    let next = self.order.get(i + 1).or(self.order.get(i.wrapping_sub(1)));
                    self.want = next.map(|n| Act::Prog(*n))
                }
                if let Some(f) = &mut self.file {
                    f.ask_at = Some(Instant::now())
                }
            }
            Reply::Fresh(id) => self.say(format!("{} started again.", name(id)), Some(6), None),
            Reply::Denied(id) => self.say(
                format!("Windows did not let Quanta end {}.", name(id)),
                Some(8),
                None,
            ),
            Reply::Holders(path, by, hidden) => {
                if let Some(f) = self.file.as_mut().filter(|f| f.path == path) {
                    f.by = Some(by);
                    f.hidden = hidden;
                    f.ask_at = Some(Instant::now() + Duration::from_secs(2))
                }
            }
            Reply::Picked(_) => {}
        }
    }
    /// The keyboard. Gives what to do with it.
    pub fn key(
        &mut self,
        k: VIRTUAL_KEY,
        back: bool,
        focus: Option<&Act>,
        items: &[Item],
        s: &Shared,
    ) -> Option<Act> {
        let row = match focus {
            Some(Act::Prog(i) | Act::End(i) | Act::Yes(i)) => Some(*i),
            Some(Act::No) => self.warn.map(|w| w.0),
            _ => None,
        };
        let side = match k {
            VK_LEFT => -1,
            VK_RIGHT => 1,
            _ => 0,
        };
        if side != 0 && focus == Some(&Act::Plot) {
            let pts = points(s, self.span, self.meter, clips::now());
            if !pts.is_empty() {
                let i = self.index(&pts) as i32 + side;
                self.go(&pts, i.clamp(0, pts.len() as i32 - 1) as usize)
            }
            return None;
        }
        match k {
            VK_UP | VK_DOWN => {
                let i = row.and_then(|r| self.order.iter().position(|o| *o == r));
                let to = match i {
                    None => 0,
                    Some(i) if k == VK_UP => i.saturating_sub(1),
                    Some(i) => (i + 1).min(self.order.len().saturating_sub(1)),
                };
                if let Some(id) = self.order.get(to) {
                    self.want = Some(Act::Prog(*id));
                    self.list.reveal(&Act::Prog(*id))
                }
            }
            VK_TAB | VK_LEFT | VK_RIGHT => {
                // The arrows go through the apps, and Tab through the rest.
                let first = items.iter().find(|i| matches!(i.act, Act::Prog(_)));
                let all: Vec<&Act> = items
                    .iter()
                    .filter(|i| match i.act {
                        Act::Prog(id) => {
                            row.map_or(first.is_some_and(|f| f.act == i.act), |r| r == id)
                        }
                        _ => true,
                    })
                    .map(|i| &i.act)
                    .collect();
                let step = if side != 0 {
                    side
                } else if back {
                    -1
                } else {
                    1
                };
                let i = focus.and_then(|f| all.iter().position(|a| *a == f));
                let to = i.map_or(if step > 0 { 0 } else { -1 }, |i| i as i32 + step);
                if !all.is_empty() {
                    self.want = Some(all[to.rem_euclid(all.len() as i32) as usize].clone())
                }
            }
            VK_DELETE => return row.filter(|_| self.may()).map(Act::End),
            VK_RETURN | VK_SPACE => match focus {
                Some(Act::Prog(id)) => {
                    let end = Act::End(*id);
                    self.want = items.iter().any(|i| i.act == end).then_some(end)
                }
                Some(Act::Plot) | None => {}
                Some(a) => return Some(a.clone()),
            },
            _ => {}
        }
        None
    }

    // ---- Drawing
    pub fn paint(&mut self, p: &mut Page, shelf: &Shelf, r: Rect, focus: Option<&Act>, s: &Shared) {
        let g = p.g;
        let now = clips::now();
        let pts = points(s, self.span, self.meter, now);
        // The chosen second left the last minute.
        if self.span == 0 && self.at.is_some_and(|t| pts.first().is_none_or(|p| t < p.t)) {
            self.at = None
        }
        let here = self.index(&pts);
        let sample = self.sample(s, &pts, here);
        let clock = if self.span == 0 {
            s.log.back().map_or(now, |l| l.t)
        } else {
            now
        };
        g.text(
            "Task manager",
            Rect::new(r.x + 31.0, r.y, 200.0, 72.0),
            20.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        // From the right to the left, but in the list of things from left to right.
        let wide: Vec<f32> = SPANS
            .iter()
            .map(|t| g.width(t.0, 13.5, 400) + 20.0)
            .collect();
        let mut x = r.x + r.w - 14.0 - 32.0 - 6.0 - wide.iter().sum::<f32>() - 6.0;
        for (i, (name, _)) in SPANS.iter().enumerate() {
            let b = Rect::new(x, r.y + 20.0, wide[i], 32.0);
            tab(p, Act::Span(i as u8), b, name, self.span == i);
            x += wide[i] + 2.0
        }
        let b = Rect::new(r.x + r.w - 46.0, r.y + 20.0, 32.0, 32.0);
        let l = p.item(Act::Close, b, "Close", Kind::Button);
        p.light(b, 10.0, l);
        let (cx, cy) = b.mid();
        g.icon(
            "M5.5 5.5l9 9M14.5 5.5l-9 9",
            cx,
            cy,
            18.0,
            1.5,
            (mix(DIM, WHITE, l), 1.0),
            false,
        );
        let w = (r.w - 38.0 - 8.0) / 5.0;
        for (i, name) in METERS.iter().enumerate() {
            let b = Rect::new(r.x + 19.0 + i as f32 * (w + 2.0), r.y + 72.0, w, 62.0);
            let on = self.meter == i;
            let v = total(i, sample.map(|l| l.all[i]));
            let l = p.item(Act::Meter(i as u8), b, &format!("{name} {v}"), Kind::Button);
            if on {
                g.pill(b, 14.0, (WHITE, 0.1))
            } else {
                p.light(b, 14.0, l)
            }
            let c = (if on { WHITE } else { mix(DIM, WHITE, l) }, 1.0);
            g.text(
                name,
                Rect::new(b.x + 12.0, b.y + 9.0, w - 14.0, 18.0),
                13.5,
                400,
                Align::Left,
                c,
            );
            g.text(
                &v,
                Rect::new(b.x + 12.0, b.y + 27.0, w - 14.0, 26.0),
                20.0,
                300,
                Align::Left,
                c,
            )
        }
        self.plot(p, shelf, r, s, &pts, here, clock);
        // What the list shows.
        let head = Rect::new(r.x + 31.0, r.y + 296.0, r.w - 62.0, 46.0);
        let mut x = head.x;
        let title = match &self.file {
            None if self.at.is_none() => "Now".into(),
            None => pts
                .get(here)
                .map_or(String::new(), |q| when(self.span, q.t, clock)),
            Some(f) => {
                let name = f.path.rsplit('\\').next().unwrap_or(&f.path);
                let w = g.width(name, 13.5, 500).min(330.0);
                g.text(
                    name,
                    Rect::new(x, head.y, w + 1.0, head.h),
                    13.5,
                    500,
                    Align::Left,
                    (INK, 1.0),
                );
                x += w + 5.0;
                match &f.by {
                    None => "is being checked",
                    Some(v) if v.is_empty() && !f.hidden => "is free",
                    Some(_) => "is open in",
                }
                .into()
            }
        };
        let w = g.width(&title, 13.5, 500);
        g.text(
            &title,
            Rect::new(x, head.y, w + 2.0, head.h),
            13.5,
            500,
            Align::Left,
            (INK, 1.0),
        );
        if self.at.is_some() || self.file.is_some() {
            let name = if self.file.is_some() {
                "Back"
            } else {
                "Back to now"
            };
            let b = Rect::new(
                x + w + 8.0,
                head.y + 7.0,
                g.width(name, 13.5, 400) + 20.0,
                32.0,
            );
            tab(p, Act::ToNow, b, name, false)
        }
        if self.file.is_none() && self.at.is_none() {
            let mut x = head.x + head.w + 10.0;
            for (i, name) in crate::deep::NAMES.iter().enumerate().rev() {
                let w = g.width(name, 13.5, 400) + 20.0;
                x -= w;
                tab(
                    p,
                    Act::Do(DEEP, i),
                    Rect::new(x, head.y + 7.0, w, 32.0),
                    name,
                    false,
                );
                x -= 2.0
            }
        }
        self.apps(p, shelf, r, focus, s, &pts, here);
        // The foot.
        let y = r.y + r.h - FOOT;
        g.pill(Rect::new(r.x + 1.0, y, r.w - 2.0, 1.0), 0.0, (WHITE, 0.08));
        let line = |x: f32, w: f32| Rect::new(x, y, w, FOOT);
        let (text, button) = match &self.note {
            Some(n) => (
                &*n.text,
                n.again.as_ref().map(|_| (Act::Again, "Start again")),
            ),
            None => (
                "Drop a file here to see what is using it",
                Some((Act::Choose, "Choose a file")),
            ),
        };
        let mut x = r.x + 31.0;
        if self.note.is_none() {
            g.icon(
                PAGE,
                x + 11.0,
                y + FOOT / 2.0,
                22.0,
                1.4,
                (SOFT, 1.0),
                false,
            );
            x += 35.0
        }
        let bw = button
            .as_ref()
            .map_or(0.0, |b| g.width(b.1, 13.5, 500) + 24.0);
        g.text(
            text,
            line(x, r.x + r.w - 14.0 - bw - 8.0 - x),
            13.5,
            400,
            Align::Left,
            (SOFT, 1.0),
        );
        if let Some((a, name)) = button {
            let b = Rect::new(r.x + r.w - 14.0 - bw, y + 12.5, bw, 32.0);
            word(p, a, b, name, 0.0, 0.1)
        }
        if self.hang {
            let b = Rect::new(r.x + 10.0, r.y + 10.0, r.w - 20.0, r.h - 20.0);
            g.pill(b, 14.0, (0x1C2021, 0.96));
            g.dashes(b, 14.0, 1.5, (WHITE, 0.6));
            g.text(
                "Drop it to see what is using it",
                b,
                20.0,
                300,
                Align::Center,
                (INK, 1.0),
            )
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn plot(
        &mut self,
        p: &mut Page,
        shelf: &Shelf,
        r: Rect,
        s: &Shared,
        pts: &[Pt],
        here: usize,
        clock: u64,
    ) {
        let g = p.g;
        let m = self.meter;
        let b = Rect::new(r.x + 31.0, r.y + PLOT_Y, PLOT_W, 154.0);
        for y in [TOP, ZERO] {
            g.pill(Rect::new(b.x, b.y + y, b.w, 1.0), 0.0, (WHITE, 0.1))
        }
        let small = |t: &str, x: f32, y: f32, w: f32, a| {
            g.text(t, Rect::new(x, y, w, 18.0), 12.0, 400, a, (REST, 1.0))
        };
        let top = most(m, pts);
        let name = if m == DISK || m == NET {
            format!("{top:.0} MB/s")
        } else {
            "100%".into()
        };
        small(&name, b.x, b.y + 5.0, 120.0, Align::Left);
        let Some(at) = pts.get(here) else {
            return small(
                "Reading the first numbers…",
                b.x,
                b.y + 70.0,
                b.w,
                Align::Center,
            );
        };
        let x = |q: &Pt| b.x + q.x * PLOT_W;
        let y = |v: Option<f32>| b.y + ZERO - (ZERO - TOP) * (v.unwrap_or(0.0) / top).min(1.0);
        // The line stops while the laptop was off. Over 30 days a night is only a few pixels, so there the soft fill goes on, or it looks like stripes.
        let (mut line, mut area, mut last) = (String::new(), String::new(), None);
        for q in pts {
            if q.v.is_none() {
                if let (Some(l), true) = (last, self.span < 3) {
                    area += &format!("L{l:.1} {:.1}Z", b.y + ZERO)
                }
                last = None;
                continue;
            }
            let (qx, qy) = (x(q), y(q.v));
            let pen = if last.is_some() { 'L' } else { 'M' };
            line += &format!("{pen}{qx:.1} {qy:.1}");
            area += &if last.is_some() || self.span == 3 && !area.is_empty() {
                format!("L{qx:.1} {qy:.1}")
            } else {
                format!("M{qx:.1} {:.1}L{qx:.1} {qy:.1}", b.y + ZERO)
            };
            last = Some(qx)
        }
        area += &format!("L{:.1} {:.1}Z", b.x + b.w, b.y + ZERO);
        let grow = if self.still {
            1.0
        } else {
            ease(
                [0.05, 0.7, 0.1, 1.0],
                self.changed.elapsed().as_secs_f32() / 0.2,
            )
        };
        let k = 0.15 + 0.85 * grow;
        let zero = b.y + ZERO;
        g.clip(Rect::new(b.x, b.y, b.w + 1.0, 154.0), || {
            g.fade(0.2 + 0.8 * grow, || {
                g.with(
                    windows_numerics::Matrix3x2 {
                        M11: 1.0,
                        M12: 0.0,
                        M21: 0.0,
                        M22: k,
                        M31: 0.0,
                        M32: zero * (1.0 - k),
                    },
                    || g.graph(&area, &line, b.y + TOP, zero),
                )
            })
        });
        let hair = |x: f32| {
            g.pill(
                Rect::new(x - 0.5, b.y + TOP, 1.0, ZERO - TOP),
                0.0,
                (WHITE, 0.34),
            )
        };
        let text = |i: usize| {
            let q = &pts[i];
            (
                total(m, q.v),
                format!("{}{}", when(self.span, q.t, clock), self.blame(s, pts, i)),
            )
        };
        let told = text(here);
        p.item(
            Act::Plot,
            Rect::new(b.x - 6.0, b.y + 5.0, b.w + 12.0, 128.0),
            &format!("Moment: {}, {}", told.0, told.1),
            Kind::Slider((at.x.clamp(0.0, 1.0) * 100.0) as u8),
        );
        if self.at.is_some() {
            hair(x(at))
        }
        g.dot(x(at), y(at.v), 6.5, (PANEL, 1.0));
        g.dot(x(at), y(at.v), 4.5, (GREEN, 1.0));
        if self.span > 0 {
            for i in peaks(pts, top) {
                let Some(a) = self.sample(s, pts, i).and_then(|l| {
                    l.apps
                        .iter()
                        .max_by(|a, b| a.1[m].total_cmp(&b.1[m]))
                        .filter(|a| a.1[m] > 0.0)
                }) else {
                    continue;
                };
                let who = &s.book.all[a.0 as usize];
                let act = Act::Moment(pts[i].t);
                let r = Rect::new(x(&pts[i]) - 14.0, y(pts[i].v) - 32.0, 28.0, 28.0);
                let (v, _) = text(i);
                let l = p.item(
                    act,
                    r,
                    &format!("{}, {}, {v}", who.name, when(self.span, pts[i].t, clock)),
                    Kind::Button,
                );
                let l = if self.at == Some(pts[i].t) { 1.0 } else { l };
                picture(
                    p,
                    shelf,
                    who,
                    Rect::new(r.x + 4.0, r.y + 4.0, 20.0, 20.0),
                    l,
                )
            }
        }
        let mut clear = None;
        if let Some(i) = self.mx.filter(|_| !self.hang).map(|x| self.near(pts, x)) {
            hair(x(&pts[i]));
            let (v, t) = text(i);
            let (vw, tw) = (g.width(&v, 12.5, 500), g.width(&t, 12.5, 400));
            let w = (vw + tw + 22.0).min(b.w);
            let mid = x(&pts[i]).clamp(b.x + w / 2.0, b.x + b.w - w / 2.0);
            let box_ = Rect::new(mid - w / 2.0, b.y + 133.0, w, 22.0);
            g.pill(box_, 7.0, (0x262B2D, 1.0));
            let part = |t: &str, x: f32, w: f32, weight, c| {
                g.text(
                    t,
                    Rect::new(x, box_.y, w, 22.0),
                    12.5,
                    weight,
                    Align::Left,
                    (c, 1.0),
                )
            };
            part(&v, box_.x + 9.0, vw + 2.0, 500, WHITE);
            part(&t, box_.x + 13.0 + vw, w - vw - 20.0, 400, SOFT);
            clear = Some((mid, w / 2.0 + 24.0))
        }
        let free = |x: f32| clear.is_none_or(|(m, w): (f32, f32)| (x - m).abs() > w);
        if self.span == 0 {
            if free(b.x + 38.0) {
                small("1 minute ago", b.x, b.y + 135.0, 120.0, Align::Left)
            }
            if free(b.x + b.w - 11.0) {
                small("Now", b.x + b.w - 60.0, b.y + 135.0, 60.0, Align::Right)
            }
        } else {
            for (t, name) in ticks(self.span, clock) {
                let x = b.x + t * PLOT_W;
                if free(x) {
                    small(&name, x - 40.0, b.y + 135.0, 80.0, Align::Center)
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn apps(
        &mut self,
        p: &mut Page,
        shelf: &Shelf,
        r: Rect,
        focus: Option<&Act>,
        s: &Shared,
        pts: &[Pt],
        here: usize,
    ) {
        let g = p.g;
        let m = self.meter;
        let mut rows = self.rows(s, pts, here);
        let on_row = |a: &Act| matches!(a, Act::Prog(_) | Act::End(_));
        self.sort(&mut rows, s, focus.is_some_and(on_row));
        let v = Rect::new(r.x, r.y + LIST_Y, r.w, r.h - LIST_Y - FOOT);
        self.list.view = v;
        self.list.spots.clear();
        let mut y = 0.0;
        for q in &rows {
            let h = if self.warn.is_some_and(|w| w.0 == q.id) {
                60.0
            } else {
                44.0
            };
            self.list
                .spots
                .push((Act::Prog(q.id), Rect::new(r.x + 19.0, y, r.w - 38.0, h)));
            y += h
        }
        self.list.high = y + 14.0;
        self.list.move_by(0.0);
        if let (Some((id, _)), true) = (self.warn, std::mem::take(&mut self.asks)) {
            self.list.reveal(&Act::Prog(id))
        }
        if rows.is_empty() {
            let text = match &self.file {
                Some(f) if f.by.is_none() => "",
                Some(f) if !Path::new(&f.path).exists() => "This file is not there any more.",
                Some(f) if f.hidden => {
                    "Something is using it, but Windows does not tell Quanta which program. It may run with admin rights."
                }
                Some(_) => "You can move, rename or delete it now.",
                None if self.past() => "Your laptop or Quanta was off.",
                None => "",
            };
            let h = g.words(text, v.x + 31.0, v.y, v.w - 62.0, 13.5, 400, (DIM, 1.0));
            if self.file.as_ref().is_some_and(|f| f.by.is_some()) {
                let name = "Show in File Explorer";
                let b = Rect::new(
                    v.x + 19.0,
                    v.y + h + 12.0,
                    g.width(name, 13.5, 500) + 24.0,
                    32.0,
                );
                word(p, Act::ShowIt, b, name, 0.1, 0.18)
            }
            return;
        }
        let full = rows
            .iter()
            .map(|q| q.v)
            .fold([25.0, 4000.0, 20.0, 5.0, 25.0][m], f32::max);
        let scroll = self.list.scroll;
        p.clip = Some(v);
        g.clip(v, || {
            for (q, (act, spot)) in rows.iter().zip(&self.list.spots) {
                let b = Rect::new(spot.x, v.y - scroll + spot.y, spot.w, spot.h);
                if b.y + b.h < v.y || b.y > v.y + v.h {
                    continue;
                }
                self.row(p, shelf, q, act, b, focus, s, q.v / full)
            }
        });
        p.clip = None;
        g.fade_ends(
            Rect::new(v.x + 1.0, v.y, v.w - 2.0, v.h),
            scroll > 2.0,
            scroll < self.list.most() - 2.0,
            PANEL,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        p: &mut Page,
        shelf: &Shelf,
        q: &Row,
        act: &Act,
        b: Rect,
        focus: Option<&Act>,
        s: &Shared,
        part: f32,
    ) {
        let g = p.g;
        let who = &s.book.all[q.id as usize];
        let warn = self.warn.filter(|w| w.0 == q.id);
        let value = amount(self.meter, q.v);
        let end = Act::End(q.id);
        let on = |a: Option<&Act>| a == Some(act) || a == Some(&end);
        let hot = on(p.hover.as_ref()) || on(focus);
        let lit = p.flow.at(
            format!("row{}", q.id),
            (hot || warn.is_some()) as u8 as f32,
            90.0,
        );
        let label = if self.file.is_some() {
            who.name.clone()
        } else {
            format!("{}, {value} {}", who.name, METERS[self.meter])
        };
        p.item(act.clone(), b, &label, Kind::Button);
        p.light(b, 12.0, lit);
        picture(
            p,
            shelf,
            who,
            Rect::new(b.x + 12.0, b.y + (b.h - 26.0) / 2.0, 26.0, 26.0),
            lit,
        );
        let x = b.x + 52.0;
        let right = b.x + b.w - 12.0;
        if let Some((_, why)) = warn {
            let go = if who.again() { "Restart" } else { "End anyway" };
            let (w1, w2) = (
                g.width("Cancel", 13.5, 500) + 24.0,
                g.width(go, 13.5, 500) + 24.0,
            );
            let y = b.y + 14.0;
            let yes = Rect::new(right - w2, y, w2, 32.0);
            let no = Rect::new(yes.x - 6.0 - w1, y, w1, 32.0);
            let w = no.x - 8.0 - x;
            g.text(
                &who.name,
                Rect::new(x, b.y + 11.0, w, 18.0),
                13.5,
                400,
                Align::Left,
                (WHITE, 1.0),
            );
            g.text(
                why,
                Rect::new(x, b.y + 31.0, w, 17.0),
                12.5,
                400,
                Align::Left,
                (SOFT, 1.0),
            );
            word(p, Act::No, no, "Cancel", 0.0, 0.1);
            let l = p.item(
                Act::Yes(q.id),
                yes,
                &if who.again() {
                    format!("Restart {}", who.name)
                } else {
                    format!("End {} anyway", who.name)
                },
                Kind::Button,
            );
            g.pill(yes, 10.0, (mix(INK, WHITE, l), 1.0));
            g.text(go, yes, 13.5, 500, Align::Center, (PANEL, 1.0));
            return;
        }
        let file = self.file.is_some();
        let bar = Rect::new(
            right - if file { 104.0 } else { 188.0 },
            b.y + 20.0,
            104.0,
            4.0,
        );
        if self.may() && who.can_end() && (hot || file) {
            let what = if who.again() { "Restart" } else { "End task" };
            let w = g.width(what, 13.5, 500) + 24.0;
            let e = Rect::new(bar.x + 104.0 - w, b.y + 6.0, w, 32.0);
            word(p, end, e, what, 0.1, 0.18)
        } else if !file {
            g.pill(bar, 2.0, (WHITE, 0.1));
            let part = if q.v > 0.0 { part.max(0.015) } else { 0.0 };
            // Whole steps of 2 pixels: a glide you cannot see would still draw all the time.
            let part = (part * 52.0).ceil() / 52.0;
            let part = p.flow.at(format!("bar{}", q.id), part, 400.0);
            if part > 0.0 {
                g.pill(
                    Rect::new(bar.x, bar.y, (104.0 * part).max(1.5), 4.0),
                    2.0,
                    (0xC9CECC, 1.0),
                )
            }
        }
        if !file {
            g.text(
                &value,
                Rect::new(right - 74.0, b.y, 74.0, b.h),
                13.5,
                400,
                Align::Right,
                (INK, 1.0),
            )
        }
        let sub = match who.kind {
            Sort::Ours => "This desktop".into(),
            Sort::Windows | Sort::Services => "Part of Windows".into(),
            _ if q.n > 1 => format!("{} processes", q.n),
            _ => String::new(),
        };
        let room = bar.x - 14.0 - x;
        let sw = if sub.is_empty() {
            0.0
        } else {
            g.width(&sub, 12.5, 400) + 11.0
        };
        let nw = (g.width(&who.name, 13.5, 400) + 1.0).min(room - sw);
        g.text(
            &who.name,
            Rect::new(x, b.y, nw, b.h),
            13.5,
            400,
            Align::Left,
            (mix(SOFT, WHITE, lit), 1.0),
        );
        g.text(
            &sub,
            Rect::new(x + nw + 10.0, b.y, sw, b.h),
            12.5,
            400,
            Align::Left,
            (REST, 1.0),
        )
    }
}
fn picture(p: &Page, shelf: &Shelf, who: &Prog, r: Rect, lit: f32) {
    let (x, y) = r.mid();
    if who.kind == Sort::Ours {
        let k = r.w / 20.0;
        p.g.icon(LOGO, x, y, r.w, 0.0, (INK, 1.0), true);
        return p.g.dot(x + 5.03 * k, y + 5.03 * k, 2.67 * k, (GREEN, 1.0));
    }
    let path = if who.path.is_empty() {
        "C:\\Windows\\System32\\svchost.exe"
    } else {
        &who.path
    };
    shelf.draw(p.g, path, &who.name, r, lit)
}
fn tab(p: &mut Page, a: Act, r: Rect, name: &str, on: bool) {
    let l = p.item(a, r, name, Kind::Button);
    if on {
        p.g.pill(r, 10.0, (WHITE, 0.1))
    } else {
        p.light(r, 10.0, l)
    }
    let c = if on { WHITE } else { mix(DIM, WHITE, l) };
    p.g.text(name, r, 13.5, 400, Align::Center, (c, 1.0))
}
/// A button with white words. `rest` and `lit`: how bright it is behind them.
pub fn word(p: &mut Page, a: Act, r: Rect, name: &str, rest: f32, lit: f32) {
    let l = p.item(a, r, name, Kind::Button);
    p.g.pill(r, 10.0, (WHITE, rest + (lit - rest) * l));
    p.g.text(name, r, 13.5, 500, Align::Center, (WHITE, 1.0))
}

// ---- A file from File Explorer
/// Lets you drop files on a window. It only reads the name and never moves the file.
#[implement(IDropTarget)]
struct Door;
pub fn open_door(h: HWND) {
    let d: IDropTarget = Door.into();
    let _ = unsafe { RegisterDragDrop(h, &d) };
}
pub fn close_door(h: HWND) {
    let _ = unsafe { RevokeDragDrop(h) };
}
pub fn dropped(o: Ref<IDataObject>) -> Vec<String> {
    let f = FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    unsafe {
        let Some(mut m) = o.as_ref().and_then(|o| o.GetData(&f).ok()) else {
            return vec![];
        };
        let h = HDROP(m.u.hGlobal.0);
        let all = (0..DragQueryFileW(h, u32::MAX, None)).map(|i| {
            let mut b = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
            DragQueryFileW(h, i, Some(&mut b));
            apps::wide(&b)
        });
        let all = all.filter(|p| !p.is_empty()).collect();
        ReleaseStgMedium(&mut m);
        all
    }
}
/// Never "move": after that File Explorer would delete the file.
pub fn soft(e: *mut DROPEFFECT, ok: bool) {
    unsafe {
        *e = if !ok {
            DROPEFFECT_NONE
        } else if (*e).contains(DROPEFFECT_LINK) {
            DROPEFFECT_LINK
        } else {
            *e & DROPEFFECT_COPY
        }
    }
}
impl IDropTarget_Impl for Door_Impl {
    fn DragEnter(
        &self,
        o: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let ok = !dropped(o).is_empty();
        soft(e, ok);
        push(Ev::Hang(ok));
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        soft(e, true);
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        push(Ev::Hang(false));
        Ok(())
    }
    fn Drop(
        &self,
        o: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let f = dropped(o).into_iter().next();
        soft(e, f.is_some());
        push(f.map_or(Ev::Hang(false), Ev::Dropped));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(t: u64, cpu: f32) -> Sample {
        Sample {
            t,
            all: [cpu, 50.0, 0.0, 0.0, 0.0],
            apps: vec![],
        }
    }
    #[test]
    fn words() {
        assert_eq!(
            [size(3.0), size(244.0), size(1330.0)],
            ["10 MB", "240 MB", "1.3 GB"]
        );
        assert_eq!(
            [speed(0.01), speed(0.31), speed(52.4)],
            ["0 MB/s", "0.3 MB/s", "52 MB/s"]
        );
        assert_eq!([amount(CPU, 0.4), amount(CPU, 6.2)], ["<1%", "6%"]);
        let now = 1_800_000_000_000;
        assert_eq!(when(0, now - 1100, now), "1 second ago");
        assert!(when(1, now - DAY, now).starts_with("Yesterday at "));
        for (span, n) in [(1, 4), (2, 7), (3, 6)] {
            assert!(ticks(span, now).len().abs_diff(n) <= 1, "{span}")
        }
    }
    #[test]
    fn a_spike_never_gets_lost() {
        let now = 1_800_000_000_000 / SLOT * SLOT + 60_000;
        let mut s = Shared::default();
        assert!(points(&s, 3, CPU, now).is_empty());
        s.log.push_back(sample(now, 7.0));
        // 20 days of five minutes, one of them busy, with a day off in between.
        for i in (1..5760).rev().filter(|i| !(1000..1288).contains(i)) {
            let t = now / SLOT * SLOT - i * SLOT;
            s.past.push(sample(t, if i == 3000 { 95.0 } else { 12.0 }))
        }
        for span in [1, 2, 3] {
            let p = points(&s, span, CPU, now);
            assert_eq!(p.len(), FINE + 1);
            assert!(p.windows(2).all(|w| w[0].t < w[1].t && w[0].x < w[1].x))
        }
        let p = points(&s, 3, CPU, now);
        let top = peaks(&p, 100.0);
        assert_eq!(top.len(), 1);
        assert_eq!(p[top[0]].v, Some(95.0));
        assert_eq!(s.past[p[top[0]].i].t, now / SLOT * SLOT - 3000 * SLOT);
        // Before the first line, and on the day off, there is nothing.
        assert!(p[0].v.is_none() && p.iter().filter(|q| q.v.is_none()).count() > 90);
        assert!(points(&s, 1, CPU, now).iter().all(|q| q.v.is_some()));
    }
}
