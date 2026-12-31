//! The tools in the notch: they grow out of the pill at the top. The first tab is the clipboard, where everything you copied hangs in one row. The timer and the recorder are drawn in notch.rs.
use crate::{
    bits::{Area, BIN, Menu, Note, Shelf, Text},
    clips::{self, Clip, Clips, Thing},
    get::What,
    find,
    gfx::*,
    keys,
    notch::{self, Glide, Sees, Tab},
    record::Film,
    tasks,
    ui::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::atomic::Ordering::SeqCst,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Direct2D::ID2D1Bitmap,
        System::{Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL}, Memory::*, Ole::*, SystemServices::*},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const WIDE: f32 = 960.0;
pub const TALL: f32 = 194.0;
/// The window is higher, so a menu fits under the row.
pub const ROOM: f32 = 434.0;
const HEAD: f32 = notch::HEAD;
pub const W: f32 = 176.0;
pub const H: f32 = 126.0;
const EDIT: f32 = 360.0;
const LIT: u32 = 0x262B2D;
const PIN: &str = "M7.4 3.4h5.2M8.2 3.6v4.6L5.8 11v1.2h8.4V11l-2.4-2.8V3.6M10 12.4v4.4";
const GROUP: &str =
    "M3 6.4a2 2 0 0 1 2-2h2.5l1.9 2H15a2 2 0 0 1 2 2v5.2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
pub const PEN: &str =
    "M4 16l.8-3.4 8.3-8.3a1.6 1.6 0 0 1 2.3 0l.3.3a1.6 1.6 0 0 1 0 2.3l-8.3 8.3zM11.7 5.7l2.6 2.6";

#[derive(Clone, Debug)]
pub enum Do {
    Copy(u64),
    Pin(u64),
    Groups(u64),
    In(u64, u32),
    Make(u64),
    Edit(u64),
    Delete(u64),
    Load(u64),
    Rename(u32),
    DropGroup(u32),
    AllButPinned,
}
struct Drag {
    id: u64,
    from: (f32, f32),
    live: bool,
}
/// What the desktop has to do while you carry something.
#[derive(PartialEq)]
pub enum Carry {
    No,
    /// It just left its place: how far from its corner you hold it.
    Begin(u64, f32, f32),
    Move,
    /// Below the bar: into another program.
    Out(u64),
    /// A file from the shelf, by its place there.
    File(usize),
}
#[derive(PartialEq)]
pub enum Landed {
    No,
    /// On a group's name, at this place.
    In(f32, f32),
    /// Back where it was.
    Home(f32, f32),
}
pub struct Bar {
    /// Which of the tools you see, and since when.
    pub page: Tab,
    turned: Instant,
    /// How big it is: it grows out of the pill, and goes back into it.
    pub size: Glide,
    /// What a film would show.
    pub what: usize,
    /// A tool you chose with the keyboard, for desk.rs, and a slider you moved with it.
    pub ask: Option<Act>,
    pub push: Option<(Act, i32)>,
    /// The reminder you type, and why it is none yet.
    pub due: Text,
    pub bad: &'static str,
    /// You hold files over it.
    pub hang: bool,
    /// The file you pressed on the shelf, and where.
    grab: Option<(usize, f32, f32)>,
    /// The mouse was on it since it changed its size. Before that, leaving means nothing.
    was: bool,
    find: Text,
    /// Where the search stands, from the corner of the bar.
    field: Rect,
    /// The group of clips you see.
    tab: u32,
    /// The clips you see, and what they were chosen by.
    list: Vec<u64>,
    by: Option<(String, u32, u32)>,
    scroll: f32,
    most: f32,
    /// How far the group names moved, and how far they can.
    names: (f32, f32),
    pub sel: Option<Act>,
    see: bool,
    edit: Option<(u64, Area)>,
    naming: Option<(u32, Text)>,
    menu: Option<Menu<Do>>,
    menu_at: (f32, f32),
    pub note: Option<Note>,
    /// You are choosing what to delete.
    chosen: Option<HashSet<u64>>,
    drag: Option<Drag>,
    over: Option<Act>,
    just: Option<u64>,
    pub out_at: Option<Instant>,
    /// A link you want downloaded, for desk.rs.
    pub load: Option<What>,
    /// The link field of the Downloads tab, the line under it, and whether you copied what stands there.
    pub link: Text,
    pub link_line: &'static str,
    copied: bool,
    /// Opened by a touch of the edge: it leaves with the mouse.
    touch: bool,
    /// Where things were drawn last.
    spots: Vec<(Act, Rect)>,
    small: HashMap<u64, Option<ID2D1Bitmap>>,
    asked: RefCell<HashSet<u64>>,
}
/// A link that can be downloaded.
fn link(c: &Clip) -> Option<What> {
    match &c.thing {
        Thing::Text(t) => What::find(t),
        _ => None,
    }
}
fn soon(ms: u64) -> Option<Instant> {
    Some(Instant::now() + Duration::from_millis(ms))
}
impl Bar {
    /// `from`: how big the pill is that it grows out of.
    pub fn new(touch: bool, from: (f32, f32), clips: &mut Clips) -> Bar {
        let mut b = Bar {
            page: Tab::Clips,
            turned: Instant::now(),
            size: Glide::at(from),
            what: 0,
            ask: None,
            push: None,
            due: Text::empty(200),
            bad: "",
            link: Text::empty(4000),
            link_line: "",
            copied: false,
            hang: false,
            grab: None,
            was: true,
            field: Rect::default(),
            find: Text::empty(200),
            tab: 0,
            list: vec![],
            by: None,
            scroll: 0.0,
            most: 0.0,
            names: (0.0, 0.0),
            sel: None,
            see: false,
            edit: None,
            naming: None,
            menu: None,
            menu_at: (0.0, 0.0),
            note: None,
            chosen: None,
            drag: None,
            over: None,
            just: None,
            out_at: if touch { soon(700) } else { None },
            load: None,
            touch,
            spots: vec![],
            small: HashMap::new(),
            asked: Default::default(),
        };
        b.fill(clips);
        if !touch {
            b.sel = b.list.first().map(|i| Act::Clip(*i)).or(Some(Act::Search))
        }
        b.news(clips);
        b
    }
    /// Chooses the clips again when something changed.
    fn fill(&mut self, clips: &Clips) {
        let by = (find::fold(self.find.s.trim()), self.tab, clips.turn);
        if self.by.as_ref() != Some(&by) {
            self.list = clips.shown(self.tab, &by.0).iter().map(|c| c.id).collect();
            if let Some(c) = &mut self.chosen {
                c.retain(|id| clips.get(*id).is_some())
            }
            self.by = Some(by);
        }
    }
    /// Another tool.
    pub fn turn(&mut self, to: Tab, clips: &mut Clips) {
        if self.page == to {
            return;
        }
        self.keep(clips);
        self.menu = None;
        self.chosen = None;
        self.page = to;
        self.turned = Instant::now();
        self.sel = Some(to.act());
        if to == Tab::Loads && self.link.s.is_empty() {
            self.offer(clips)
        }
        // A smaller tool may shrink away from under the mouse.
        self.was = false;
        self.out_at = None
    }
    /// A link you copied in the last minutes stands in the field, ready for Enter.
    fn offer(&mut self, clips: &Clips) {
        let newest = clips.shown(0, "").into_iter().max_by_key(|c| c.when);
        let Some(c) = newest.filter(|c| clips::now().saturating_sub(c.when) < 600_000) else { return };
        if let (Thing::Text(t), Some(_)) = (&c.thing, link(c)) {
            self.put_link(t.trim());
            self.link_line = "You copied this link. Press Enter to download it.";
            self.copied = true;
        }
    }
    /// Into the field, with the keyboard on it.
    pub fn put_link(&mut self, t: &str) {
        // With the caret behind it, nothing marked.
        self.link = Text::empty(4000);
        self.link.put(t);
        self.link_line = "";
        self.copied = false;
        self.sel = Some(notch::LINK)
    }
    /// Files hang over it, or not any more. Then it stays a moment, so you see them.
    pub fn hangs(&mut self, on: bool) {
        self.hang = on;
        self.was = true;
        self.out_at = if on { None } else { soon(1600) }
    }
    pub fn news(&mut self, clips: &mut Clips) {
        if let Some(t) = clips.trouble.take() {
            self.note = Note::new(t, false)
        }
    }
    pub fn picture(&mut self, id: u64, b: Option<ID2D1Bitmap>) {
        self.small.insert(id, b);
    }
    /// You are doing something in it, so it does not leave with the mouse.
    pub fn stays(&self) -> bool {
        self.menu.is_some()
            || self.edit.is_some()
            || self.naming.is_some()
            || self.chosen.is_some()
            || self.drag.as_ref().is_some_and(|d| d.live)
            || self.page == Tab::Clips && !self.find.s.is_empty()
            || self.page == Tab::Time && !self.due.s.is_empty()
            || self.page == Tab::Loads && !self.copied && !self.link.s.is_empty()
            || self.hang
    }
    /// It needs the keyboard.
    pub fn types(&self) -> bool {
        self.stays() && self.drag.is_none() && !self.hang || matches!(self.sel, Some(Act::Search | notch::FIELD | notch::LINK))
    }
    /// The mouse is on it, or left it.
    pub fn mouse(&mut self, on: bool) {
        if self.just.is_some() {
            return;
        }
        if on {
            self.was = true;
            self.out_at = None
        } else if self.touch && !self.stays() && self.out_at.is_none() {
            self.out_at = soon(if self.was { 350 } else { 3000 })
        }
    }
    pub fn moving(&self) -> bool {
        self.size.moving()
            || self.turned.elapsed().as_millis() < 160
            || self.menu.as_ref().is_some_and(Menu::moving)
    }
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }
    pub fn wake(&self) -> Option<Instant> {
        let blink = match (&self.edit, &self.naming) {
            (Some(e), _) => Some(e.1.t.blink()),
            (_, Some(n)) => Some(n.1.blink()),
            _ if self.sel == Some(Act::Search) => Some(self.find.blink()),
            _ if self.sel == Some(notch::FIELD) => Some(self.due.blink()),
            _ if self.sel == Some(notch::LINK) => Some(self.link.blink()),
            _ => None,
        };
        [blink, self.note.as_ref().map(|n| n.until), self.out_at]
            .into_iter()
            .flatten()
            .min()
    }
    /// It closes. A name or a text you were changing is kept.
    pub fn keep(&mut self, clips: &mut Clips) {
        self.keep_name(clips);
        self.save(clips)
    }

    // ---- Changes
    fn say(&mut self, t: String, undo: bool) {
        self.menu = None;
        self.note = Note::new(t, undo)
    }
    fn keep_name(&mut self, clips: &mut Clips) {
        if let Some((g, t)) = self.naming.take() {
            clips.rename(g, &t.s)
        }
    }
    fn save(&mut self, clips: &mut Clips) {
        if let Some((id, a)) = self.edit.take() {
            if !a.t.s.trim().is_empty() && clips.text(id).as_ref() != Some(&a.t.s) {
                clips.edit(id, &a.t.s)
            }
            self.sel = Some(Act::Clip(id))
        }
    }
    fn make(&mut self, id: Option<u64>, clips: &mut Clips) {
        let g = clips.make(id);
        self.note = None;
        self.naming = Some((g, Text::new("New group", 24)));
        self.names.0 = f32::MAX
    }
    fn delete(&mut self, id: u64, clips: &mut Clips) {
        let i = self.list.iter().position(|x| *x == id).unwrap_or(0);
        let next = self
            .list
            .get(i + 1)
            .or(i.checked_sub(1).and_then(|i| self.list.get(i)));
        self.sel = next.map(|i| Act::Clip(*i)).or(Some(Act::Search));
        let t = clips.delete(|c| c.id == id);
        self.say(t, true)
    }
    fn many(&mut self, n: u8, clips: &mut Clips) {
        self.save(clips);
        self.fill(clips);
        let first = self.list.first().map(|i| Act::Clip(*i));
        self.sel = first.or(Some(Act::Search));
        if n < 2 {
            self.note = None;
            self.chosen = (n == 1).then(HashSet::new);
            return;
        }
        // All means what you see: not what another group or your search leaves out.
        let pinned = |id: &u64| clips.get(*id).is_some_and(|c| c.pin);
        let gone: HashSet<u64> = match &self.chosen {
            Some(c) if n == 2 => c.clone(),
            _ => self.list.iter().copied().filter(|i| !pinned(i)).collect(),
        };
        let stay = n == 3 && self.list.iter().any(pinned);
        if gone.is_empty() {
            if stay {
                self.say("Only pinned things are left. Click one to choose it.".into(), false)
            }
            return;
        }
        self.chosen = None;
        let next = self.list.iter().find(|i| !gone.contains(i));
        self.sel = next.map(|i| Act::Clip(*i)).or(Some(Act::Search));
        clips.delete(|c| gone.contains(&c.id));
        let more = if stay { " Pinned things stay." } else { "" };
        self.say(format!("{} deleted.{more}", gone.len()), true)
    }
    fn run(&mut self, d: Do, clips: &mut Clips, room: Rect) {
        match d {
            Do::Copy(id) => {
                if let Some(t) = clips.ready(id) {
                    return self.say(t, false);
                }
                self.just = Some(id);
                self.note = None;
                self.out_at = soon(420)
            }
            Do::Pin(id) => {
                let t = clips.pin(id);
                self.say(t, true)
            }
            Do::Groups(id) => {
                let home = clips.get(id).map_or(0, |c| c.group);
                // shortcut: no more groups than fit under the bar, let the menu scroll when someone has more
                let mut rows: Vec<(String, Do)> = clips
                    .groups
                    .iter()
                    .filter(|g| g.0 != home)
                    .take(8)
                    .map(|g| (g.1.clone(), Do::In(id, g.0)))
                    .collect();
                if let Some(n) = clips.group(home) {
                    rows.push((format!("Take out of {n}"), Do::In(id, 0)))
                }
                let line = !rows.is_empty();
                rows.push(("New group".into(), Do::Make(id)));
                let (x, y) = self.menu_at;
                self.open(Act::Clip(id), rows, line, x, y, room)
            }
            Do::In(id, g) => {
                let t = clips.put_in(id, g);
                self.say(t, true)
            }
            Do::Make(id) => self.make(Some(id), clips),
            Do::Edit(id) => match clips.text(id) {
                Some(t) if t.len() < 100_000 => {
                    self.note = None;
                    self.edit = Some((id, Area::new(&t, 13.0, 19.0, true)));
                    self.sel = Some(Act::Area);
                    self.see = true
                }
                Some(_) => self.say("This text is too long to change here.".into(), false),
                None => self.say("This text could not be opened.".into(), false),
            },
            Do::Delete(id) => self.delete(id, clips),
            Do::Load(id) => self.load = clips.get(id).and_then(link),
            Do::Rename(g) => {
                let n = clips.group(g).unwrap_or_default();
                self.naming = Some((g, Text::new(n, 24)))
            }
            Do::DropGroup(g) => {
                let t = clips.drop_group(g);
                self.tab = 0;
                self.say(t, true)
            }
            Do::AllButPinned => {
                let t = clips.delete(|c| !c.pin);
                self.say(t, true)
            }
        }
    }
    pub fn act(&mut self, a: &Act, at: Option<Rect>, clips: &mut Clips, room: Rect) {
        // It is already on its way out.
        if self.just.is_some() {
            return;
        }
        if !matches!(a, Act::Choice(_) | Act::Undo) {
            self.sel = Some(a.clone())
        }
        match a {
            Act::Clip(id) => match &mut self.chosen {
                Some(c) => {
                    if !c.remove(id) {
                        c.insert(*id);
                    }
                    self.note = None
                }
                None => self.run(Do::Copy(*id), clips, room),
            },
            Act::Many(n) => self.many(*n, clips),
            Act::Tool(id, n) => {
                self.sel = Some(Act::Clip(*id));
                if let Some(r) = at {
                    self.menu_at = (r.x, r.y + r.h + 4.0)
                }
                let d = [
                    Do::Pin(*id),
                    Do::Groups(*id),
                    Do::Edit(*id),
                    Do::Delete(*id),
                    Do::Load(*id),
                ];
                self.run(d[*n as usize].clone(), clips, room)
            }
            Act::Tab(g) => {
                self.tab = *g;
                self.scroll = 0.0
            }
            Act::NewTab => self.make(None, clips),
            Act::Pause => {
                clips.pause();
                self.note = None
            }
            Act::Undo => {
                clips.undo();
                self.note = None
            }
            Act::Cancel => {
                self.sel = self.edit.take().map(|e| Act::Clip(e.0));
            }
            Act::Save => self.save(clips),
            Act::Choice(i) => {
                if let Some(m) = self.menu.take() {
                    if let Some((_, d)) = m.rows.into_iter().nth(*i) {
                        self.run(d, clips, room)
                    }
                }
            }
            _ => {}
        }
    }
    fn open(&mut self, of: Act, rows: Vec<(String, Do)>, line: bool, x: f32, y: f32, room: Rect) {
        self.note = None;
        self.menu_at = (x, y);
        let mut m = Menu::new(of, rows, line, x, y, false, room);
        m.at = Some(0);
        self.menu = Some(m)
    }
    pub fn menu_for(&mut self, a: Act, x: f32, y: f32, clips: &mut Clips, room: Rect) {
        if self.page != Tab::Clips {
            return;
        }
        self.keep_name(clips);
        let s = |t: &str| t.to_string();
        let (rows, line) = match a {
            Act::Clip(_) if self.chosen.is_some() => return,
            Act::Clip(id) | Act::Tool(id, _) => {
                let Some(c) = clips.get(id) else { return };
                let mut v = vec![
                    (s("Copy"), Do::Copy(id)),
                    (s(if c.pin { "Unpin" } else { "Pin" }), Do::Pin(id)),
                    (s("Put in a group"), Do::Groups(id)),
                ];
                if matches!(c.thing, Thing::Text(_)) {
                    v.push((s("Edit"), Do::Edit(id)))
                }
                if link(c).is_some() {
                    v.insert(1, (s("Download"), Do::Load(id)))
                }
                v.push((s("Delete"), Do::Delete(id)));
                self.sel = Some(Act::Clip(id));
                (v, true)
            }
            Act::Tab(0) => (
                vec![(s("Delete all except pinned"), Do::AllButPinned)],
                false,
            ),
            Act::Tab(g) => (
                vec![
                    (s("Rename"), Do::Rename(g)),
                    (s("Delete group"), Do::DropGroup(g)),
                ],
                true,
            ),
            _ => return,
        };
        self.open(a, rows, line, x + 2.0, y + 2.0, room)
    }

    // ---- The mouse
    pub fn point(&mut self, a: Option<&Act>) {
        if let (Some(m), Some(Act::Choice(i))) = (&mut self.menu, a) {
            m.at = Some(*i)
        }
    }
    /// True: that was all it meant.
    pub fn press(
        &mut self,
        g: &Gfx,
        hit: Option<&Item>,
        r: Rect,
        x: f32,
        y: f32,
        clips: &mut Clips,
    ) -> bool {
        let act = hit.map(|i| i.act.clone());
        if self.menu.is_some() && !matches!(act, Some(Act::Choice(_))) {
            self.menu = None;
            return true;
        }
        if act != Some(Act::Naming) {
            self.keep_name(clips)
        }
        match (&act, hit) {
            (Some(Act::Search), _) => {
                self.sel = act.clone();
                let mut f = self.field;
                f.x += r.x;
                self.find.press(g, f, 13.0, 400, x)
            }
            (Some(notch::FIELD), Some(i)) => {
                self.sel = act.clone();
                self.due.press(g, notch::field(i.r), 13.5, 400, x)
            }
            (Some(notch::LINK), Some(i)) => {
                self.sel = act.clone();
                self.link.press(g, notch::link_field(i.r), 13.5, 400, x)
            }
            (Some(a), _) if let Some(notch::Press::File(i)) = notch::meaning(a) => self.grab = Some((i, x, y)),
            (Some(Act::Naming), Some(i)) => {
                if let Some((_, t)) = &mut self.naming {
                    t.press(g, inside(i.r), 13.0, 400, x)
                }
            }
            (Some(Act::Area), Some(i)) => {
                if let Some((_, a)) = &mut self.edit {
                    self.sel = act.clone();
                    a.press(g, x - i.r.x, y - i.r.y, false);
                }
            }
            (Some(Act::Clip(id)), Some(i)) if self.chosen.is_none() => {
                self.drag = Some(Drag {
                    id: *id,
                    from: (x, y),
                    live: false,
                });
                self.menu_at = (x - i.r.x, y - i.r.y)
            }
            _ => {}
        }
        false
    }
    /// The mouse moves while a button is down.
    pub fn drag(&mut self, g: &Gfx, x: f32, y: f32, hit: Option<&Item>, r: Rect) -> Carry {
        if let Some((i, fx, fy)) = self.grab {
            if (x - fx).hypot(y - fy) < 6.0 {
                return Carry::No;
            }
            self.grab = None;
            return Carry::File(i);
        }
        let t = self.at(r, |i| *i == Act::Area);
        if let Some((_, a)) = &mut self.edit {
            if a.press(g, x - t.0, y - t.1, true) {
                return Carry::Move;
            }
        }
        let Some(d) = &mut self.drag else {
            return Carry::No;
        };
        if !d.live {
            if (x - d.from.0).hypot(y - d.from.1) < 6.0 {
                return Carry::No;
            }
            d.live = true;
            self.note = None;
            return Carry::Begin(d.id, self.menu_at.0, self.menu_at.1);
        }
        if y > TALL + 12.0 {
            self.over = None;
            return Carry::Out(d.id);
        }
        self.over = hit
            .map(|i| i.act.clone())
            .filter(|a| matches!(a, Act::Tab(1..) | Act::NewTab));
        Carry::Move
    }
    /// Let go.
    pub fn drop(&mut self, clips: &mut Clips, r: Rect) -> Landed {
        self.grab = None;
        if let Some((_, a)) = &mut self.edit {
            a.let_go()
        }
        let Some(d) = self.drag.take().filter(|d| d.live) else {
            return Landed::No;
        };
        let to = self.over.take();
        let Some(to) = to else {
            let (x, y) = self.at(r, |a| *a == Act::Clip(d.id));
            return Landed::Home(x, y);
        };
        let v = self.spots.iter().find(|s| s.0 == to).map(|s| s.1.mid());
        match to {
            Act::Tab(t) => {
                let t = clips.put_in(d.id, t);
                self.say(t, true)
            }
            _ => self.make(Some(d.id), clips),
        }
        let (x, y) = v.unwrap_or((r.x, 0.0));
        Landed::In(x, y)
    }
    /// What you carry is on its way outside, or the drag was given up.
    pub fn give_up(&mut self) -> bool {
        self.over = None;
        self.drag.take_if(|d| d.live).is_some()
    }
    pub fn wheel(&mut self, d: f32, x: f32, y: f32) {
        if self.menu.is_some() || self.page != Tab::Clips {
            return;
        }
        if let Some((_, a)) = &mut self.edit {
            if self.spots.iter().any(|s| s.0 == Act::Area && s.1.has(x, y)) {
                a.scroll += d;
                return;
            }
        }
        if y < HEAD {
            self.names.0 = (self.names.0 + d).clamp(0.0, self.names.1)
        } else {
            self.scroll = (self.scroll + d).clamp(0.0, self.most)
        }
    }

    // ---- The keyboard
    /// Esc: one step back. False: nothing left to go back from.
    pub fn back(&mut self) -> bool {
        if self.menu.take().is_some() || self.give_up() || self.naming.take().is_some() {
            return true;
        }
        if let Some((id, _)) = self.edit.take() {
            self.sel = Some(Act::Clip(id));
            return true;
        }
        if self.sel == Some(Act::Search) && !self.find.s.is_empty() {
            self.find = Text::empty(200);
            return true;
        }
        if self.page == Tab::Time && !self.due.s.is_empty() {
            self.due = Text::empty(200);
            self.bad = "";
            return true;
        }
        if self.page == Tab::Loads && !self.link.s.is_empty() {
            self.link = Text::empty(4000);
            self.link_line = "";
            return true;
        }
        self.chosen.take().is_some()
    }
    pub fn char(&mut self, c: char) {
        let t = c.to_string();
        if self.page == Tab::Time && self.just.is_none() {
            // Space presses the button you are on.
            if self.sel == Some(notch::FIELD) || c != ' ' {
                self.sel = Some(notch::FIELD);
                self.bad = "";
                self.due.put(&t)
            }
        } else if self.page == Tab::Loads && self.just.is_none() {
            if self.sel == Some(notch::LINK) || c != ' ' {
                self.sel = Some(notch::LINK);
                (self.link_line, self.copied) = ("", false);
                self.link.put(&t)
            }
        } else if self.menu.is_some() || self.just.is_some() || self.page != Tab::Clips {
        } else if let Some((_, a)) = &mut self.edit {
            a.put(&t, true)
        } else if let Some((_, n)) = &mut self.naming {
            n.put(&t)
        } else if self.sel == Some(Act::Search) || c != ' ' {
            self.sel = Some(Act::Search);
            self.find.put(&t);
            self.scroll = 0.0
        }
    }
    pub fn key(&mut self, g: &Gfx, k: VIRTUAL_KEY, extra: bool, clips: &mut Clips, room: Rect) {
        if let Some(m) = &mut self.menu {
            match k {
                VK_DOWN => m.step(1),
                VK_UP => m.step(-1),
                VK_TAB => self.menu = None,
                VK_RETURN | VK_SPACE => {
                    if let Some(i) = m.at {
                        self.act(&Act::Choice(i), None, clips, room)
                    }
                }
                _ => {}
            }
            return;
        }
        if let Some((_, a)) = &mut self.edit {
            match k {
                VK_RETURN if extra => self.save(clips),
                VK_TAB => {}
                _ => a.key(g, k, extra),
            }
            return;
        }
        if let Some((_, t)) = &mut self.naming {
            match k {
                VK_RETURN | VK_TAB => self.keep_name(clips),
                _ => {
                    t.key(k, extra);
                }
            }
            return;
        }
        let sel = self.sel.clone();
        if self.page == Tab::Time && sel == Some(notch::FIELD) && !matches!(k, VK_TAB | VK_UP | VK_DOWN) {
            if k == VK_RETURN {
                self.ask = Some(notch::ADD)
            } else if k != VK_SPACE {
                self.bad = "";
                self.due.key(k, extra);
            }
            return;
        }
        if self.page == Tab::Loads && sel == Some(notch::LINK) && !matches!(k, VK_TAB | VK_UP | VK_DOWN) {
            if k == VK_RETURN {
                self.ask = Some(notch::LINK_GO)
            } else if k != VK_SPACE && self.link.key(k, extra) {
                (self.link_line, self.copied) = ("", false);
            }
            return;
        }
        if let (Some(a @ (Act::Volume | Act::Loud(_))), VK_LEFT | VK_RIGHT) = (&sel, k) {
            self.push = Some((a.clone(), if k == VK_LEFT { -2 } else { 2 }));
            return;
        }
        if matches!(k, VK_RETURN | VK_SPACE) && !matches!(sel, None | Some(Act::Search)) {
            self.ask = sel.clone().filter(|a| notch::meaning(a).is_some() || Film::knows(a));
            if self.ask.is_some() {
                return;
            }
        }
        if self.page != Tab::Clips {
            let by = match k {
                VK_TAB if extra => -1,
                VK_LEFT | VK_UP => -1,
                VK_TAB | VK_RIGHT | VK_DOWN => 1,
                _ => return,
            };
            let i = self.spots.iter().position(|s| Some(&s.0) == sel.as_ref());
            let to = i.map_or(0, |i| (i as i32 + by).rem_euclid(self.spots.len() as i32) as usize);
            self.sel = self.spots.get(to).map(|s| s.0.clone());
            return;
        }
        self.fill(clips);
        let first = self.list.first().map(|i| Act::Clip(*i));
        if k == VK_TAB {
            let mut all = vec![Act::Search, Act::Tab(0)];
            all.extend(clips.groups.iter().map(|g| Act::Tab(g.0)));
            all.push(Act::NewTab);
            if self.note.as_ref().is_some_and(|n| n.undo) {
                all.push(Act::Undo)
            }
            all.extend(match &self.chosen {
                Some(c) if c.is_empty() => vec![Act::Many(3), Act::Many(0)],
                Some(_) => vec![Act::Many(2), Act::Many(3), Act::Many(0)],
                None => vec![Act::Many(1), Act::Pause],
            });
            all.extend(match &sel {
                Some(Act::Clip(_)) => sel.clone(),
                _ => first,
            });
            all.push(notch::TALK);
            all.extend(notch::TABS.map(Tab::act));
            let i = all.iter().position(|a| Some(a) == sel.as_ref());
            let to = i.map_or(0, |i| i as i32 + if extra { -1 } else { 1 });
            self.sel = Some(all[to.rem_euclid(all.len() as i32) as usize].clone());
            self.see = true;
            return;
        }
        if sel == Some(Act::Search) {
            match k {
                VK_DOWN => {
                    self.sel = first.or(sel);
                    self.see = true
                }
                VK_RETURN => {
                    if let Some(a) = first {
                        self.act(&a, None, clips, room)
                    }
                }
                _ => {
                    self.find.key(k, extra);
                }
            }
            return;
        }
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let here = match &sel {
            Some(Act::Clip(id)) => self.list.iter().position(|x| x == id),
            _ => None,
        };
        match k {
            VK_LEFT | VK_RIGHT => {
                let to = match here {
                    Some(i) if k == VK_RIGHT => i + 1,
                    Some(i) => i.saturating_sub(1),
                    None => 0,
                };
                if let Some(id) = self.list.get(to) {
                    self.sel = Some(Act::Clip(*id));
                    self.see = true
                }
            }
            VK_UP => self.sel = Some(Act::Search),
            VK_DOWN if here.is_none() => {
                self.sel = first.or(sel);
                self.see = true
            }
            VK_RETURN | VK_SPACE => {
                if let Some(a) = sel {
                    self.act(&a, None, clips, room)
                }
            }
            VK_DELETE if self.chosen.as_ref().is_some_and(|c| !c.is_empty()) => self.many(2, clips),
            VK_DELETE => {
                if let Some(i) = here {
                    self.delete(self.list[i], clips);
                    self.see = true
                }
            }
            VK_APPS => self.menu_key(clips, room),
            VK_F10 if shift => self.menu_key(clips, room),
            _ => {}
        }
    }
    fn menu_key(&mut self, clips: &mut Clips, room: Rect) {
        let Some(a) = self.sel.clone() else { return };
        if let Some((_, r)) = self.spots.iter().find(|s| s.0 == a) {
            let (x, y) = (r.x + 38.0, r.y + r.h.min(38.0));
            self.menu_for(a, x, y, clips, room)
        }
    }
    fn at(&self, r: Rect, f: impl Fn(&Act) -> bool) -> (f32, f32) {
        self.spots
            .iter()
            .find(|s| f(&s.0))
            .map_or((r.x, r.y), |s| (s.1.x, s.1.y))
    }

    // ---- Drawing
    /// `r`: where it will be when it is as big as it gets. `gone`: how far it is on its way back into the pill.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&mut self, p: &mut Page, clips: &Clips, shelf: &Shelf, r: Rect, keys: bool, sees: &Sees, gone: f32) {
        self.fill(clips);
        self.spots.clear();
        let (g, (w, h)) = (p.g, self.size.now());
        let seen = notch::fades(self.turned, p.flow.still) * (1.0 - gone);
        notch::body(g, Rect::new(r.mid().0 - w / 2.0, r.y, w, h), || {
            g.fade(seen, || {
                let x = notch::head(p, self.page, r);
                if self.page == Tab::Clips {
                    self.spots.extend(p.items.iter().map(|i| (i.act.clone(), i.r)));
                    self.head(p, clips, r, x);
                    self.row(p, clips, shelf, r, keys)
                } else {
                    let typed = if self.page == Tab::Loads {
                        (&self.link, self.sel == Some(notch::LINK), self.link_line)
                    } else {
                        (&self.due, self.sel == Some(notch::FIELD), self.bad)
                    };
                    notch::page(p, self.page, sees, typed, self.hang, r);
                    self.spots.extend(p.items.iter().map(|i| (i.act.clone(), i.r)))
                }
            })
        });
        if let Some(m) = &self.menu {
            m.paint(p, LIT)
        }
    }
    fn tab(&mut self, p: &mut Page, a: Act, r: Rect, view: Rect, name: &str, on: bool) {
        let over = self.over.as_ref() == Some(&a);
        self.spots.push((a.clone(), r));
        let Some(s) = seen(r, view) else { return };
        let l = p.item(a.clone(), s, name, Kind::Button);
        let g = p.g;
        if over {
            g.pill(r, 10.0, (0x2B3032, 1.0));
            g.frame(
                Rect::new(r.x - 1.5, r.y - 1.5, r.w + 3.0, r.h + 3.0),
                11.5,
                1.5,
                (WHITE, 0.75),
            )
        } else if on {
            g.pill(r, 10.0, (WHITE, 0.1))
        } else {
            p.light(r, 10.0, l)
        }
        let c = mix(DIM, WHITE, if on || over { 1.0 } else { l });
        if a == Act::NewTab {
            let (x, y) = r.mid();
            g.icon("M10 4.2v11.6M4.2 10h11.6", x, y, 16.0, 1.6, (c, 1.0), false)
        } else {
            g.text(name, inside(r), 13.0, 400, Align::Left, (c, 1.0))
        }
    }
    /// A button that ends at `end`. Gives where the next one ends.
    fn word(&mut self, p: &mut Page, a: Act, (end, y): (f32, f32), t: &str, name: &str, icon: &str) -> f32 {
        let g = p.g;
        let (left, thick) = if icon.is_empty() { (12.0, 500) } else { (36.0, 400) };
        let w = g.width(t, 13.0, thick) + left + 12.0;
        let b = Rect::new(end - w, y + 11.0, w, 32.0);
        let l = p.item(a.clone(), b, name, Kind::Button);
        self.spots.push((a, b));
        p.light(b, 10.0, l);
        let c = if icon.is_empty() {
            WHITE
        } else {
            mix(DIM, WHITE, l)
        };
        if !icon.is_empty() {
            g.icon(icon, b.x + 20.0, b.y + 16.0, 16.0, 1.6, (c, 1.0), false)
        }
        let spot = Rect::new(b.x + left, b.y, w, 32.0);
        g.text(t, spot, 13.0, thick, Align::Left, (c, 1.0));
        b.x - 4.0
    }
    fn head(&mut self, p: &mut Page, clips: &Clips, r: Rect, from: f32) {
        let g = p.g;
        let (x, y) = (r.x, r.y);
        g.fill(Rect::new(from + 8.0, y + 17.0, 1.0, 20.0), (WHITE, 0.14));
        let f = Rect::new(from + 19.0, y + 11.0, 130.0, 32.0);
        self.field = Rect::new(f.x - x, f.y - y, f.w, f.h);
        p.item(Act::Search, f, "Search your clipboard", Kind::Text);
        self.spots.push((Act::Search, f));
        if self.find.s.is_empty() {
            g.text("Search", f, 13.0, 400, Align::Left, (0x8B9290, 1.0))
        }
        let typing = self.edit.is_none() && self.naming.is_none() && self.menu.is_none();
        self.find.paint(
            g,
            f,
            13.0,
            400,
            typing && self.sel == Some(Act::Search),
            GREEN,
        );
        // From the right: the buttons, then the note.
        let mut end = x + r.w - 14.0;
        if let Some(n) = self.chosen.as_ref().map(HashSet::len) {
            end = self.word(p, Act::Many(0), (end, y), "Cancel", "Stop choosing", "");
            let name = "Delete all except pinned";
            end = self.word(p, Act::Many(3), (end, y), "Delete all", name, "");
            if n > 0 {
                let name = format!("Delete the {n} chosen");
                end = self.word(p, Act::Many(2), (end, y), &format!("Delete {n}"), &name, "")
            }
        } else {
            let (word, icon) = if clips.paused {
                ("Resume", "M7 4.8v10.4l8-5.2z")
            } else {
                ("Pause", "M7.2 4.8v10.4M12.8 4.8v10.4")
            };
            let name = format!("{word} the clipboard");
            end = self.word(p, Act::Pause, (end, y), word, &name, icon);
            let name = "Delete all, or choose what to delete";
            end = self.word(p, Act::Many(1), (end, y), "Delete", name, BIN)
        }
        let note = match &self.note {
            Some(n) => n.text.clone(),
            None if self.chosen.as_ref().is_some_and(HashSet::is_empty) => {
                "Click what you want to delete.".into()
            }
            None if self.chosen.is_some() => String::new(),
            None if clips.paused => "New copies are not saved.".into(),
            None => String::new(),
        };
        if self.note.as_ref().is_some_and(|n| n.undo) {
            end = self.word(p, Act::Undo, (end, y), "Undo", "Undo", "")
        }
        if !note.is_empty() {
            let w = g.width(&note, 13.0, 400).min(380.0) + 1.0;
            g.text(
                &note,
                Rect::new(end - w, y, w, HEAD),
                13.0,
                400,
                Align::Left,
                (SOFT, 1.0),
            );
            end -= w + 8.0
        }
        // The groups take what is left.
        let left = f.x + f.w + 8.0;
        let view = Rect::new(left, y, end - left - 4.0, HEAD);
        let mut all: Vec<(Act, String, f32)> = [(0, "All".to_string())]
            .iter()
            .chain(&clips.groups)
            .map(|(id, n)| (Act::Tab(*id), n.clone(), g.width(n, 13.0, 400) + 24.0))
            .collect();
        all.push((Act::NewTab, "New group".into(), 32.0));
        let named = self.naming.as_ref().map(|n| n.0);
        for t in &mut all {
            if named.is_some_and(|n| t.0 == Act::Tab(n)) {
                t.2 = 116.0;
                t.0 = Act::Naming
            }
        }
        let long: f32 = all.iter().map(|t| t.2 + 4.0).sum::<f32>();
        self.names.1 = (long - view.w).max(0.0);
        self.names.0 = self.names.0.clamp(0.0, self.names.1);
        let mut at = view.x + 2.0 - self.names.0;
        let tab = self.tab;
        g.clip(view, || {
            for (a, n, w) in all {
                let b = Rect::new(at, y + 11.0, w, 32.0);
                at += w + 4.0;
                if a == Act::Naming {
                    if let Some(s) = seen(b, view) {
                        p.item(a, s, "Group name", Kind::Text);
                    }
                    g.pill(b, 10.0, (WHITE, 0.12));
                    if let Some((_, t)) = &self.naming {
                        t.paint(g, inside(b), 13.0, 400, true, GREEN)
                    }
                } else {
                    let on = a == Act::Tab(tab);
                    self.tab(p, a, b, view, &n, on)
                }
            }
        })
    }
    fn row(&mut self, p: &mut Page, clips: &Clips, shelf: &Shelf, r: Rect, keys: bool) {
        let g = p.g;
        let view = Rect::new(r.x + 14.0, r.y + HEAD, r.w - 28.0, H);
        if self.list.is_empty() {
            let t = match (self.find.s.trim(), clips.group(self.tab)) {
                ("", Some(n)) => format!("{n} is empty. Drag something onto its name."),
                ("", None) => "Nothing here yet. Copy something and it shows up.".into(),
                (q, _) => format!("Nothing you copied matches “{q}”."),
            };
            let b = Rect::new(view.x + 13.0, view.y + 11.0, view.w - 26.0, 19.0);
            return g.text(&t, b, 13.0, 400, Align::Left, (DIM, 1.0));
        }
        let wide = |id: &u64| match &self.edit {
            Some((e, _)) if e == id => EDIT,
            _ => W,
        };
        let mut spots = vec![];
        let mut x = 0.0;
        for id in &self.list {
            let w = wide(id);
            spots.push((*id, x, w));
            x += w + 8.0
        }
        self.most = (x - 8.0 - view.w).max(0.0);
        if std::mem::take(&mut self.see) {
            let sel = match (&self.sel, &self.edit) {
                (_, Some((id, _))) => Some(*id),
                (Some(Act::Clip(id)), _) => Some(*id),
                _ => None,
            };
            if let Some((_, x, w)) = spots.iter().find(|s| Some(s.0) == sel) {
                self.scroll = self.scroll.max(x + w + 40.0 - view.w).min(x - 40.0)
            }
        }
        self.scroll = self.scroll.clamp(0.0, self.most);
        let now = clips::now();
        g.clip(view, || {
            for (id, x, w) in spots {
                let b = Rect::new(view.x + x - self.scroll, view.y, w, H);
                let (Some(s), Some(c)) = (seen(b, view), clips.get(id)) else {
                    continue;
                };
                self.spots.push((Act::Clip(id), b));
                if self.edit.as_ref().is_some_and(|e| e.0 == id) {
                    self.editor(p, b, view)
                } else {
                    let a = if self.drag.as_ref().is_some_and(|d| d.live && d.id == id) {
                        0.22
                    } else {
                        1.0
                    };
                    g.fade(a, || self.clip(p, clips, c, shelf, b, s, keys, now))
                }
            }
        });
        let sides = [
            (self.scroll > 2.0, view.x, 1.0, 0.0),
            (
                self.scroll < self.most - 2.0,
                view.x + view.w - 40.0,
                0.0,
                1.0,
            ),
        ];
        for (on, x, a, b) in sides {
            if on {
                if let Some(k) = g.linear(
                    (x, 0.0),
                    (x + 40.0, 0.0),
                    &[(0.0, PANEL, a), (1.0, PANEL, b)],
                ) {
                    unsafe { g.dc.FillRectangle(&Rect::new(x, view.y, 40.0, H).d2d(), &k) }
                }
            }
        }
    }
    fn editor(&mut self, p: &mut Page, b: Rect, view: Rect) {
        let g = p.g;
        g.pill(b, 14.0, (LIT, 1.0));
        let t = Rect::new(b.x + 13.0, b.y + 11.0, b.w - 26.0, 81.0);
        self.spots.push((Act::Area, t));
        let on = self.menu.is_none();
        if let Some((_, a)) = &mut self.edit {
            if let Some(s) = seen(t, view) {
                p.item(Act::Area, s, "Edit text", Kind::Text);
            }
            a.paint(g, t, on, GREEN)
        }
        let mut x = b.x + b.w - 4.0;
        for (a, n, w) in [(Act::Save, "Save", 500), (Act::Cancel, "Cancel", 400)] {
            let l = g.width(n, 13.0, w) + 24.0;
            let r = Rect::new(x - l, b.y + H - 31.0, l, 28.0);
            x -= l + 2.0;
            let Some(s) = seen(r, view) else { continue };
            let k = p.item(a.clone(), s, n, Kind::Button);
            p.light(r, 10.0, k);
            let c = if a == Act::Save {
                WHITE
            } else {
                mix(DIM, WHITE, k)
            };
            g.text(n, r, 13.0, w, Align::Center, (c, 1.0))
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn clip(
        &self,
        p: &mut Page,
        clips: &Clips,
        c: &Clip,
        shelf: &Shelf,
        b: Rect,
        s: Rect,
        keys: bool,
        now: u64,
    ) {
        let g = p.g;
        let id = c.id;
        let me = |a: &Option<Act>| matches!(a, Some(Act::Clip(i) | Act::Tool(i, _)) if *i == id);
        let still = self.drag.as_ref().is_some_and(|d| d.live);
        let menu = self.menu.as_ref().is_some_and(|m| m.of == Act::Clip(id));
        let on = !still && (me(&p.hover) || keys && me(&self.sel) || menu);
        let live = clips.live == Some(id);
        let when = if live {
            "Ready to paste".to_string()
        } else {
            clips::when(c.when, now)
        };
        let name = c.name();
        let chosen = self.chosen.as_ref().map(|c| c.contains(&id));
        p.item(
            Act::Clip(id),
            s,
            &format!(
                "{}: {name}, {when}{}{}",
                if chosen.is_some() { "Choose" } else { "Copy" },
                if c.pin { ", pinned" } else { "" },
                if chosen == Some(true) { ", selected" } else { "" }
            ),
            Kind::Button,
        );
        let l = p.flow.at(format!("lit{id}"), on as u8 as f32, 90.0);
        g.pill(b, 14.0, (mix(0x1C2021, LIT, l), 1.0));
        self.body(g, c, shelf, b, 92.0, clips, l);
        let f = Rect::new(b.x, b.y + H - 34.0, b.w, 34.0);
        if chosen == Some(true) {
            let r = Rect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0);
            g.frame(r, 13.0, 1.5, (WHITE, 0.75))
        }
        if on && self.just != Some(id) && chosen.is_none() {
            let mut all = vec![
                (0, if c.pin { "Unpin" } else { "Pin" }, PIN),
                (1, "Put in a group", GROUP),
            ];
            if matches!(c.thing, Thing::Text(_)) {
                all.push((2, "Edit", PEN))
            }
            if link(c).is_some() {
                all.push((4, "Download", crate::load::ICON))
            }
            all.push((3, "Delete", BIN));
            let gap = (b.w - 14.0 - 34.0) / (all.len() - 1) as f32;
            for (i, (n, name, d)) in all.into_iter().enumerate() {
                let r = Rect::new(b.x + 7.0 + i as f32 * gap, f.y + 3.0, 34.0, 28.0);
                let Some(s) = seen(r, s) else { continue };
                let l = p.item(Act::Tool(id, n), s, name, Kind::Button);
                if l > 0.01 {
                    g.pill(r, 9.0, (WHITE, 0.1 * l))
                }
                let (x, y) = r.mid();
                let col = (mix(DIM, WHITE, l), 1.0);
                if n == 0 && c.pin {
                    g.icon(d, x, y, 17.0, 0.0, col, true)
                }
                g.icon(d, x, y, 17.0, 1.5, col, false)
            }
            return;
        }
        let y = f.y + 17.0;
        if let Some(yes) = chosen {
            let r = Rect::new(b.x + 13.0, y - 8.0, 16.0, 16.0);
            if yes {
                g.pill(r, 8.0, (WHITE, 1.0));
                g.icon("M5.6 10.3l3 3 5.8-6.4", b.x + 21.0, y, 16.0, 2.2, (PANEL, 1.0), false)
            } else {
                g.frame(r, 8.0, 1.5, (DIM, 1.0))
            }
        } else if live {
            g.dot(b.x + 21.0, y, 3.0, (GREEN, 1.0))
        } else {
            shelf.draw(
                g,
                &c.from,
                "",
                Rect::new(b.x + 13.0, y - 8.0, 16.0, 16.0),
                0.0,
            )
        }
        g.text(
            &when,
            Rect::new(b.x + 37.0, f.y, b.w - 66.0, f.h),
            12.0,
            400,
            Align::Left,
            (DIM, 1.0),
        );
        if c.pin {
            let x = b.x + b.w - 20.5;
            g.icon(PIN, x, y, 15.0, 0.0, (DIM, 1.0), true);
            g.icon(PIN, x, y, 15.0, 1.5, (DIM, 1.0), false)
        }
    }
    /// The words or the picture of a clip.
    #[allow(clippy::too_many_arguments)]
    fn body(&self, g: &Gfx, c: &Clip, shelf: &Shelf, b: Rect, high: f32, clips: &Clips, lit: f32) {
        let col = (mix(SOFT, WHITE, lit), 1.0);
        match &c.thing {
            Thing::Text(t) => {
                let t: String = t
                    .trim_start_matches(['\r', '\n'])
                    .chars()
                    .filter(|c| *c != '\r')
                    .take(400)
                    .collect();
                g.lines(
                    &t,
                    Rect::new(b.x + 13.0, b.y + 11.0, b.w - 26.0, 76.0),
                    13.0,
                    19.0,
                    col,
                )
            }
            Thing::Picture(..) => match self.small.get(&c.id) {
                Some(Some(p)) => g.cover(p, Rect::new(b.x, b.y, b.w, high), b, 14.0),
                Some(None) => g.lines(
                    "This picture could not be opened.",
                    Rect::new(b.x + 13.0, b.y + 11.0, b.w - 26.0, 76.0),
                    13.0,
                    19.0,
                    col,
                ),
                None => {
                    if self.asked.borrow_mut().insert(c.id) {
                        clips.want(c.id)
                    }
                }
            },
            Thing::Files(f) => {
                shelf.draw(
                    g,
                    &f[0],
                    &c.name(),
                    Rect::new(b.x + 13.0, b.y + 12.0, 32.0, 32.0),
                    lit,
                );
                g.lines(
                    &c.name(),
                    Rect::new(b.x + 13.0, b.y + 51.0, b.w - 26.0, 38.0),
                    13.0,
                    19.0,
                    col,
                )
            }
        }
    }
    /// The thing in your hand, in a little window of its own.
    pub fn ghost(&self, g: &Gfx, id: u64, clips: &Clips, shelf: &Shelf, b: Rect) {
        let Some(c) = clips.get(id) else { return };
        for i in 0..8 {
            let s = i as f32 * 2.0;
            g.pill(
                Rect::new(b.x - s, b.y - s + 8.0, b.w + 2.0 * s, b.h + 2.0 * s),
                14.0 + s,
                (0, 0.05),
            )
        }
        g.pill(b, 14.0, (LIT, 1.0));
        self.body(g, c, shelf, b, H, clips, 1.0);
        g.frame(
            Rect::new(b.x - 1.0, b.y - 1.0, b.w + 2.0, b.h + 2.0),
            15.0,
            1.0,
            (WHITE, 0.14),
        )
    }
}
// ---- Files dragged onto the notch
/// Lets you put files on the shelf. It only reads their names and never moves them.
#[implement(IDropTarget)]
struct Door;
pub fn door() -> IDropTarget {
    Door.into()
}
pub fn open_door(h: HWND) {
    let _ = unsafe { RegisterDragDrop(h, &door()) };
}
impl IDropTarget_Impl for Door_Impl {
    fn DragEnter(&self, o: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        // What you just took off the shelf does not go back on it.
        let link = dropped_link(o.as_ref());
        let files = !tasks::dropped(o).is_empty();
        let linked = !files && link.is_some();
        let ok = !keys::CARRY.load(SeqCst) && (files || linked);
        MAY.set(ok);
        tasks::soft(e, ok);
        if ok {
            push(if linked { Ev::NearLink } else { Ev::Near(true) })
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        tasks::soft(e, MAY.get());
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        push(Ev::Near(false));
        Ok(())
    }
    fn Drop(&self, o: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let link = dropped_link(o.as_ref());
        let mut f = if MAY.get() { tasks::dropped(o) } else { vec![] };
        if f.is_empty() && MAY.get() {
            f.extend(link)
        }
        tasks::soft(e, !f.is_empty());
        push(if f.is_empty() { Ev::Near(false) } else { Ev::Laid(f) });
        Ok(())
    }
}
thread_local! { static MAY: Cell<bool> = const { Cell::new(false) }; }
/// A link dragged out of a browser: it comes as text.
fn dropped_link(o: Option<&IDataObject>) -> Option<String> {
    let f = FORMATETC {
        cfFormat: CF_UNICODETEXT.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    let t = unsafe {
        let mut m = o?.GetData(&f).ok()?;
        let h = m.u.hGlobal;
        let (p, n) = (GlobalLock(h) as *const u16, GlobalSize(h) / 2);
        // Longer than any link is not one.
        let t = (!p.is_null() && n < 4000).then(|| crate::apps::wide(std::slice::from_raw_parts(p, n)));
        let _ = GlobalUnlock(h);
        ReleaseStgMedium(&mut m);
        t?
    };
    What::find(&t).map(|_| t.trim().to_string())
}

/// Carries the thing until you let go. True: you came back to the bar.
pub fn carry(data: &IDataObject, ghost: HWND, hold: (i32, i32), door: RECT) -> bool {
    let back = Rc::new(Cell::new(false));
    let from: IDropSource = Hand {
        ghost,
        hold,
        door,
        back: back.clone(),
    }
    .into();
    let mut e = DROPEFFECT_NONE;
    keys::CARRY.store(true, SeqCst);
    let _ = unsafe { DoDragDrop(data, &from, DROPEFFECT_COPY, &mut e) };
    keys::CARRY.store(false, SeqCst);
    back.get()
}
#[implement(IDropSource)]
struct Hand {
    ghost: HWND,
    hold: (i32, i32),
    door: RECT,
    back: Rc<Cell<bool>>,
}
impl IDropSource_Impl for Hand_Impl {
    fn QueryContinueDrag(&self, esc: BOOL, buttons: MODIFIERKEYS_FLAGS) -> HRESULT {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        let _ = unsafe {
            SetWindowPos(
                self.ghost,
                Some(HWND_TOPMOST),
                p.x - self.hold.0,
                p.y - self.hold.1,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
        if esc.as_bool() || !keys::CARRY.load(SeqCst) {
            return DRAGDROP_S_CANCEL;
        }
        if !buttons.contains(MK_LBUTTON) {
            let _ = unsafe { ShowWindow(self.ghost, SW_HIDE) };
            return DRAGDROP_S_DROP;
        }
        if p.y < self.door.bottom && p.x >= self.door.left && p.x < self.door.right {
            self.back.set(true);
            return DRAGDROP_S_CANCEL;
        }
        S_OK
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}
fn inside(r: Rect) -> Rect {
    Rect::new(r.x + 12.0, r.y, r.w - 23.0, r.h)
}
/// The part of `r` you can see between the ends of a row.
fn seen(r: Rect, v: Rect) -> Option<Rect> {
    let (a, b) = (r.x.max(v.x), (r.x + r.w).min(v.x + v.w));
    (b - a > 5.0).then(|| Rect::new(a, r.y, b - a, r.h))
}
