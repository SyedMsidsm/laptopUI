//! The notch at the top of the screen: a small pill that shows what runs. It grows into Quanta, or into your tools. Here stands how it looks. What it does stands in desk/notch.rs.
use crate::{
    assist::LOGO,
    bits::{self, Text, file_name},
    drawer::Drawer,
    gfx::*,
    quick::horn,
    record,
    remind::{self, Due},
    ring::weigh,
    switches::Voice,
    ui::*,
};
use std::time::{Duration, Instant};

pub const PILL: f32 = 30.0;
pub const LEAST: f32 = 92.0;
/// How long it takes to grow, and to close, in milliseconds.
pub const GROW: f32 = 240.0;
pub const SHUT: f32 = 170.0;

/// Its buttons are Act::Do with one of these numbers.
const TOOLS: u8 = 231;
const MINUTES: u8 = 232;
const WHAT: u8 = 233;
/// A file on the shelf, and its X.
const FILE: u8 = 234;
const OFF: u8 = 235;
const LOAD: u8 = 236;
/// 0: the laptop, then each app.
const HUSH: u8 = 237;
const DONE: u8 = 238;
pub const TALK: Act = Act::Do(TOOLS, 0);
pub const REST: Act = Act::Do(TOOLS, 4);
pub const SOUND: Act = Act::Do(TOOLS, 5);
pub const MIC: Act = Act::Do(TOOLS, 6);
pub const GO: Act = Act::Do(TOOLS, 7);
/// The pill itself.
pub const OPEN: Act = Act::Do(TOOLS, 8);
const EMPTY: Act = Act::Do(TOOLS, 9);
const CLEAR: Act = Act::Do(TOOLS, 10);
const PLACE: Act = Act::Do(TOOLS, 11);
const STOP_LOAD: Act = Act::Do(TOOLS, 12);
/// Where you type a reminder, and the button beside it.
pub const FIELD: Act = Act::Do(TOOLS, 13);
pub const ADD: Act = Act::Do(TOOLS, 14);
const PAUSE_LOAD: Act = Act::Do(TOOLS, 15);
/// Where a link goes, and the button beside it.
pub const LINK: Act = Act::Do(TOOLS, 16);
pub const LINK_GO: Act = Act::Do(TOOLS, 17);
const ARROW: &str = "M10 3.6v9M6.4 9.2L10 12.8l3.6-3.6M4 16.4h12";
const LINKED: &str = "M8.3 11.7l3.4-3.4M9.2 5.9l1.3-1.3a3.4 3.4 0 0 1 4.9 4.9l-1.3 1.3M10.8 14.1l-1.3 1.3a3.4 3.4 0 0 1-4.9-4.9l1.3-1.3";
/// The tabs count from here.
const FIRST: usize = 20;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Clips,
    Files,
    Loads,
    Loud,
    Time,
    Film,
}
pub const TABS: [Tab; 6] = [Tab::Clips, Tab::Files, Tab::Loads, Tab::Loud, Tab::Time, Tab::Film];
impl Tab {
    pub fn act(self) -> Act {
        Act::Do(TOOLS, FIRST + self as usize)
    }
    fn face(self) -> (&'static str, &'static str) {
        match self {
            Tab::Clips => (
                "Clipboard",
                "M7.5 4.5H6A1.3 1.3 0 0 0 4.7 5.8v9.7A1.3 1.3 0 0 0 6 16.8h8a1.3 1.3 0 0 0 1.3-1.3V5.8A1.3 1.3 0 0 0 14 4.5h-1.5M7.5 3.2h5v2.8h-5z",
            ),
            Tab::Files => ("Files", SHELF),
            Tab::Loads => ("Downloads", ARROW),
            Tab::Loud => ("Volume", horn(100)),
            Tab::Time => (
                "Timer",
                "M10 4.2a6.4 6.4 0 1 1 0 12.8 6.4 6.4 0 0 1 0-12.8zM10 7.4v3.4l2.2 1.5M8.2 2.6h3.6",
            ),
            Tab::Film => (
                "Record",
                "M10 3.4a6.6 6.6 0 1 1 0 13.2 6.6 6.6 0 0 1 0-13.2zM10 7.6a2.4 2.4 0 1 1 0 4.8 2.4 2.4 0 0 1 0-4.8z",
            ),
        }
    }
}
const SHELF: &str = "M3.4 11.2l2.1-6.4h9l2.1 6.4v4.1a1.2 1.2 0 0 1-1.2 1.2H4.6a1.2 1.2 0 0 1-1.2-1.2zM3.4 11.2h3.9l1 2.1h3.4l1-2.1h3.9";
const CROSS: &str = "M5.5 5.5l9 9M14.5 5.5l-9 9";
const TICK: &str = "M5 10.4l3.4 3.4 6.8-7.4";
/// What a press on one of the tools means for the desktop.
#[derive(Debug, PartialEq)]
pub enum Press {
    Open,
    Talk,
    Tab(Tab),
    /// Minutes. 0: stop.
    Focus(u64),
    Sound,
    Mic,
    /// 0: an area, 1: a window, 2: the whole screen.
    What(usize),
    Film,
    /// The shelf: opens a file, takes it off, or takes all off.
    File(usize),
    Off(usize),
    Empty,
    /// The downloads: opens one, clears the list, opens the folder, stops Quanta's own.
    Load(usize),
    Clear,
    Place,
    Stop,
    Pause,
    Link,
    LinkGo,
    /// 0: the laptop, then each app.
    Hush(usize),
    /// The reminders.
    Done(usize),
    Field,
    Add,
}
pub fn meaning(a: &Act) -> Option<Press> {
    Some(match *a {
        OPEN => Press::Open,
        TALK => Press::Talk,
        REST => Press::Focus(0),
        SOUND => Press::Sound,
        MIC => Press::Mic,
        GO => Press::Film,
        EMPTY => Press::Empty,
        CLEAR => Press::Clear,
        PLACE => Press::Place,
        STOP_LOAD => Press::Stop,
        FIELD => Press::Field,
        ADD => Press::Add,
        PAUSE_LOAD => Press::Pause,
        LINK => Press::Link,
        LINK_GO => Press::LinkGo,
        Act::Do(TOOLS, n) => Press::Tab(*TABS.get(n.checked_sub(FIRST)?)?),
        Act::Do(FILE, n) => Press::File(n),
        Act::Do(OFF, n) => Press::Off(n),
        Act::Do(LOAD, n) => Press::Load(n),
        Act::Do(HUSH, n) => Press::Hush(n),
        Act::Do(DONE, n) => Press::Done(n),
        Act::Do(MINUTES, n) => Press::Focus(n as u64),
        Act::Do(WHAT, n) => Press::What(n),
        _ => return None,
    })
}

/// A width and a height on their way to others.
pub struct Glide {
    from: (f32, f32),
    to: (f32, f32),
    began: Instant,
    long: f32,
}
impl Glide {
    pub fn at(size: (f32, f32)) -> Glide {
        Glide { from: size, to: size, began: Instant::now(), long: 0.0 }
    }
    /// `ms`: how long it takes. 0: at once.
    pub fn to(&mut self, size: (f32, f32), ms: f32) {
        if size != self.to {
            *self = Glide { from: self.now(), to: size, began: Instant::now(), long: ms }
        }
    }
    fn part(&self) -> f32 {
        if self.long <= 0.0 {
            return 1.0;
        }
        (self.began.elapsed().as_secs_f32() * 1000.0 / self.long).min(1.0)
    }
    /// A little longer than it takes, so that its last picture is drawn too.
    pub fn moving(&self) -> bool {
        let t = self.began.elapsed().as_secs_f32() * 1000.0;
        self.from != self.to && self.long > 0.0 && t < self.long + 34.0
    }
    pub fn now(&self) -> (f32, f32) {
        let k = ease([0.2, 0.0, 0.0, 1.0], self.part());
        let f = |a: f32, b: f32| a + (b - a) * k;
        (f(self.from.0, self.to.0), f(self.from.1, self.to.1))
    }
    /// The most room it takes until it is there.
    pub fn most(&self) -> (f32, f32) {
        if self.part() < 1.0 {
            (self.from.0.max(self.to.0), self.from.1.max(self.to.1))
        } else {
            self.to
        }
    }
}
/// The body. Only the lower corners are round: the upper ones hang above the screen. A pill has rounder ones for its size.
pub fn body(g: &Gfx, r: Rect, inside: impl FnOnce()) {
    let k = ((r.h - PILL) / 60.0).clamp(0.0, 1.0);
    let b = Rect::new(r.x, r.y - 30.0, r.w, r.h + 30.0);
    g.panel(b, 15.0 + 5.0 * k, crate::sky::light());
    g.through_pill(b, 15.0 + 5.0 * k, inside)
}

/// What runs now, and how your films are made.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Runs {
    /// The seconds of focus time that are left, and all its minutes.
    pub focus: Option<(u64, u64)>,
    /// The seconds of the film.
    pub film: Option<(u64, record::Is)>,
    pub sound: bool,
    pub mic: bool,
    pub load: Option<Dl>,
}
/// A download in the pill.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dl {
    /// Bytes in a second, and in thousandths how far, when somebody knows.
    Fast(u64, Option<u16>),
    Waiting(Option<u16>),
    /// yt-dlp puts the parts together.
    Saving,
    /// For a few seconds after the end.
    Done,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sign {
    None,
    Film,
    Arrow,
    Tick,
}
fn speed(b: u64) -> String {
    if b == 0 { "0 KB/s".into() } else { format!("{}/s", weigh(b)) }
}
impl Runs {
    pub fn any(&self) -> bool {
        self.focus.is_some() || self.film.is_some() || self.load.is_some()
    }
    /// The words beside the logo: the download, the film with its dot, then the focus time.
    fn words(&self) -> Vec<(String, Sign)> {
        let load = self.load.map(|d| match d {
            Dl::Fast(b, _) => (speed(b), Sign::Arrow),
            Dl::Waiting(_) => ("Waiting".into(), Sign::Arrow),
            Dl::Saving => ("Saving".into(), Sign::Arrow),
            Dl::Done => ("Downloaded".into(), Sign::Tick),
        });
        let film = self.film.map(|f| (film_words(f), Sign::Film));
        let focus = self.focus.map(|f| (record::span(f.0), Sign::None));
        load.into_iter().chain(film).chain(focus).collect()
    }
}
fn film_words((s, is): (u64, record::Is)) -> String {
    match is {
        record::Is::Opening => "Starts".into(),
        record::Is::Ending => "Saving".into(),
        _ => record::span(s),
    }
}
/// A running time must not make the pill tremble, so every figure counts as wide as a 0.
fn wide(g: &Gfx, t: &str, size: f32) -> f32 {
    let t: String = t.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    g.width(&t, size, 400).ceil()
}
fn live(g: &Gfx, x: f32, y: f32, is: record::Is) {
    let c = if is == record::Is::Rolling { (GREEN, 1.0) } else { (SOFT, 0.6) };
    g.dot(x, y, 4.0, c)
}
fn logo(g: &Gfx, x: f32, y: f32, size: f32) {
    g.at(size / 16.4, x, y, || {
        g.icon(LOGO, 0.0, 0.0, 20.0, 0.0, (INK, 1.0), true);
        g.dot(5.03, 5.03, 2.67, (GREEN, 1.0))
    })
}
const SMALL: f32 = 17.0;
impl Sign {
    fn room(self) -> f32 {
        match self {
            Sign::None => 0.0,
            Sign::Film => 18.0,
            Sign::Arrow | Sign::Tick => 17.0,
        }
    }
}
/// A speed changes each second, and the pill must not: it has room for the longest one.
fn slot(g: &Gfx, t: &str, sign: Sign) -> f32 {
    let w = wide(g, t, 13.0);
    if sign == Sign::Arrow && t.ends_with("/s") { w.max(wide(g, "000.0 MB/s", 13.0)) } else { w }
}
fn long(g: &Gfx, r: &Runs) -> f32 {
    let one = |(t, sign): &(String, Sign)| 10.0 + slot(g, t, *sign) + sign.room();
    SMALL + r.words().iter().map(one).sum::<f32>()
}
pub fn pill_size(g: &Gfx, r: &Runs) -> (f32, f32) {
    ((long(g, r) + 32.0).max(LEAST), PILL)
}
pub fn pill(g: &Gfx, runs: &Runs, r: Rect) {
    let (mut x, y) = (r.mid().0 - long(g, runs) / 2.0, r.y + PILL / 2.0 - 0.5);
    logo(g, x + SMALL / 2.0, y, SMALL);
    x += SMALL;
    for (t, sign) in runs.words() {
        x += 10.0;
        match (sign, runs.film) {
            (Sign::Film, Some(f)) => live(g, x + 4.0, y, f.1),
            (Sign::Arrow, _) => g.icon(ARROW, x + 6.0, y, 14.0, 1.9, (GREEN, 1.0), false),
            (Sign::Tick, _) => g.icon(TICK, x + 6.0, y, 15.0, 2.0, (GREEN, 1.0), false),
            _ => {}
        }
        x += sign.room();
        let w = slot(g, &t, sign);
        g.text(&t, Rect::new(x, y - 10.0, w + 4.0, 20.0), 13.0, 400, Align::Left, (INK, 1.0));
        x += w
    }
    // How far it is, when somebody knows.
    if let Some(Dl::Fast(_, Some(k)) | Dl::Waiting(Some(k))) = runs.load {
        let b = Rect::new(r.x + 15.0, r.y + PILL - 4.5, r.w - 30.0, 2.0);
        g.pill(b, 1.0, (WHITE, 0.18));
        g.pill(Rect::new(b.x, b.y, (b.w * k as f32 / 1000.0).max(2.0), b.h), 1.0, (GREEN, 1.0))
    }
}

// ---- The tools
pub const HEAD: f32 = 54.0;
/// What the tools show, apart from the clipboard.
pub struct Sees<'a> {
    pub runs: Runs,
    pub what: usize,
    pub drawer: &'a Drawer,
    /// Quanta's own download.
    pub own: Option<crate::load::Own>,
    /// All downloads together, bytes in a second.
    pub fast: u64,
    /// A line under the link field.
    pub line: bool,
    pub voices: &'a [Voice],
    /// How loud the laptop is. 0: it is muted.
    pub vol: Option<u8>,
    pub dues: &'a [Due],
    pub icons: &'a bits::Shelf,
}
/// More apps than this do not fit.
const APPS: usize = 6;
const DUES: usize = 4;
const TILE: (f32, f32) = (102.4, 104.0);
impl Sees<'_> {
    fn loads(&self) -> usize {
        (self.drawer.loads.len() + self.own.is_some() as usize).min(crate::drawer::ROWS)
    }
}
/// How big the tools are with this tab open. `clips`: how high the clipboard is.
pub fn room(tab: Tab, s: &Sees, clips: (f32, f32)) -> (f32, f32) {
    let runs = &s.runs;
    match tab {
        Tab::Clips => clips,
        Tab::Files => (560.0, HEAD + s.drawer.files.len().div_ceil(5).max(1) as f32 * TILE.1 + 52.0),
        Tab::Loads => (560.0, HEAD + 48.0 + if s.line { 28.0 } else { 0.0 } + s.loads().max(1) as f32 * 58.0 + 54.0),
        Tab::Loud => (560.0, HEAD + (1 + s.voices.len().min(APPS)) as f32 * 44.0 + 12.0),
        Tab::Time => (560.0, HEAD + 116.0 + s.dues.len().clamp(1, DUES) as f32 * 36.0),
        Tab::Film if runs.film.is_some() => (560.0, 108.0),
        Tab::Film => (560.0, 242.0),
    }
}
/// Quanta and the tabs. Gives where the rest begins.
pub fn head(p: &mut Page, tab: Tab, r: Rect) -> f32 {
    let g = p.g;
    let y = r.y + 10.0;
    let b = Rect::new(r.x + 14.0, y, 34.0, 34.0);
    let l = p.item(TALK, b, "Talk to Quanta", Kind::Button);
    p.light(b, 10.0, l);
    logo(g, b.mid().0, b.mid().1, 18.0);
    let mut x = b.x + b.w + 8.0;
    for t in TABS {
        let ((name, d), on) = (t.face(), t == tab);
        let w = if on { 49.0 + g.width(name, 13.0, 400).ceil() } else { 37.0 };
        let b = Rect::new(x, y, w, 34.0);
        let l = p.item(t.act(), b, name, Kind::Button);
        if on {
            g.pill(b, 10.0, (WHITE, 0.1))
        } else {
            p.light(b, 10.0, l)
        }
        let c = (mix(DIM, WHITE, if on { 1.0 } else { l }), 1.0);
        let left = if on { 10.0 } else { 9.0 };
        g.icon(d, x + left + 9.5, y + 17.0, 19.0, 1.5, c, false);
        if on {
            let b = Rect::new(x + 37.0, y, w - 37.0, 34.0);
            g.text(name, b, 13.0, 400, Align::Left, c)
        }
        x += w + 4.0
    }
    x
}
/// Everything but the clipboard, under the tabs. `text`: the reminder or the link you type. `hang`: you hold files over it. `bad`: why there is no reminder, or the line under the link.
pub fn page(p: &mut Page, tab: Tab, s: &Sees, (text, here, bad): (&Text, bool, &str), hang: bool, r: Rect) {
    let (g, runs, what) = (p.g, &s.runs, s.what);
    // At the right: what else runs.
    let film = runs.film.filter(|_| tab != Tab::Film);
    if let Some((t, dot)) = match (film, runs.focus) {
        (Some(f), _) => Some((film_words(f), Some(f.1))),
        (_, Some(f)) => Some((record::span(f.0), None)),
        _ => None,
    } {
        let w = wide(g, &t, 13.0);
        let fast = if tab == Tab::Loads && s.fast > 0 { 110.0 } else { 0.0 };
        let x = r.x + r.w - 24.0 - w - fast;
        g.text(&t, Rect::new(x, r.y, w + 4.0, HEAD), 13.0, 400, Align::Left, (SOFT, 1.0));
        if let Some(is) = dot {
            live(g, x - 14.0, r.y + HEAD / 2.0, is)
        }
    }
    if tab == Tab::Loads && s.fast > 0 {
        let t = speed(s.fast);
        let w = wide(g, &t, 13.0);
        let x = r.x + r.w - 24.0 - w;
        g.icon(ARROW, x - 11.0, r.y + HEAD / 2.0, 14.0, 1.9, (GREEN, 1.0), false);
        g.text(&t, Rect::new(x, r.y, w + 4.0, HEAD), 13.0, 400, Align::Left, (INK, 1.0))
    }
    let top = Rect::new(r.x + 24.0, r.y + HEAD + 2.0, r.w - 48.0, 34.0);
    match tab {
        Tab::Clips => {}
        Tab::Files => shelf(p, s, hang, r),
        Tab::Loads => loads(p, s, (text, here, bad), hang, r),
        Tab::Loud => loud(p, s, r),
        Tab::Time => {
            let on = runs.focus.map(|f| f.1);
            let all = [10, 25, 45, 60].map(|m| (Act::Do(MINUTES, m), format!("{m} min"), on == Some(m as u64)));
            let x = chips(p, top, "Focus", &all);
            if on.is_some() {
                p.button(REST, Rect::new(x + 6.0, top.y, 64.0, 34.0), "Stop", false)
            }
            dues(p, s.dues, (text, here, bad), Rect::new(top.x, top.y + 44.0, top.w, r.h - HEAD - 60.0))
        }
        Tab::Film => match runs.film {
            Some(f) => films(p, f, top),
            None => {
                let all = ["Area", "Window", "Whole screen"];
                let mut n = 0;
                let all = all.map(|t| {
                    n += 1;
                    (Act::Do(WHAT, n - 1), t.to_string(), what == n - 1)
                });
                chips(p, top, "What to film", &all);
                let mut y = top.y + 44.0;
                for (a, name, on) in [(SOUND, "Laptop sound", runs.sound), (MIC, "Microphone", runs.mic)] {
                    let b = Rect::new(top.x, y, 200.0, 42.0);
                    g.text(name, b, 13.5, 400, Align::Left, (SOFT, 1.0));
                    p.switch(a, top.x + top.w - 44.0, y + 8.0, name, on, GREEN);
                    y += 42.0
                }
                let t = "Films go to your Videos folder, in Captures.";
                g.text(t, Rect::new(top.x, y + 10.0, 330.0, 36.0), 12.5, 400, Align::Left, (DIM, 1.0));
                let b = Rect::new(top.x + top.w - 134.0, y + 10.0, 134.0, 36.0);
                p.button(GO, b, "Start recording", true)
            }
        },
    }
}
/// An X or a tick at the end of a row, or on a tile.
fn small(p: &mut Page, a: Act, b: Rect, name: &str, icon: &str) {
    let l = p.item(a, b, name, Kind::Button);
    p.light(b, 9.0, l * 1.4);
    let (x, y) = b.mid();
    p.g.icon(icon, x, y, 15.0, 1.6, (mix(REST_INK, WHITE, l), 1.0), false)
}
const REST_INK: u32 = crate::gfx::REST;
fn shelf(p: &mut Page, s: &Sees, hang: bool, r: Rect) {
    let g = p.g;
    let all = &s.drawer.files;
    let (x, y) = (r.x + 24.0, r.y + HEAD);
    if all.is_empty() || hang {
        let b = Rect::new(x, y + 4.0, r.w - 48.0, r.h - HEAD - 52.0);
        g.dashes(b, 14.0, 1.5, (WHITE, if hang { 0.75 } else { 0.22 }));
        let t = match (hang, all.len() >= crate::drawer::MOST) {
            (true, true) => "The shelf is full",
            (true, _) => "Let go to put it here",
            _ => "Drag files here",
        };
        g.text(t, b, 14.0, 400, Align::Center, (if hang { WHITE } else { SOFT }, 1.0))
    } else {
        for (i, f) in all.iter().enumerate() {
            let b = Rect::new(x + (i % 5) as f32 * TILE.0, y + (i / 5) as f32 * TILE.1, TILE.0 - 6.0, TILE.1 - 6.0);
            let (name, gone) = (file_name(f), s.drawer.gone.contains(f));
            let act = Act::Do(FILE, i);
            let say = if gone { format!("{name}, not there any more") } else { format!("Open {name}, or drag it out") };
            let near = [&act, &Act::Do(OFF, i)].contains(&p.hover.as_ref().unwrap_or(&Act::No));
            let l = p.item(act, b, &say, Kind::Button);
            p.light(b, 12.0, if near { 1.0 } else { l });
            g.fade(if gone { 0.4 } else { 1.0 }, || {
                s.icons.draw(g, f, &name, Rect::new(b.mid().0 - 18.0, b.y + 12.0, 36.0, 36.0), 1.0);
                g.caption(&name, b.x + 5.0, b.y + 55.0, b.w - 10.0, (mix(SOFT, WHITE, l), 1.0))
            });
            if near {
                small(p, Act::Do(OFF, i), Rect::new(b.x + b.w - 27.0, b.y + 3.0, 24.0, 24.0), &format!("Take {name} off the shelf"), CROSS)
            }
        }
    }
    let b = Rect::new(x, r.y + r.h - 44.0, 400.0, 34.0);
    g.text("Your files stay where they are. Drag them out when you need them.", b, 12.5, 400, Align::Left, (DIM, 1.0));
    if !all.is_empty() {
        p.button(EMPTY, Rect::new(r.x + r.w - 98.0, b.y, 80.0, 34.0), "Clear", false)
    }
}
pub fn link_field(b: Rect) -> Rect {
    Rect::new(b.x + 40.0, b.y, b.w - 52.0, b.h)
}
fn loads(p: &mut Page, s: &Sees, (text, on, line): (&Text, bool, &str), hang: bool, r: Rect) {
    let g = p.g;
    let (x, w) = (r.x + 24.0, r.w - 48.0);
    // The link field.
    let b = Rect::new(r.x + 18.0, r.y + HEAD + 2.0, r.w - 138.0, 38.0);
    p.item(LINK, b, "Link to download", Kind::Text);
    g.pill(b, 11.0, (0x1B1F20, 1.0));
    g.frame(b, 11.0, 1.0, (WHITE, if hang { 0.75 } else if on { 0.4 } else { 0.16 }));
    g.icon(LINKED, b.x + 20.0, b.y + 19.0, 16.0, 1.4, (DIM, 1.0), false);
    let t = link_field(b);
    if hang {
        g.text("Let go to put the link here", t, 13.5, 400, Align::Left, (SOFT, 1.0))
    } else {
        if text.s.is_empty() {
            g.text("Paste a link or drop it here", t, 13.5, 400, Align::Left, (REST_INK, 1.0))
        }
        text.paint(g, t, 13.5, 400, on, GREEN)
    }
    p.button(LINK_GO, Rect::new(b.x + b.w + 8.0, b.y, 94.0, 38.0), "Download", !text.s.is_empty());
    let mut y = r.y + HEAD + 48.0;
    if s.line {
        g.text(line, Rect::new(x, y, w, 20.0), 12.5, 400, Align::Left, (DIM, 1.0));
        y += 28.0
    }
    let off = s.own.as_ref().map_or("", |o| o.off);
    let mut row = |p: &mut Page, name: &str, note: &str, part: Option<f32>, end: Option<(Act, &str)>, pause: Option<bool>| {
        g.icon(crate::load::ICON, x + 10.0, y + 28.0, 19.0, 1.5, (DIM, 1.0), false);
        let t = w - 40.0 - if end.is_some() { 80.0 } else { 0.0 };
        if let Some(on) = pause {
            let (d, say) = if on { ("M7 5l8 5-8 5z", "Go on with this download") } else { ("M7.5 5v10M12.5 5v10", "Pause this download") };
            small(p, PAUSE_LOAD, Rect::new(x + w - 66.0, y + 12.0, 32.0, 32.0), say, d)
        }
        g.text(name, Rect::new(x + 34.0, y + 6.0, t, 22.0), 13.5, 500, Align::Left, (INK, 1.0));
        g.text(note, Rect::new(x + 34.0, y + 26.0, t, 20.0), 12.5, 400, Align::Left, (DIM, 1.0));
        if let Some(k) = part {
            let b = Rect::new(x + 34.0, y + 49.0, t, 3.0);
            g.pill(b, 1.5, (WHITE, 0.2));
            g.pill(Rect::new(b.x, b.y, (b.w * k).max(3.0), 3.0), 1.5, (GREEN, 1.0))
        }
        match end {
            Some((a, "")) => small(p, a, Rect::new(x + w - 32.0, y + 12.0, 32.0, 32.0), off, CROSS),
            Some((a, t)) => p.button(a, Rect::new(x + w - 64.0, y + 11.0, 64.0, 34.0), t, false),
            None => {}
        }
        y += 58.0
    };
    if let Some(o) = &s.own {
        row(p, &o.name, &o.note, o.part, Some((STOP_LOAD, "")), o.pause)
    }
    let now = crate::clips::now();
    for (i, l) in s.drawer.loads.iter().take(s.loads() - s.own.is_some() as usize).enumerate() {
        if l.part {
            row(p, &l.name, &format!("{} so far, from your browser", weigh(l.size)), None, None, None)
        } else {
            let size = if l.size > 0 { format!(", {}", weigh(l.size)) } else { String::new() };
            let when = remind::say(l.when, now);
            let note = match when.strip_prefix("Yesterday") {
                Some(t) => format!("Done yesterday at{t}{size}"),
                None => format!("Done at {when}{size}"),
            };
            row(p, &l.name, &note, None, Some((Act::Do(LOAD, i), "Open")), None)
        }
    }
    if s.loads() == 0 {
        let t = "Nothing was downloaded today. New downloads show up by themselves.";
        g.text(t, Rect::new(x, y, w, 50.0), 13.5, 400, Align::Left, (DIM, 1.0))
    }
    let y = r.y + r.h - 48.0;
    p.button(PLACE, Rect::new(r.x + r.w - 124.0, y, 106.0, 34.0), "Open folder", false);
    if s.drawer.loads.iter().any(|l| !l.part) {
        p.button(CLEAR, Rect::new(r.x + r.w - 220.0, y, 88.0, 34.0), "Clear list", false)
    }
}
fn loud(p: &mut Page, s: &Sees, r: Rect) {
    let g = p.g;
    let (x, w, mut y) = (r.x + 24.0, r.w - 48.0, r.y + HEAD);
    let mut row = |p: &mut Page, i: usize, act: Act, name: &str, v: u8, off: bool, file: Option<&str>| {
        if let Some(f) = file.filter(|f| !f.is_empty()) {
            s.icons.draw(g, f, name, Rect::new(x, y + 11.0, 22.0, 22.0), 1.0)
        } else {
            g.icon(horn(100), x + 11.0, y + 22.0, 20.0, 1.5, (SOFT, 1.0), false)
        }
        g.text(name, Rect::new(x + 34.0, y, 150.0, 44.0), 13.5, 400, Align::Left, (SOFT, 1.0));
        let v = if off { 0 } else { v };
        p.slider(act, Rect::new(x + 196.0, y + 2.0, w - 290.0, 40.0), name, v, GREEN);
        g.text(&format!("{v}%"), Rect::new(x + w - 86.0, y, 44.0, 44.0), 13.0, 400, Align::Right, (DIM, 1.0));
        let say = if v == 0 { format!("Sound on for {name}") } else { format!("Mute {name}") };
        small(p, Act::Do(HUSH, i), Rect::new(x + w - 32.0, y + 6.0, 32.0, 32.0), &say, horn(v));
        y += 44.0
    };
    match s.vol {
        Some(v) => row(p, 0, Act::Volume, "Laptop", v, false, None),
        None => g.text("No speaker is connected.", Rect::new(x, r.y + HEAD, w, 44.0), 13.5, 400, Align::Left, (DIM, 1.0)),
    }
    for (i, v) in s.voices.iter().take(APPS).enumerate() {
        row(p, i + 1, Act::Loud(i), &v.name, v.v, v.mute, Some(&v.file))
    }
}
fn dues(p: &mut Page, all: &[Due], (text, on, bad): (&Text, bool, &str), r: Rect) {
    let g = p.g;
    g.fill(Rect::new(r.x, r.y, r.w, 1.0), (WHITE, 0.1));
    let (mut y, now) = (r.y + 6.0, crate::clips::now());
    if all.is_empty() {
        let t = "No reminders. Type one, or say \"Remind me at 5 to call home\".";
        g.text(t, Rect::new(r.x, y, r.w, 36.0), 13.0, 400, Align::Left, (DIM, 1.0));
        y += 36.0
    }
    for (i, d) in all.iter().take(DUES).enumerate() {
        let when = remind::say(d.at, now);
        let more = if i + 1 == DUES && all.len() > DUES { format!(", {} more", all.len() - DUES) } else { String::new() };
        let w = g.width(&when, 13.0, 400) + 4.0;
        let end = r.x + r.w - 40.0;
        g.text(&when, Rect::new(end - w, y, w, 36.0), 13.0, 400, Align::Right, (DIM, 1.0));
        g.text(&format!("{}{more}", d.text), Rect::new(r.x, y, end - w - 14.0 - r.x, 36.0), 13.5, 400, Align::Left, (INK, 1.0));
        small(p, Act::Do(DONE, i), Rect::new(r.x + r.w - 32.0, y + 2.0, 32.0, 32.0), &format!("Done: {}", d.text), TICK);
        y += 36.0
    }
    let b = Rect::new(r.x, y + 6.0, r.w - 80.0, 38.0);
    p.item(FIELD, b, "New reminder", Kind::Text);
    g.pill(b, 11.0, (0x1B1F20, 1.0));
    g.frame(b, 11.0, 1.0, (WHITE, if on { 0.4 } else { 0.16 }));
    let t = field(b);
    if text.s.is_empty() {
        g.text("Call home at 17:30", t, 13.5, 400, Align::Left, (REST_INK, 1.0))
    }
    text.paint(g, t, 13.5, 400, on, GREEN);
    if !bad.is_empty() {
        let w = g.width(bad, 12.5, 400) + 12.0;
        let b = Rect::new(b.x + b.w - w - 10.0, b.y + 4.0, w + 6.0, 30.0);
        g.pill(b, 8.0, (0x262B2D, 1.0));
        g.text(bad, b, 12.5, 400, Align::Center, (SOFT, 1.0))
    }
    p.button(ADD, Rect::new(r.x + r.w - 72.0, b.y + 1.0, 72.0, 36.0), "Add", !text.s.is_empty())
}
pub fn field(b: Rect) -> Rect {
    Rect::new(b.x + 13.0, b.y, b.w - 26.0, b.h)
}
fn films(p: &mut Page, f: (u64, record::Is), r: Rect) {
    use record::Is;
    let g = p.g;
    live(g, r.x + 4.0, r.mid().1, f.1);
    let t = film_words(f);
    let w = wide(g, &t, 24.0);
    g.text(&t, Rect::new(r.x + 18.0, r.y, w + 6.0, r.h), 24.0, 300, Align::Left, (INK, 1.0));
    let x = r.x + 18.0 + w + 20.0;
    if let Is::Rolling | Is::Resting = f.1 {
        let name = if f.1 == Is::Resting { "Go on" } else { "Pause" };
        p.button(record::PAUSE, Rect::new(x, r.y, 76.0, 34.0), name, false);
        p.button(record::STOP, Rect::new(x + 84.0, r.y, 68.0, 34.0), "Stop", true)
    }
}
/// A name and things to choose from. Gives where they end.
fn chips(p: &mut Page, r: Rect, name: &str, all: &[(Act, String, bool)]) -> f32 {
    let g = p.g;
    let w = g.width(name, 13.5, 400).ceil();
    g.text(name, Rect::new(r.x, r.y, w + 4.0, r.h), 13.5, 400, Align::Left, (SOFT, 1.0));
    let mut x = r.x + w + 16.0;
    for (a, t, on) in all {
        let w = g.width(t, 13.0, 400).ceil() + 24.0;
        let b = Rect::new(x, r.y, w, r.h);
        let l = p.item(a.clone(), b, t, Kind::Button);
        let (bg, ink) = if *on {
            (INK, 0x08090A)
        } else {
            (mix(0x1C2021, 0x262B2D, l), mix(SOFT, WHITE, l))
        };
        g.pill(b, 10.0, (bg, 1.0));
        g.text(t, b, 13.0, 400, Align::Center, (ink, 1.0));
        x += w + 8.0
    }
    x
}

/// How far something came since then, in its first 150 milliseconds.
pub fn fades(since: Instant, still: bool) -> f32 {
    if still {
        return 1.0;
    }
    (since.elapsed().as_secs_f32() / 0.15).min(1.0)
}
/// Whole seconds until the end: it says 0:01 until the last one is over.
pub fn left(end: Instant) -> Option<u64> {
    let d = end.checked_duration_since(Instant::now())?;
    Some(d.as_millis().div_ceil(1000) as u64).filter(|s| *s > 0)
}
/// When the seconds that are left change.
pub fn turns(end: Instant) -> Instant {
    let d = end.saturating_duration_since(Instant::now());
    Instant::now() + Duration::from_millis(d.as_millis() as u64 % 1000 + 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_the_buttons_mean() {
        for t in TABS {
            assert_eq!(meaning(&t.act()), Some(Press::Tab(t)))
        }
        assert_eq!(meaning(&TALK), Some(Press::Talk));
        assert_eq!(meaning(&Act::Do(TOOLS, 99)), None);
        assert_eq!((meaning(&FIELD), meaning(&EMPTY)), (Some(Press::Field), Some(Press::Empty)));
        assert_eq!(meaning(&REST), Some(Press::Focus(0)));
        assert_eq!(meaning(&Act::Do(MINUTES, 25)), Some(Press::Focus(25)));
        assert_eq!(meaning(&Act::Do(WHAT, 2)), Some(Press::What(2)));
        // Quanta's own buttons, and those of the film, are none of these.
        assert_eq!((meaning(&crate::assist::YES), meaning(&record::STOP)), (None, None))
    }
    #[test]
    fn glides() {
        let mut g = Glide::at((92.0, 30.0));
        assert!(!g.moving() && g.now() == (92.0, 30.0));
        g.to((560.0, 108.0), 60_000.0);
        assert!(g.moving() && g.now().0 < 100.0 && g.most() == (560.0, 108.0));
        // Where it is now is where it turns round.
        g.to((92.0, 30.0), 0.0);
        assert!(!g.moving() && g.now() == (92.0, 30.0) && g.most() == (92.0, 30.0))
    }
    #[test]
    fn words_of_the_pill() {
        let mut r = Runs { focus: Some((1475, 25)), ..Default::default() };
        assert_eq!(r.words(), [("24:35".into(), Sign::None)]);
        r.film = Some((7, record::Is::Rolling));
        assert_eq!(r.words(), [("0:07".into(), Sign::Film), ("24:35".into(), Sign::None)]);
        r.load = Some(Dl::Fast(25_794_560, Some(420)));
        assert_eq!(r.words()[0], ("24.6 MB/s".into(), Sign::Arrow));
        r.load = Some(Dl::Done);
        assert_eq!(r.words()[0], ("Downloaded".into(), Sign::Tick));
        r.load = None;
        assert!(r.any() && !Runs::default().any());
        assert_eq!(film_words((7, record::Is::Ending)), "Saving")
    }
    #[test]
    fn seconds_left() {
        let now = Instant::now();
        assert_eq!(left(now + Duration::from_millis(59_500)), Some(60));
        assert_eq!(left(now), None);
        let t = turns(now + Duration::from_millis(59_500)) - now;
        assert!((400..560).contains(&t.as_millis()), "{t:?}")
    }
}
