//! Start: pinned apps, all apps, and search. What it shows and where; what a choice does is in desk.rs.
use crate::{
    apps::Apps,
    bits::*,
    get::What,
    find::{self, APP, CAPS, FILE, HEADS, Hit, Query, REST as SYS, SET, TEXT},
    gfx::*,
    pins::{self, To},
    quick::GEAR,
    ui::*,
};
use std::{sync::mpsc::Receiver, time::Instant};
use windows::Win32::{Graphics::Direct2D::ID2D1Bitmap, UI::Input::KeyboardAndMouse::*};

pub const WIDE: f32 = 600.0;
/// Quanta's own things, that stand among your apps.
pub const OWN_SETTINGS: &str = "quanta:settings";
pub const OWN_CLIPS: &str = "quanta:clipboard";
pub const OWN_PROMPTER: &str = "quanta:prompter";
pub const OWN_TASKS: &str = "quanta:tasks";
pub const OWN_POINTER: &str = "quanta:pointer";
pub const OWN_CONVERTER: &str = "quanta:converter";
pub const OWN_DOWNLOAD: &str = "quanta:download";
pub const OWN_VOICE: &str = "quanta:voice";
pub const OWN: [(&str, &str); 8] = [
    (OWN_SETTINGS, "Quanta settings"),
    (OWN_CLIPS, "Clipboard"),
    (OWN_PROMPTER, "Teleprompter"),
    (OWN_TASKS, "Task manager"),
    (OWN_POINTER, "Pointer"),
    (OWN_CONVERTER, "Converter"),
    (OWN_DOWNLOAD, crate::load::NAME),
    (OWN_VOICE, crate::tune::TITLE),
];
pub fn own(id: &str) -> bool {
    id.starts_with("quanta:")
}
/// Their icon, with the green dot of the logo.
pub fn own_icon(g: &Gfx, id: &str, x: f32, y: f32, size: f32, c: u32, dot: u32) {
    let (d, dx, dy) = match id {
        OWN_CLIPS => (
            "M7.2 3.9H6.8A2.8 2.8 0 0 0 4 6.7v7.7a2.8 2.8 0 0 0 2.8 2.8h6.4a2.8 2.8 0 0 0 2.8-2.8V6.7a2.8 2.8 0 0 0-2.8-2.8h-.4M8.6 2.4h2.8a1.4 1.4 0 0 1 1.4 1.4v.2a1.4 1.4 0 0 1-1.4 1.4H8.6a1.4 1.4 0 0 1-1.4-1.4v-.2a1.4 1.4 0 0 1 1.4-1.4zM10.4 9.6h2.6M7.1 13.1h5.9",
            7.5,
            9.6,
        ),
        OWN_PROMPTER => (
            "M5.6 6h8.8a2.8 2.8 0 0 1 2.8 2.8v4.8a2.8 2.8 0 0 1-2.8 2.8H5.6a2.8 2.8 0 0 1-2.8-2.8V8.8A2.8 2.8 0 0 1 5.6 6zM6 9.8h8M6 12.8h5",
            10.0,
            2.9,
        ),
        OWN_TASKS => (
            "M7 2.8h6a4.2 4.2 0 0 1 4.2 4.2v6a4.2 4.2 0 0 1-4.2 4.2H7A4.2 4.2 0 0 1 2.8 13V7A4.2 4.2 0 0 1 7 2.8zM6 13.2l2.4-3.1 2.3 1.8 1.6-2.2",
            13.9,
            7.0,
        ),
        OWN_POINTER => ("M3.4 3l13 5.2-5.7 2.3-2.3 5.7z", 15.0, 15.2),
        OWN_CONVERTER => (
            "M3.8 6.6h12.8M13.2 3.2l3.4 3.4-3.4 3.4M12.4 13.4h-9M6.8 10l-3.4 3.4 3.4 3.4",
            16.1,
            13.4,
        ),
        OWN_DOWNLOAD => (crate::load::ICON, 15.6, 5.2),
        OWN_VOICE => ("M3.6 8.4v3.2M6.8 5.6v8.8M10 3.4v13.2M13.2 6.6v6.8M16.4 8.8v2.4", 16.4, 5.4),
        _ => (GEAR, 10.0, 10.0),
    };
    let k = size / 20.0;
    g.icon(d, x, y, size, 1.4, (c, 1.0), false);
    g.dot(
        x + (dx - 10.0) * k,
        y + (dy - 10.0) * k,
        1.3 * k,
        (dot, 1.0),
    )
}
const HEAD: f32 = 72.0;
const FOOT: f32 = 57.0;

/// What a menu row or a press asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open(String),
    Convert(Vec<String>),
    Admin(String),
    Pin(String),
    Strip(String),
    Show(String),
    Uninstall(String),
    Copy(String),
    SignOut,
    Lock,
    Sleep,
    Restart,
    Off,
    Hibernate,
    Switch,
    Update,
    /// The answer of a sum.
    Take(String),
    /// The address of a video or a post, to download.
    Load(String),
    /// Asks the internet, in your browser.
    Web(String),
    Forget,
    NoRecent,
    /// A group with only this app in it.
    Group(String),
    Into(String, usize),
    /// Out of its group, back among the pinned apps.
    Out(String),
    Step(String, bool),
}
/// Groups of pinned apps, for Act::Do: which line of the list.
const GROUP: u8 = 50;
/// 0: out of a group, 1: clear the recent files.
const HERE: u8 = 51;
/// Something from "Pinned" in your hand.
struct Hold {
    line: String,
    from: (f32, f32),
    at: (f32, f32),
    live: bool,
    to: Option<To>,
}
/// What Start needs to know from the desktop.
pub struct Kit<'a> {
    pub shelf: &'a Shelf,
    pub apps: &'a [Entry],
    pub pins: &'a [String],
    pub strip: &'a Apps,
}
impl Kit<'_> {
    fn entry(&self, id: &str) -> Option<&Entry> {
        self.apps.iter().find(|a| a.id == id)
    }
    fn running(&self, id: &str) -> bool {
        self.entry(id).is_some_and(|e| self.strip.running(&e.key))
    }
}
/// Well-known apps that are pinned at first, when they are there. After that the list is yours.
pub fn first_pins(apps: &[Entry]) -> Vec<String> {
    [
        "clipboard",
        "teleprompter",
        "settings",
        "file explorer",
        "word",
        "excel",
        "powerpoint",
        "android studio",
        "unity hub",
        "docker desktop",
        "notion",
        "whatsapp",
        "telegram desktop",
        "terminal",
        "mysql workbench",
        "cursor",
        "notepad",
        "photos",
        "camera",
        "calculator",
        "quanta settings",
    ]
    .iter()
    .filter_map(|n| {
        apps.iter()
            .find(|a| {
                a.low
                    .strip_prefix(n)
                    .is_some_and(|r| r.is_empty() || r.starts_with(' '))
            })
            .map(|a| a.id.clone())
    })
    .collect()
}

pub struct Start {
    pub text: Text,
    sel: Option<Act>,
    all: Option<u8>,
    jump: bool,
    pub menu: Option<Menu<Do>>,
    pub note: Option<Note>,
    pub picked: Picked,
    pub list: List,
    hits: [Vec<Hit>; 5],
    counts: [usize; 5],
    /// Counts what you typed, so late answers can be told apart.
    pub turn: u32,
    waiting: bool,
    early: bool,
    letters: Vec<(char, f32, Act)>,
    /// The group you look into, and its name while you type it.
    group: Option<usize>,
    naming: Option<Text>,
    hold: Option<Hold>,
    recent: Vec<(String, String)>,
    asked: Option<Receiver<Vec<(String, String)>>>,
    sum: Option<String>,
    link: Option<What>,
    /// Your name in Windows and your picture there, read when they are first drawn.
    me: Option<(String, Option<ID2D1Bitmap>)>,
    /// The new list of pinned apps, for desk.rs to keep.
    pub pins: Option<Vec<String>>,
}
enum Row {
    Load(What),
    Sum(String),
    Web,
    Head(u8, String),
    Hit(u8, usize, f32),
}
fn letter(name: &str) -> char {
    name.chars()
        .next()
        .map(|c| c.to_ascii_uppercase())
        .filter(char::is_ascii_uppercase)
        .unwrap_or('#')
}
fn go(kind: &str, id: &str) -> Act {
    Act::Go(format!("{kind}|{id}"))
}
/// Only files and documents can be selected, not apps and settings.
fn file(a: &Act) -> Option<&str> {
    let Act::Go(k) = a else { return None };
    let kind = k.split_once('|')?.0;
    let mut files = [FILE, SYS, TEXT].iter();
    files.any(|i| HEADS[*i as usize] == kind).then_some(k)
}

impl Start {
    pub fn new(turn: u32, asked: Option<Receiver<Vec<(String, String)>>>) -> Start {
        Start {
            group: None,
            naming: None,
            hold: None,
            recent: vec![],
            asked,
            sum: None,
            link: None,
            me: None,
            pins: None,
            text: Text::empty(200),
            sel: None,
            all: None,
            jump: false,
            menu: None,
            note: None,
            picked: Picked::default(),
            list: List::default(),
            hits: Default::default(),
            counts: [0; 5],
            turn,
            waiting: false,
            early: false,
            letters: vec![],
        }
    }
    pub fn searching(&self) -> bool {
        !self.text.s.trim().is_empty()
    }
    pub fn moving(&self) -> bool {
        self.menu.as_ref().is_some_and(Menu::moving)
    }
    /// The words changed: apps and settings answer at once, the rest comes a moment later.
    pub fn typed(&mut self, apps: &[Entry]) {
        self.turn += 1;
        self.sel = None;
        self.all = None;
        self.jump = false;
        self.menu = None;
        self.note = None;
        self.picked.clear();
        self.list.scroll = 0.0;
        self.group = None;
        self.hold = None;
        self.sum = crate::sum::sum(&self.text.s);
        self.link = What::find(&self.text.s);
        let q = Query::new(&self.text.s);
        let mut v: Vec<Hit> = apps
            .iter()
            .filter_map(|a| {
                let n = find::score_known(&a.low, find::also(&a.low), &q);
                (n > 0).then(|| Hit {
                    kind: APP,
                    id: a.id.clone(),
                    name: a.name.clone(),
                    // Windows has a Task Manager too. Quanta's own comes first.
                    score: n + 5 + own(&a.id) as i32,
                    ..Default::default()
                })
            })
            .collect();
        find::order(&mut v);
        self.counts[APP as usize] = v.len();
        self.hits[APP as usize] = v;
        self.hits[SET as usize] = find::settings(&q);
        self.counts[SET as usize] = self.hits[SET as usize].len();
        // What was found before stays until the new answer is there, as far as it still fits.
        for k in [FILE, SYS] {
            let v = &mut self.hits[k as usize];
            v.retain(|h| find::score(&find::fold(&h.name), &q) > 0);
            self.counts[k as usize] = v.len()
        }
        self.hits[TEXT as usize].clear();
        self.counts[TEXT as usize] = 0;
        self.waiting = q.len() > 1
    }
    pub fn found_files(&mut self, turn: u32, f: crate::names::Found) {
        if turn == self.turn {
            self.hits[FILE as usize] = f.own;
            self.hits[SYS as usize] = f.rest;
            self.counts[FILE as usize] = f.counts[0];
            self.counts[SYS as usize] = f.counts[1];
            self.early = f.early;
            self.waiting = false
        }
    }
    pub fn found_text(&mut self, turn: u32, v: Vec<Hit>) {
        if turn == self.turn {
            self.counts[TEXT as usize] = v.len();
            self.hits[TEXT as usize] = v
        }
    }
    fn whole_setting(&self) -> bool {
        let q = find::fold(self.text.s.trim());
        (self.hits[SET as usize].first())
            .is_some_and(|h| find::whole_word(&find::fold(&h.name), &q))
    }
    fn best(&self) -> Option<(u8, usize)> {
        (0..5u8)
            .filter_map(|k| Some((k, self.hits[k as usize].first()?.score)))
            .fold(None, |a: Option<(u8, i32)>, b| match a {
                Some(a) if a.1 >= b.1 => Some(a),
                _ => Some(b),
            })
            // Enter must not run a script file that happens to be called what you typed, while an app fits too.
            // The same for a part of Windows, when you typed a whole word of its name.
            .map(|x| match x.0 {
                FILE | SYS | TEXT if !self.hits[APP as usize].is_empty() => (APP, 0),
                FILE | SYS | TEXT if self.whole_setting() => (SET, 0),
                k => (k, 0),
            })
    }
    /// The recent files came.
    pub fn heard(&mut self) {
        if let Some(v) = self.asked.as_ref().and_then(|r| r.try_recv().ok()) {
            self.recent = v
        }
    }
    pub fn forget(&mut self) {
        self.recent.clear()
    }
    /// A menu or a name has the keyboard.
    pub fn busy(&self) -> bool {
        self.menu.is_some() || self.naming.is_some()
    }
    pub fn char(&mut self, c: char, kit: &Kit) {
        if self.menu.is_some() {
        } else if let Some(n) = &mut self.naming {
            n.put(&c.to_string())
        } else {
            self.text.put(&c.to_string());
            self.typed(kit.apps)
        }
    }
    /// The name you typed stays.
    pub fn keep_name(&mut self, kit: &Kit) {
        if let (Some(n), Some(i)) = (self.naming.take(), self.group) {
            let mut v = kit.pins.to_vec();
            if let Some((_, all)) = kit.pins.get(i).and_then(|l| pins::group(l)) {
                v[i] = pins::write(&n.s, &all);
                self.pins = Some(v)
            }
        }
    }
    /// A new group: you look into it, and type its name.
    fn begin(&mut self, new: Vec<String>, app: &str) {
        let at = new
            .iter()
            .position(|l| pins::group(l).is_some_and(|g| g.1.contains(&app)));
        if let Some(i) = at.filter(|i| new[*i].starts_with(&format!(">{}\t", pins::NEW))) {
            self.group = Some(i);
            let mut t = Text::new(pins::NEW, 40);
            t.key(VK_A, true);
            self.naming = Some(t);
            self.sel = None
        }
        self.list.scroll = 0.0;
        self.pins = Some(new)
    }
    fn change(&mut self, d: &Do, kit: &Kit) -> bool {
        let p = kit.pins;
        let new = match d {
            Do::Group(id) => {
                let mut v = pins::without(p, id);
                v.push(pins::write(pins::NEW, &[id]));
                self.begin(v, id);
                return true;
            }
            Do::Into(id, i) => pins::put(p, id, To::Onto(*i)),
            Do::Out(id) => pins::put(p, id, To::At(p.len())),
            Do::Step(l, on) => {
                let Some(i) = p.iter().position(|x| x == l) else {
                    return true;
                };
                pins::put(p, l, To::At(if *on { i + 2 } else { i.saturating_sub(1) }))
            }
            _ => return false,
        };
        // The group may be gone, or stand at another place now.
        self.group = None;
        self.pins = Some(new);
        true
    }

    // ---- Dragging the pinned apps
    pub fn grab(&mut self, a: &Act, x: f32, y: f32, kit: &Kit) {
        let line = match a {
            Act::Go(k) => k.strip_prefix("pin|").map(String::from),
            Act::Do(GROUP, i) => kit.pins.get(*i).cloned(),
            _ => None,
        };
        self.hold = line
            .filter(|_| self.group.is_none() && !self.searching())
            .map(|line| Hold {
                line,
                from: (x, y),
                at: (x, y),
                live: false,
                to: None,
            })
    }
    fn place(&self, line: &str, x: f32, y: f32, kit: &Kit) -> Option<To> {
        let v = self.list.view;
        for (a, r) in &self.list.spots {
            let i = match a {
                Act::Go(k) => {
                    let Some(id) = k.strip_prefix("pin|") else {
                        continue;
                    };
                    kit.pins.iter().position(|l| l == id)?
                }
                Act::Do(GROUP, i) => *i,
                _ => continue,
            };
            let r = Rect::new(v.x + r.x, v.y + r.y - self.list.scroll, r.w, r.h);
            if !r.has(x, y) {
                continue;
            }
            let part = (x - r.x) / r.w;
            // A group goes beside others, never into them.
            let side = if line.starts_with('>') { 0.5 } else { 0.27 };
            return Some(if kit.pins[i] == line || part < side {
                To::At(i)
            } else if part > 1.0 - side {
                To::At(i + 1)
            } else {
                To::Onto(i)
            });
        }
        None
    }
    /// True while something is in your hand.
    pub fn drag(&mut self, x: f32, y: f32, kit: &Kit) -> bool {
        let Some(mut h) = self.hold.take() else {
            return false;
        };
        h.at = (x, y);
        h.live |= (x - h.from.0).hypot(y - h.from.1) > 6.0;
        if h.live {
            h.to = self.place(&h.line, x, y, kit);
            self.menu = None;
            self.note = None
        }
        let live = h.live;
        self.hold = Some(h);
        live
    }
    /// Let go. True: it was a drag, not a press.
    pub fn drop(&mut self, kit: &Kit) -> bool {
        let Some(h) = self.hold.take().filter(|h| h.live) else {
            return false;
        };
        if let Some(to) = h.to {
            let new = pins::put(kit.pins, &h.line, to);
            if new.len() == kit.pins.len() || h.line.starts_with('>') {
                self.pins = Some(new)
            } else {
                self.begin(new, &h.line)
            }
        }
        true
    }
    fn rows(&self) -> Vec<Row> {
        let high = |k: u8| if k == TEXT { 56.0 } else { 40.0 };
        if let Some(k) = self.all {
            let mut v = vec![Row::Head(k, "Back to all results".into())];
            v.extend((0..self.hits[k as usize].len()).map(|i| Row::Hit(k, i, high(k))));
            return v;
        }
        let mut v: Vec<Row> = self.sum.clone().map(Row::Sum).into_iter().collect();
        v.extend(self.link.clone().map(Row::Load));
        let Some(best) = self.best() else {
            // While the files are still searched, Enter must not go to the internet.
            if !self.waiting {
                v.push(Row::Web)
            }
            return v;
        };
        v.push(Row::Hit(best.0, best.1, 76.0));
        for k in [APP, SET, FILE, TEXT, SYS] {
            let from = (best.0 == k) as usize;
            let n = self.hits[k as usize].len() - from;
            if n == 0 {
                continue;
            }
            let (cap, all) = (CAPS[k as usize], self.counts[k as usize]);
            v.push(Row::Head(
                k,
                if n <= cap {
                    String::new()
                } else if all > self.hits[k as usize].len() {
                    format!("Show the best {}", self.hits[k as usize].len())
                } else {
                    format!("Show all {all}")
                },
            ));
            v.extend((from..from + n.min(cap)).map(|i| Row::Hit(k, i, high(k))))
        }
        v.push(Row::Web);
        v
    }
    fn act_of(&self, k: u8, i: usize) -> Act {
        go(HEADS[k as usize], &self.hits[k as usize][i].id)
    }
    pub fn scroll(&mut self, by: f32) {
        if self.menu.is_none() && !self.jump {
            self.list.move_by(by)
        }
    }
    /// The file you point at, while no menu covers it.
    pub fn file(&self) -> Option<String> {
        let a = self.cur().filter(|_| self.menu.is_none() && !self.jump)?;
        Some(file(&a)?.split_once('|')?.1.to_string())
    }
    /// The thing Enter would open.
    pub fn cur(&self) -> Option<Act> {
        let there = |a: &Act| self.list.spots.iter().any(|s| s.0 == *a);
        self.sel.clone().filter(there).or_else(|| {
            if self.searching() {
                self.list.spots.first().map(|s| s.0.clone())
            } else {
                None
            }
        })
    }
    /// A click with Ctrl or Shift held, or the same with keys. False: this cannot be selected.
    pub fn choose(&mut self, a: &Act, with: (bool, bool)) -> bool {
        let Some(k) = file(a) else { return false };
        let all: Vec<&str> = self.list.spots.iter().filter_map(|s| file(&s.0)).collect();
        self.picked.pick(k, with, &all);
        self.sel = Some(a.clone());
        self.note = None;
        true
    }
    /// The mouse moved onto something, or away.
    pub fn point(&mut self, a: Option<&Act>) {
        if self.menu.is_some() {
            if let (Some(m), Some(Act::Choice(i))) = (&mut self.menu, a) {
                m.at = Some(*i)
            }
            return;
        }
        match a {
            Some(Act::Go(_) | Act::Do(GROUP, _)) => self.sel = a.cloned(),
            None if !self.searching() => self.sel = None,
            _ => {}
        }
    }

    // ---- Keys and presses
    /// Esc: one step back. False: nothing left to go back from.
    pub fn back(&mut self, apps: &[Entry]) -> bool {
        if self.menu.take().is_some() {
        } else if self.hold.take_if(|h| h.live).is_some() || self.naming.take().is_some() {
        } else if let Some(i) = self.group.take() {
            self.sel = Some(Act::Do(GROUP, i));
            self.list.scroll = 0.0
        } else if !self.picked.ids.is_empty() {
            self.picked.clear()
        } else if self.jump || self.all.is_some() {
            self.jump = false;
            self.all = None;
            self.list.scroll = 0.0
        } else if !self.text.s.is_empty() {
            self.text = Text::empty(200);
            self.typed(apps)
        } else {
            return false;
        }
        true
    }
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, kit: &Kit, room: Rect) -> Option<Do> {
        if let Some(m) = &mut self.menu {
            match k {
                VK_DOWN => m.step(1),
                VK_UP => m.step(-1),
                VK_TAB => self.menu = None,
                VK_RETURN | VK_SPACE => {
                    if let Some(i) = m.at {
                        return self.act(&Act::Choice(i), None, kit, room);
                    }
                }
                _ => {}
            }
            return None;
        }
        if let Some(n) = &mut self.naming {
            match k {
                VK_RETURN | VK_TAB => self.keep_name(kit),
                _ => {
                    n.key(k, ctrl);
                }
            }
            return None;
        }
        if k == VK_F2 && self.group.is_some() {
            return self.act(&Act::Title, None, kit, room);
        }
        let side = |k| match k {
            VK_DOWN => Some((0.0, 1.0)),
            VK_UP => Some((0.0, -1.0)),
            VK_LEFT if self.text.s.is_empty() && self.sel.is_some() => Some((-1.0, 0.0)),
            VK_RIGHT if self.text.s.is_empty() && self.sel.is_some() => Some((1.0, 0.0)),
            _ => None,
        };
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        if let Some((x, y)) = side(k) {
            if self.jump {
                return None;
            }
            match self.list.nearest(self.cur().as_ref(), x, y) {
                Some(a) => {
                    self.list.reveal(&a);
                    if shift {
                        if let Some(from) = self.cur().filter(|_| self.picked.ids.is_empty()) {
                            self.choose(&from, (false, true));
                        }
                        self.choose(&a, (false, true));
                    }
                    self.sel = Some(a)
                }
                None if y < 0.0 => {
                    self.list.scroll = 0.0;
                    if !self.searching() {
                        self.sel = None
                    }
                }
                None => {}
            }
            return None;
        }
        match k {
            VK_RETURN if ctrl => {
                if let Some(a) = self.cur() {
                    self.choose(&a, (true, false));
                }
            }
            VK_RETURN => return self.cur().and_then(|a| self.act(&a, None, kit, room)),
            VK_APPS => self.menu_for(None, kit, room),
            VK_F10 if shift => self.menu_for(None, kit, room),
            _ => {
                let was = self.text.s.clone();
                self.text.key(k, ctrl);
                if self.text.s != was {
                    self.typed(kit.apps)
                }
            }
        }
        None
    }
    /// Opens the menu of what is lit, at the mouse or beside the thing.
    pub fn menu_for(&mut self, at: Option<(f32, f32)>, kit: &Kit, room: Rect) {
        let Some(a) = self.cur() else { return };
        let Some((_, r)) = self.list.spots.iter().find(|s| s.0 == a) else {
            return;
        };
        let v = self.list.view;
        let (x, y) = at.map_or(
            (v.x + r.x + 40.0, v.y + r.y - self.list.scroll + r.h / 2.0),
            |(x, y)| (x + 2.0, y + 2.0),
        );
        if !file(&a).is_some_and(|k| self.picked.has(k)) {
            self.picked.clear()
        }
        let (rows, line) = self.choices(&a, kit);
        let mut m = Menu::new(a, rows, line, x, y, false, room);
        if at.is_none() {
            m.at = Some(0)
        }
        self.note = None;
        self.menu = Some(m)
    }
    fn choices(&self, a: &Act, kit: &Kit) -> (Vec<(String, Do)>, bool) {
        if let Act::Do(GROUP, i) = a {
            let Some(l) = kit.pins.get(*i) else {
                return (vec![], false);
            };
            let v = [("Move forward", false), ("Move back", true)];
            let v = v
                .into_iter()
                .map(|(n, d)| (n.to_string(), Do::Step(l.clone(), d)));
            return (v.collect(), false);
        }
        let Act::Go(k) = a else {
            return (vec![], false);
        };
        let (kind, id) = k.split_once('|').unwrap_or(("", k));
        if self.picked.ids.len() > 1 && self.picked.fits {
            let all = Do::Convert(self.picked.ids.clone());
            return (vec![("Convert together".into(), all)], false);
        }
        let id = id.to_string();
        match kind {
            "sum" => return (vec![("Copy".into(), Do::Take(id))], false),
            "web" => return (vec![("Search the web".into(), Do::Web(id))], false),
            "load" => return (vec![("Download".into(), Do::Load(id))], false),
            _ => {}
        }
        let mut v = vec![("Open".to_string(), Do::Open(id.clone()))];
        if kind == HEADS[SET as usize] {
            return (v, false);
        }
        let Some(e) = kit.entry(&id) else {
            let one = vec![id.clone()];
            if crate::ring::fits(&one) {
                v.push(("Convert".into(), Do::Convert(one)))
            }
            v.push(("Show in folder".into(), Do::Show(id.clone())));
            v.push(("Copy path".into(), Do::Copy(id)));
            let recent = kind == "recent";
            if recent {
                v.push(("Stop showing recent files".into(), Do::NoRecent))
            }
            return (v, recent);
        };
        let own = own(&id);
        if e.target.to_lowercase().ends_with(".exe") {
            v.push(("Run as administrator".into(), Do::Admin(id.clone())))
        }
        let pinned = pins::has(kit.pins, &id);
        v.push((
            if pinned {
                "Unpin from Start"
            } else {
                "Pin to Start"
            }
            .into(),
            Do::Pin(id.clone()),
        ));
        if kind == "pin" && self.group.is_some() {
            v.push(("Take out of the group".into(), Do::Out(id.clone())))
        } else if kind == "pin" {
            v.push(("Move forward".into(), Do::Step(id.clone(), false)));
            v.push(("Move back".into(), Do::Step(id.clone(), true)));
            v.push(("New group with this".into(), Do::Group(id.clone())));
            for (i, l) in kit.pins.iter().enumerate() {
                if let Some((n, _)) = pins::group(l) {
                    v.push((format!("Put into {n}"), Do::Into(id.clone(), i)))
                }
            }
            // A menu longer than the panel helps nobody.
            v.truncate(9)
        }
        if !own || id == OWN_PROMPTER {
            v.push((
                if kit.strip.pinned(&e.key) {
                    "Take off the strip"
                } else {
                    "Put on the strip"
                }
                .into(),
                Do::Strip(id.clone()),
            ));
        }
        if !own {
            if !e.target.is_empty() {
                v.push(("Open file location".into(), Do::Show(e.target.clone())))
            }
            v.push(("Uninstall".into(), Do::Uninstall(id)))
        }
        (v, !own)
    }
    pub fn act(&mut self, a: &Act, at: Option<Rect>, kit: &Kit, room: Rect) -> Option<Do> {
        match a {
            Act::Go(k) => {
                let (kind, id) = k.split_once('|')?;
                let id = id.to_string();
                return Some(match kind {
                    "sum" => Do::Take(id),
                    "web" => Do::Web(id),
                    "load" => Do::Load(id),
                    _ => Do::Open(id),
                });
            }
            Act::Do(GROUP, i) => {
                self.group = Some(*i);
                self.sel = None;
                self.list.scroll = 0.0
            }
            Act::Do(HERE, 0) => {
                self.keep_name(kit);
                self.back(kit.apps);
            }
            Act::Do(HERE, _) => {
                self.recent.clear();
                return Some(Do::Forget);
            }
            Act::Title => {
                let l = kit.pins.get(self.group?)?;
                let mut t = Text::new(pins::group(l)?.0, 40);
                t.key(VK_A, true);
                self.naming.get_or_insert(t);
            }
            Act::Many(1) => return Some(Do::Convert(self.picked.ids.clone())),
            Act::Many(_) => self.picked.clear(),
            Act::Clear => {
                self.text = Text::empty(200);
                self.typed(kit.apps)
            }
            Act::More(k) => {
                self.all = if self.all.is_some() { None } else { Some(*k) };
                self.sel = None;
                self.list.scroll = 0.0
            }
            Act::Jump(_) => {
                self.jump = true;
                self.sel = None
            }
            Act::Letter(c) => {
                self.jump = false;
                if let Some((_, y, first)) = self.letters.iter().find(|l| l.0 == *c) {
                    self.list.scroll = (y - 30.0).clamp(0.0, self.list.most());
                    self.sel = Some(first.clone())
                }
            }
            Act::Account | Act::Power => {
                let b = at.unwrap_or(Rect::new(
                    if *a == Act::Power {
                        room.x + room.w - 52.0
                    } else {
                        room.x + 12.0
                    },
                    room.y + room.h - 48.0,
                    40.0,
                    40.0,
                ));
                let (rows, x) = if *a == Act::Power {
                    let mut v = vec![("Lock", Do::Lock), ("Sleep", Do::Sleep)];
                    if crate::sys::can_hibernate() {
                        v.push(("Hibernate", Do::Hibernate))
                    }
                    if crate::sys::update_waits() {
                        v.push(("Update and restart", Do::Update))
                    }
                    v.extend([("Restart", Do::Restart), ("Shut down", Do::Off)]);
                    (v, b.x + b.w - MENU)
                } else {
                    (
                        vec![
                            ("Account settings", Do::Open("ms-settings:yourinfo".into())),
                            ("Switch person", Do::Switch),
                            ("Sign out", Do::SignOut),
                        ],
                        b.x,
                    )
                };
                let rows = rows.into_iter().map(|(n, d)| (n.to_string(), d)).collect();
                let mut m = Menu::new(a.clone(), rows, false, x, b.y - 6.0, true, room);
                if at.is_none() {
                    m.at = Some(0)
                }
                self.note = None;
                self.menu = Some(m)
            }
            Act::Choice(i) => {
                let m = self.menu.take()?;
                let d = m.rows.into_iter().nth(*i).map(|r| r.1)?;
                return (!self.change(&d, kit)).then_some(d);
            }
            _ => {}
        }
        None
    }

    // ---- Drawing
    pub fn paint(&mut self, p: &mut Page, kit: &Kit, r: Rect) {
        let g = p.g;
        let on = !self.text.s.is_empty();
        let t = ease(
            [0.05, 0.7, 0.1, 1.0],
            p.flow.at("lens".into(), on as u8 as f32, 160.0),
        );
        g.icon(
            "M12.4 15.87A7 7 0 1 1 15.87 12.4",
            r.x + 41.0,
            r.y + 35.0,
            20.0,
            1.7,
            (mix(REST, INK, t), 1.0),
            false,
        );
        let (c, w, h) = (16.1 + 1.3 * t, 4.6 + 2.8 * t, 4.6 - 2.0 * t);
        let k = std::f32::consts::FRAC_1_SQRT_2;
        g.with(
            windows_numerics::Matrix3x2 {
                M11: k,
                M12: k,
                M21: -k,
                M22: k,
                M31: r.x + 31.0 + c,
                M32: r.y + 25.0 + c,
            },
            || {
                g.pill(
                    Rect::new(-w / 2.0, -h / 2.0, w, h),
                    3.0_f32.min(h / 2.0),
                    (GREEN, 1.0),
                )
            },
        );
        let field = self.field(r);
        let name = "Search apps, files and documents";
        p.item(
            Act::Search,
            field,
            &if on {
                format!("{name}, {}", self.text.s)
            } else {
                name.into()
            },
            Kind::Text,
        );
        if !on {
            g.text(name, field, 20.0, 300, Align::Left, (0x8B9290, 1.0))
        }
        self.text.paint(
            g,
            field,
            20.0,
            300,
            self.menu.is_none() && self.naming.is_none(),
            GREEN,
        );
        if on {
            let c = p.round_button(Act::Clear, r.x + r.w - 52.0, r.y + 16.0, "Clear search");
            g.icon(
                "M5.5 5.5l9 9M14.5 5.5l-9 9",
                r.x + r.w - 32.0,
                r.y + 36.0,
                18.0,
                1.5,
                (c, 1.0),
                false,
            )
        }

        self.list.view = Rect::new(r.x, r.y + HEAD, r.w, r.h - HEAD - FOOT);
        let view = self.list.view;
        self.list.spots.clear();
        self.letters.clear();
        p.clip = Some(view);
        g.clip(view, || {
            if self.searching() {
                self.paint_results(p, kit)
            } else if let Some(i) = self.group {
                self.paint_group(p, kit, i)
            } else {
                self.paint_apps(p, kit)
            }
        });
        p.clip = None;
        self.list.move_by(0.0);
        g.fade_ends(
            Rect::new(view.x + 1.0, view.y, view.w - 2.0, view.h),
            self.list.scroll > 2.0,
            self.list.scroll < self.list.most() - 2.0,
            PANEL,
        );
        if self.jump {
            self.paint_jump(p, view)
        }

        let y = r.y + r.h - FOOT;
        g.fill(Rect::new(r.x + 1.0, y, r.w - 2.0, 1.0), (WHITE, 0.08));
        let menu_of = |a: &Act| self.menu.as_ref().is_some_and(|m| m.of == *a) as u8 as f32;
        let (name, face) = self.me.get_or_insert_with(|| {
            let (name, file) = crate::sys::me();
            let face = file.and_then(|f| crate::pics::load(&f).ok()).and_then(|i| {
                let i = i.fit(96);
                g.bitmap(&crate::pics::blue_first(&i.px, 4), i.w, i.h)
            });
            (name, face)
        });
        let wide = g.width(name, 13.5, 400).min(r.w - 160.0);
        let b = Rect::new(r.x + 12.0, y + 9.0, 78.0 + wide, 40.0);
        let l = p
            .item(
                Act::Account,
                b,
                &format!("Your account, {name}"),
                Kind::Button,
            )
            .max(menu_of(&Act::Account));
        p.light(b, 12.0, l);
        let c = (mix(SOFT, WHITE, l), 1.0);
        if let Some(face) = face {
            let r = Rect::new(b.x + 17.0, b.y + 7.0, 26.0, 26.0);
            g.cover(face, r, r, 13.0)
        } else {
            g.dot(b.x + 30.0, b.y + 20.0, 13.0, (WHITE, 0.1));
            g.icon(
                "M10 3.6a3.2 3.2 0 1 0 0 6.4a3.2 3.2 0 1 0 0-6.4zM4.3 16.6a5.8 5.8 0 0 1 11.4 0",
                b.x + 30.0,
                b.y + 20.0,
                17.0,
                1.6,
                c,
                false,
            )
        }
        g.text(
            name,
            Rect::new(b.x + 62.0, b.y, wide + 4.0, 40.0),
            13.5,
            400,
            Align::Left,
            c,
        );
        let b = Rect::new(r.x + r.w - 52.0, y + 9.0, 40.0, 40.0);
        let l = p
            .item(Act::Power, b, "Power", Kind::Button)
            .max(menu_of(&Act::Power));
        p.light(b, 12.0, l);
        g.icon(
            "M10 2.9v6.2M6.2 5.3a6.6 6.6 0 1 0 7.6 0",
            b.x + 20.0,
            b.y + 20.0,
            20.0,
            1.5,
            (mix(SOFT, WHITE, l), 1.0),
            false,
        );
        if let Some(n) = &self.note {
            n.paint(p, r, 0x202425)
        } else if !self.picked.ids.is_empty() {
            let s = &self.picked;
            let (text, can): (_, &[_]) = match s.ids.len() {
                _ if s.fits => ("", &[(1, "Convert")]),
                1 => (". The converter can't read this.", &[]),
                _ => (". The converter can't read these together.", &[]),
            };
            s.paint(p, r, Some(0x202425), text, can)
        }
        if let Some(h) = self.hold.as_ref().filter(|h| h.live) {
            let r = Rect::new(h.at.0 - 20.0, h.at.1 - 20.0, 40.0, 40.0);
            g.fade(0.85, || Self::tile(p, kit, &h.line, r, 1.0))
        }
        if let Some(m) = &self.menu {
            m.paint(p, 0x202425)
        }
    }
    /// An app, or a group with its first four apps.
    fn tile(p: &Page, kit: &Kit, line: &str, r: Rect, lit: f32) {
        let Some((_, all)) = pins::group(line) else {
            let name = kit.entry(line).map_or("", |e| &e.name);
            return Self::picture(p, kit, line, name, r, lit);
        };
        p.g.pill(r, 11.0, (mix(0x1B1F20, 0x262B2D, lit), 1.0));
        p.g.frame(r, 11.0, 1.0, (WHITE, 0.1));
        for (i, e) in all.iter().filter_map(|a| kit.entry(a)).take(4).enumerate() {
            let (x, y) = ((i % 2) as f32 * 16.0, (i / 2) as f32 * 16.0);
            Self::picture(
                p,
                kit,
                &e.id,
                &e.name,
                Rect::new(r.x + 5.0 + x, r.y + 5.0 + y, 14.0, 14.0),
                lit,
            )
        }
    }
    /// Pinned apps and groups, in rows. Gives where they end.
    fn tiles(&mut self, p: &mut Page, kit: &Kit, all: &[(usize, String)], mut y: f32) -> f32 {
        let (g, v) = (p.g, self.list.view);
        let cols = ((v.w - 44.0) / 84.0).floor().max(1.0);
        let w = (v.w - 44.0) / cols;
        let name = |l: &str| match pins::group(l) {
            Some((n, _)) => n.to_string(),
            None => kit.entry(l).map_or(String::new(), |e| e.name.clone()),
        };
        for row in all.chunks(cols as usize) {
            let two = row
                .iter()
                .any(|a| g.width(&name(&a.1), 12.0, 400) > w - 7.0);
            let h = if two { 98.0 } else { 83.0 };
            for (n, (i, l)) in row.iter().enumerate() {
                let spot = Rect::new(22.0 + n as f32 * w, y, w, h);
                let name = name(l);
                let (a, say, run) = match pins::group(l) {
                    Some((_, v)) => (
                        Act::Do(GROUP, *i),
                        format!("{name}, group with {} apps", v.len()),
                        v.iter().any(|a| kit.running(a)),
                    ),
                    None => (go("pin", l), Self::say(kit, l, &name), kit.running(l)),
                };
                let (r, seen, lit) = self.put(p, a, spot, &say);
                if !seen {
                    continue;
                }
                let held = self.hold.as_ref().filter(|h| h.live);
                let onto = held.is_some_and(|h| h.to == Some(To::Onto(*i)));
                p.light(
                    r,
                    16.0,
                    if onto {
                        1.0
                    } else if held.is_some() {
                        0.0
                    } else {
                        lit
                    },
                );
                if onto {
                    g.frame(r, 16.0, 1.5, (WHITE, 0.8))
                }
                match held.and_then(|h| h.to) {
                    Some(To::At(k)) if k == *i => g.pill(
                        Rect::new(r.x - 1.5, r.y + 10.0, 3.0, 46.0),
                        1.5,
                        (WHITE, 1.0),
                    ),
                    Some(To::At(k)) if k == *i + 1 => g.pill(
                        Rect::new(r.x + r.w - 1.5, r.y + 10.0, 3.0, 46.0),
                        1.5,
                        (WHITE, 1.0),
                    ),
                    _ => {}
                }
                if run {
                    g.dot(r.x + 16.0, r.y + 31.0, 2.0, (GREEN, 1.0))
                }
                let pic = Rect::new(r.x + w / 2.0 - 20.0, r.y + 11.0, 40.0, 40.0);
                let a = if held.is_some_and(|h| h.line == *l) {
                    0.3
                } else {
                    1.0
                };
                g.fade(a, || Self::tile(p, kit, l, pic, lit));
                g.caption(
                    &name,
                    r.x + 3.0,
                    r.y + 59.0,
                    w - 6.0,
                    (mix(SOFT, WHITE, lit), a),
                )
            }
            y += h
        }
        y
    }
    fn paint_group(&mut self, p: &mut Page, kit: &Kit, i: usize) {
        let (g, v) = (p.g, self.list.view);
        let Some((name, all)) = kit.pins.get(i).and_then(|l| pins::group(l)) else {
            self.group = None;
            return;
        };
        let y = v.y - self.list.scroll;
        let c = p.round_button(Act::Do(HERE, 0), v.x + 20.0, y, "Back to all apps");
        g.icon(
            "M12.4 4.8L7.2 10l5.2 5.2",
            v.x + 40.0,
            y + 20.0,
            20.0,
            1.6,
            (c, 1.0),
            false,
        );
        let b = Rect::new(v.x + 66.0, y + 2.0, v.w - 90.0, 36.0);
        let l = p.item(Act::Title, b, &format!("Group name, {name}"), Kind::Text);
        let r = Rect::new(b.x + 10.0, b.y, b.w - 20.0, b.h);
        match &self.naming {
            Some(t) => {
                g.pill(b, 10.0, (0x202425, 1.0));
                t.paint(g, r, 17.0, 400, true, GREEN)
            }
            None => {
                p.light(b, 10.0, l * 0.6);
                g.text(name, r, 17.0, 400, Align::Left, (INK, 1.0))
            }
        }
        let all: Vec<(usize, String)> = all
            .iter()
            .filter(|a| kit.entry(a).is_some())
            .map(|a| (usize::MAX - 1, a.to_string()))
            .collect();
        self.list.high = self.tiles(p, kit, &all, 52.0) + 16.0
    }
    pub fn field(&self, r: Rect) -> Rect {
        let end = if self.text.s.is_empty() { 20.0 } else { 60.0 };
        Rect::new(r.x + 74.0, r.y, r.w - 74.0 - end, HEAD)
    }
    fn put(&mut self, p: &mut Page, a: Act, spot: Rect, name: &str) -> (Rect, bool, f32) {
        let v = self.list.view;
        let r = Rect::new(
            v.x + spot.x,
            v.y + spot.y - self.list.scroll,
            spot.w,
            spot.h,
        );
        let seen = r.y + r.h > v.y && r.y < v.y + v.h;
        let lit = if self.searching() && self.sel.is_none() {
            self.list.spots.is_empty()
        } else {
            self.sel.as_ref() == Some(&a)
        };
        let mut t = lit as u8 as f32;
        if seen {
            t = p.flow.at(format!("lit{a:?}"), t, 90.0);
            p.item(a.clone(), r, name, Kind::Button);
        }
        self.list.spots.push((a, spot));
        (r, seen, t)
    }
    fn picture(p: &Page, kit: &Kit, id: &str, name: &str, r: Rect, lit: f32) {
        let g = p.g;
        if !own(id) {
            return kit.shelf.draw(g, id, name, r, lit);
        }
        let (x, y) = r.mid();
        let big = r.w > 30.0;
        if big {
            g.pill(r, 11.0, (mix(0x1B1F20, 0x262B2D, lit), 1.0));
            g.frame(r, 11.0, 1.0, (WHITE, 0.1))
        }
        let c = mix(0xB9BFBD, WHITE, lit);
        let size = if big { 25.0 } else { r.w.min(24.0) };
        own_icon(g, id, x, y, size, c, mix(0xB9BFBD, GREEN, lit))
    }
    fn say(kit: &Kit, id: &str, name: &str) -> String {
        if kit.running(id) {
            format!("{name}, open now")
        } else {
            name.into()
        }
    }
    fn paint_apps(&mut self, p: &mut Page, kit: &Kit) {
        let (g, v) = (p.g, self.list.view);
        let title = |t: &str, y: f32, s: f32| {
            g.text(
                t,
                Rect::new(v.x + 31.0, v.y + y - s, 300.0, 20.0),
                13.0,
                500,
                Align::Left,
                (REST, 1.0),
            )
        };
        let there = |l: &String| {
            pins::group(l)
                .map_or(vec![l.as_str()], |g| g.1)
                .iter()
                .any(|a| kit.entry(a).is_some())
        };
        let pins: Vec<(usize, String)> = kit
            .pins
            .iter()
            .cloned()
            .enumerate()
            .filter(|l| there(&l.1))
            .collect();
        let mut y = 2.0;
        if !pins.is_empty() {
            title("Pinned", y, self.list.scroll);
            y = self.tiles(p, kit, &pins, y + 24.0) + 18.0
        }
        if !self.recent.is_empty() {
            title("Recent files", y, self.list.scroll);
            let b = Rect::new(
                v.x + v.w - 76.0,
                v.y + y - self.list.scroll - 2.0,
                60.0,
                24.0,
            );
            let l = p.item(Act::Do(HERE, 1), b, "Clear the recent files", Kind::Button);
            p.light(b, 8.0, l);
            g.text(
                "Clear",
                b,
                12.5,
                400,
                Align::Center,
                (mix(REST, WHITE, l), 1.0),
            );
            y += 26.0;
            let w = (v.w - 44.0) / 2.0;
            for (i, (f, name)) in self.recent.clone().iter().enumerate() {
                let spot = Rect::new(
                    22.0 + (i % 2) as f32 * w,
                    y + (i / 2) as f32 * 40.0,
                    w,
                    40.0,
                );
                let (r, seen, lit) = self.put(p, go("recent", f), spot, name);
                if !seen {
                    continue;
                }
                p.light(r, 12.0, lit);
                kit.shelf
                    .draw(g, f, name, Rect::new(r.x + 9.0, r.y + 8.0, 24.0, 24.0), lit);
                g.text(
                    name,
                    Rect::new(r.x + 43.0, r.y, w - 52.0, 40.0),
                    13.5,
                    400,
                    Align::Left,
                    (mix(SOFT, WHITE, lit), 1.0),
                )
            }
            y += self.recent.len().div_ceil(2) as f32 * 40.0 + 18.0
        }
        title("All apps", y, self.list.scroll);
        y += 26.0;
        let mut all: Vec<&Entry> = kit.apps.iter().collect();
        all.sort_by_key(|a| {
            let c = letter(&a.name);
            (c == '#', c)
        });
        for part in all.chunk_by(|a, b| letter(&a.name) == letter(&b.name)) {
            let c = letter(&part[0].name);
            let h = part.len().div_ceil(2) as f32 * 40.0;
            self.letters.push((c, y, go("app", &part[0].id)));
            let top = v.y
                + (y - self.list.scroll)
                    .max(6.0)
                    .min(y - self.list.scroll + h - 40.0);
            if top + 40.0 > v.y && top < v.y + v.h {
                let r = Rect::new(v.x + 16.0, top, 34.0, 40.0);
                let l = p.item(
                    Act::Jump(c),
                    r,
                    &format!("{c}, jump to another letter"),
                    Kind::Button,
                );
                g.text(
                    &c.to_string(),
                    Rect::new(v.x + 31.0, top, 24.0, 40.0),
                    13.5,
                    500,
                    Align::Left,
                    (mix(REST, WHITE, l), 1.0),
                )
            }
            let w = (v.w - 32.0 - 28.0) / 2.0;
            for (i, a) in part.iter().enumerate() {
                let spot = Rect::new(
                    44.0 + (i % 2) as f32 * w,
                    y + (i / 2) as f32 * 40.0,
                    w,
                    40.0,
                );
                let (r, seen, lit) =
                    self.put(p, go("app", &a.id), spot, &Self::say(kit, &a.id, &a.name));
                if !seen {
                    continue;
                }
                p.light(r, 12.0, lit);
                if kit.running(&a.id) {
                    g.dot(r.x + 6.0, r.y + 20.0, 2.0, (GREEN, 1.0))
                }
                Self::picture(
                    p,
                    kit,
                    &a.id,
                    &a.name,
                    Rect::new(r.x + 12.0, r.y + 8.0, 24.0, 24.0),
                    lit,
                );
                g.text(
                    &a.name,
                    Rect::new(r.x + 48.0, r.y, w - 58.0, 40.0),
                    13.5,
                    400,
                    Align::Left,
                    (mix(SOFT, WHITE, lit), 1.0),
                )
            }
            y += h + 6.0
        }
        self.list.high = y + 16.0
    }
    fn paint_results(&mut self, p: &mut Page, kit: &Kit) {
        let (g, v) = (p.g, self.list.view);
        let q = Query::new(&self.text.s);
        let rows = self.rows();
        let mut y = 0.0;
        if rows.is_empty() {
            self.list.high = 0.0;
            return;
        }
        if matches!(rows[..], [Row::Web]) {
            let x = v.x + 62.0;
            let name = Rect::new(x, v.y + 14.0, v.w - 124.0, 26.0);
            g.text(
                &format!("Nothing matches {}", self.text.s.trim()),
                name,
                19.0,
                300,
                Align::Left,
                (INK, 1.0),
            );
            let more = if self.early {
                "Quanta is still making its first list of your files. That takes a few minutes. Apps, documents and settings work already."
            } else {
                "Try a shorter word. Quanta looked in your apps, all file names, the text in your documents and Windows settings."
            };
            y = 58.0 + g.words(more, x, v.y + 48.0, 420.0, 13.5, 400, (DIM, 1.0))
        }
        for row in rows {
            match row {
                Row::Sum(n) => {
                    let spot = Rect::new(12.0, y, v.w - 24.0, 76.0);
                    y += 76.0;
                    let (r, seen, lit) =
                        self.put(p, go("sum", &n), spot, &format!("{n}, Enter copies it"));
                    if !seen {
                        continue;
                    }
                    p.light(r, 16.0, lit);
                    g.text(
                        "=",
                        Rect::new(r.x + 10.0, r.y, 40.0, 72.0),
                        28.0,
                        300,
                        Align::Center,
                        (SOFT, 1.0),
                    );
                    let c = (mix(SOFT, WHITE, lit), 1.0);
                    g.text(
                        &n,
                        Rect::new(r.x + 62.0, r.y + 10.0, r.w - 107.0, 34.0),
                        25.0,
                        300,
                        Align::Left,
                        c,
                    );
                    g.text(
                        "Enter copies it",
                        Rect::new(r.x + 62.0, r.y + 46.0, 300.0, 18.0),
                        13.0,
                        400,
                        Align::Left,
                        (REST, 1.0),
                    )
                }
                Row::Load(l) => {
                    let spot = Rect::new(12.0, y, v.w - 24.0, 76.0);
                    y += 76.0;
                    let say = match l {
                        What::Torrent(_) => "Download this torrent".into(),
                        _ => format!("Download from {}", l.site()),
                    };
                    let (r, seen, lit) = self.put(p, go("load", &l.address()), spot, &say);
                    if !seen {
                        continue;
                    }
                    p.light(r, 16.0, lit);
                    let c = (mix(SOFT, WHITE, lit), 1.0);
                    let (x, w) = (r.x + 62.0, r.w - 107.0);
                    g.icon(crate::load::ICON, r.x + 30.0, r.y + 36.0, 26.0, 1.4, c, false);
                    let t = Rect::new(x, r.y + 10.0, w, 34.0);
                    g.text(&say, t, 19.0, 300, Align::Left, c);
                    let t = Rect::new(x, r.y + 46.0, w, 18.0);
                    g.text("Enter downloads it", t, 13.0, 400, Align::Left, (REST, 1.0))
                }
                Row::Web => {
                    let words = self.text.s.trim().to_string();
                    let spot = Rect::new(12.0, y + 8.0, v.w - 24.0, 40.0);
                    y += 50.0;
                    let say = format!("Search the web for {words}");
                    let (r, seen, lit) = self.put(p, go("web", &words), spot, &say);
                    if !seen {
                        continue;
                    }
                    p.light(r, 12.0, lit);
                    let c = (mix(DIM, WHITE, lit), 1.0);
                    g.icon("M10 2.8a7.2 7.2 0 1 0 0 14.4a7.2 7.2 0 1 0 0-14.4zM2.8 10h14.4M10 2.8c2.3 2 3.4 4.5 3.4 7.2s-1.1 5.2-3.4 7.2c-2.3-2-3.4-4.5-3.4-7.2s1.1-5.2 3.4-7.2", r.x + 30.0, r.y + 20.0, 20.0, 1.4, c, false);
                    g.text(
                        &say,
                        Rect::new(r.x + 62.0, r.y, r.w - 107.0, 40.0),
                        13.5,
                        400,
                        Align::Left,
                        c,
                    )
                }
                Row::Head(k, more) => {
                    let top = v.y + y - self.list.scroll;
                    if top + 40.0 > v.y && top < v.y + v.h {
                        g.text(
                            HEADS[k as usize],
                            Rect::new(v.x + 31.0, top + 14.0, 260.0, 20.0),
                            13.0,
                            500,
                            Align::Left,
                            (REST, 1.0),
                        );
                        if !more.is_empty() {
                            let w = g.width(&more, 12.5, 400) + 20.0;
                            let b = Rect::new(v.x + v.w - 16.0 - w, top + 12.0, w, 24.0);
                            let l = p.item(Act::More(k), b, &more, Kind::Button);
                            p.light(b, 8.0, l);
                            g.text(
                                &more,
                                b,
                                12.5,
                                400,
                                Align::Center,
                                (mix(REST, WHITE, l), 1.0),
                            )
                        }
                    }
                    y += 40.0
                }
                Row::Hit(k, i, h) => {
                    let hit = self.hits[k as usize][i].clone();
                    let spot = Rect::new(12.0, y, v.w - 24.0, h);
                    y += h;
                    let best = h == 76.0;
                    let folder = |s: &str| s.rsplit('\\').next().unwrap_or(s).to_string();
                    let sub = match k {
                        APP if best => {
                            if own(&hit.id) {
                                "Part of Quanta".into()
                            } else {
                                "App".into()
                            }
                        }
                        FILE if best => {
                            format!("{} in {}", what(&hit.name, hit.folder), folder(&hit.sub))
                        }
                        FILE => folder(&hit.sub),
                        SET if best && hit.id.starts_with("ms-") => "Windows setting".into(),
                        _ => hit.sub.clone(),
                    };
                    let say = if sub.is_empty() {
                        hit.name.clone()
                    } else {
                        format!("{}, {sub}", hit.name)
                    };
                    let say = self.picked.say(&hit.id, &say);
                    let (r, seen, lit) = self.put(p, self.act_of(k, i), spot, &say);
                    if !seen {
                        continue;
                    }
                    let round = if best { 16.0 } else { 12.0 };
                    p.light(r, round, lit);
                    self.picked.mark(g, &hit.id, r, round);
                    if k == APP && kit.running(&hit.id) {
                        g.dot(r.x + 5.0, r.y + h / 2.0, 2.0, (GREEN, 1.0))
                    }
                    let side = if best { 40.0 } else { 24.0 };
                    let pic =
                        Rect::new(r.x + 30.0 - side / 2.0, r.y + (h - side) / 2.0, side, side);
                    let from = if k == SET && !hit.id.starts_with("shell:") {
                        kit.apps
                            .iter()
                            .find(|a| a.id.contains("immersivecontrolpanel"))
                            .map_or(OWN_SETTINGS, |a| &a.id)
                    } else {
                        &hit.id
                    };
                    // A slash at the end tells the picture shelf that it is a folder.
                    let from = if hit.folder {
                        format!("{from}\\")
                    } else {
                        from.into()
                    };
                    Self::picture(p, kit, &from, &hit.name, pic, lit);
                    let (x, w) = (r.x + 62.0, r.w - 62.0 - 45.0);
                    let hits = if k == TEXT {
                        vec![]
                    } else {
                        find::spots(&hit.name, &q)
                    };
                    if best || k == TEXT {
                        let (size, weight, top, c) = if best {
                            (19.0, 300, r.y + 13.0, SOFT)
                        } else {
                            (13.5, 400, r.y + 8.0, DIM)
                        };
                        let high = if best { 26.0 } else { 19.0 };
                        g.line(
                            &hit.name,
                            Rect::new(x, top, w, high),
                            size,
                            weight,
                            &hits,
                            (mix(c, 0xE3E7E5, lit), 1.0),
                            (WHITE, 1.0),
                        );
                        g.line(
                            &sub,
                            Rect::new(x, top + high + 2.0, w, 18.0),
                            if best { 13.0 } else { 12.5 },
                            400,
                            &if k == TEXT {
                                find::spots(&sub, &q)
                            } else {
                                vec![]
                            },
                            (REST, 1.0),
                            (WHITE, 1.0),
                        );
                    } else {
                        let n = g.line(
                            &hit.name,
                            Rect::new(x, r.y, w * 0.78, h),
                            13.5,
                            400,
                            &hits,
                            (mix(DIM, 0xE3E7E5, lit), 1.0),
                            (WHITE, 1.0),
                        );
                        g.text(
                            &sub,
                            Rect::new(x + n + 10.0, r.y, (w - n - 10.0).max(0.0), h),
                            12.5,
                            400,
                            Align::Left,
                            (REST, 1.0),
                        )
                    }
                    if lit > 0.0 {
                        g.icon(
                            "M15.8 4.8v4.4a2 2 0 0 1-2 2H4.6M7.9 7.9l-3.3 3.3 3.3 3.3",
                            r.x + r.w - 22.0,
                            r.y + h / 2.0,
                            17.0,
                            1.5,
                            (REST, lit),
                            false,
                        )
                    }
                }
            }
        }
        // Nothing hides behind the plate that says how many are selected.
        let under = if self.picked.ids.is_empty() {
            16.0
        } else {
            62.0
        };
        self.list.high = y + under
    }
    fn paint_jump(&self, p: &mut Page, v: Rect) {
        let g = p.g;
        p.items
            .retain(|i| !matches!(i.act, Act::Go(_) | Act::Jump(_)));
        g.fill(Rect::new(v.x + 1.0, v.y, v.w - 2.0, v.h), (PANEL, 1.0));
        let cols = 7;
        let all: Vec<char> = ('A'..='Z').chain(['#']).collect();
        let (w, h) = (
            cols as f32 * 62.0 - 4.0,
            all.len().div_ceil(cols) as f32 * 50.0 - 4.0,
        );
        for (i, c) in all.into_iter().enumerate() {
            let b = Rect::new(
                v.x + (v.w - w) / 2.0 + (i % cols) as f32 * 62.0,
                v.y + (v.h - h) / 2.0 + (i / cols) as f32 * 50.0,
                58.0,
                46.0,
            );
            let there = self.letters.iter().any(|l| l.0 == c);
            let mut color = 0x4B5150;
            if there {
                let l = p.item(Act::Letter(c), b, &format!("Jump to {c}"), Kind::Button);
                p.light(b, 12.0, l);
                color = INK
            }
            g.text(&c.to_string(), b, 18.0, 300, Align::Center, (color, 1.0))
        }
    }
    /// When it has to be drawn again without anyone touching it.
    pub fn wake(&self) -> Option<Instant> {
        let blink = self.naming.as_ref().unwrap_or(&self.text).blink();
        Some(self.note.as_ref().map_or(blink, |n| n.until.min(blink)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(name: &str) -> Entry {
        Entry {
            id: format!("shell:AppsFolder\\{name}"),
            name: name.into(),
            low: find::fold(name),
            target: String::new(),
            key: name.to_lowercase(),
        }
    }
    #[test]
    fn answers() {
        let apps = [
            app("Word"),
            app("WordPad"),
            app("Password Safe"),
            app("Excel"),
        ];
        let mut s = Start::new(0, None);
        s.text.put("word");
        s.typed(&apps);
        assert_eq!(s.best(), Some((APP, 0)));
        assert_eq!(s.hits[0].len(), 3);
        assert_eq!(s.hits[0][0].name, "Word");
        let file = |n: &str, score| Hit {
            kind: FILE,
            id: n.into(),
            name: n.into(),
            score,
            ..Default::default()
        };
        // An app comes before a file with exactly that name, and without an app the file is first.
        let script = crate::names::Found {
            own: vec![file("word.py", 100)],
            rest: vec![],
            counts: [1, 0],
            early: false,
        };
        s.found_files(s.turn, script);
        assert_eq!(s.best(), Some((APP, 0)));
        s.hits[APP as usize].clear();
        assert_eq!(s.best(), Some((FILE, 0)));
        // So does a page of Windows with that whole word in its name, but not with half of it.
        for (words, first) in [("uninstall", SET), ("unins", FILE)] {
            let mut s = Start::new(0, None);
            s.text.put(words);
            s.typed(&[]);
            s.hits[SET as usize] = vec![Hit {
                kind: SET,
                name: "Uninstall a program".into(),
                score: 90,
                ..Default::default()
            }];
            s.hits[FILE as usize] = vec![file("uninstall.md", 100)];
            assert_eq!(s.best(), Some((first, 0)));
        }
        s.typed(&apps);
        s.hits[FILE as usize].clear();
        // An answer to older words is thrown away.
        let f = crate::names::Found {
            own: vec![file("word list.txt", 93)],
            rest: vec![],
            counts: [1, 0],
            early: false,
        };
        s.found_files(s.turn - 1, f.clone());
        assert!(s.hits[1].is_empty());
        s.found_files(s.turn, f);
        // Best, the head of the apps with two more, the head of the files with one, and the web.
        assert_eq!(s.rows().len(), 7);
        s.text.put(" l");
        s.typed(&apps);
        assert_eq!(s.hits[1].len(), 1);
        s.text.put("x");
        s.typed(&apps);
        assert!(s.hits[1].is_empty() && s.best().is_none());
        assert!(s.back(&apps));
        assert!(!s.back(&apps));
    }
    #[test]
    fn pins_at_first() {
        let apps = [app("Wordless"), app("Word"), app("MySQL Workbench 8.0 CE")];
        assert_eq!(
            first_pins(&apps),
            vec![apps[1].id.clone(), apps[2].id.clone()]
        );
        assert_eq!(
            [letter("µTorrent"), letter("excel"), letter("7-Zip")],
            ['#', 'E', '#']
        );
    }
}
