//! The teleprompter: three lines of your script that move while you talk, right under the webcam or where you put them.
use crate::{
    bar::PEN,
    bits::{self, Area, BIN, List, Note, Text},
    clips,
    gfx::*,
    safety,
    ui::*,
    voice::{DEAF, NONE, Voice},
};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// How wide the box is with small and normal text. With bigger text it grows, up to `ROOM`.
const WIDE: f32 = 440.0;
pub const ROOM: (f32, f32) = (880.0, 344.0);
/// How high it is while you write or choose a script.
const PAGE: f32 = 304.0;
/// One row more: size and speed above the text, or a note under the buttons.
const MORE: f32 = 40.0;
/// The line height that belongs to text of 22.
const LINE: f32 = 32.0;
const SIZES: [f32; 8] = [16.0, 19.0, 22.0, 25.0, 29.0, 33.0, 38.0, 44.0];
const HIDDEN: &str = "M3.4 3.4l13.2 13.2M8.2 5.1A8 8 0 0 1 10 4.9c4.2 0 6.8 3.4 7.7 5.1a13 13 0 0 1-2 2.6M12.9 14.4a7.4 7.4 0 0 1-2.9.7c-4.2 0-6.8-3.4-7.7-5.1a13.4 13.4 0 0 1 3.7-4M8.3 8.4a2.4 2.4 0 0 0 3.4 3.4";
const MIC: &str = "M10 2.6a2.6 2.6 0 0 1 2.6 2.6v3.8a2.6 2.6 0 0 1-5.2 0V5.2A2.6 2.6 0 0 1 10 2.6zM4.7 9.4a5.3 5.3 0 0 0 10.6 0M10 14.7v2.7";
const LIST: &str = "M7.6 5.4h9M7.6 10h9M7.6 14.6h9M3.6 5.4h.1M3.6 10h.1M3.6 14.6h.1";
const FULL: &str = "This could not be saved. Is the disk full?";

// ---- Your speed
/// Letters in a second while you talk, in English and in Urdu.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Pace {
    speed: [f32; 2],
    /// Since the last lesson: where it began, how far the text went by itself, and how long you talked.
    from: f32,
    went: [f32; 2],
    said: f32,
}
impl Pace {
    /// It starts with the speeds of the voice test.
    fn new(s: Option<String>) -> Pace {
        let v: Vec<f32> = s
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .filter(|n| (3.0..45.0).contains(n))
            .collect();
        Pace {
            speed: if let [a, b] = v[..] {
                [a, b]
            } else {
                [17.0, 9.1]
            },
            from: 0.0,
            went: [0.0; 2],
            said: 0.0,
        }
    }
    fn talk(&mut self, dt: f32, urdu: bool) -> f32 {
        let d = self.speed[urdu as usize] * dt;
        self.went[urdu as usize] += d;
        self.said += dt;
        d
    }
    fn begin(&mut self, at: f32) {
        self.from = at;
        self.went = [0.0; 2];
        self.said = 0.0
    }
    /// You moved the text to where you really are. True: it learned something.
    fn learn(&mut self, at: f32) -> bool {
        // Too short to tell how fast you are: wait for more.
        if self.said < 3.0 {
            return false;
        }
        let k = (at - self.from) / (self.went[0] + self.went[1]).max(1.0);
        let i = (self.went[1] > self.went[0]) as usize;
        self.begin(at);
        // Much further or back: you jumped to another place, that says nothing about your speed.
        if !(0.4..2.5).contains(&k) {
            return false;
        }
        self.speed[i] = (self.speed[i] * (1.0 + 0.6 * (k - 1.0))).clamp(4.0, 40.0);
        true
    }
    /// The same speed in words a minute, which says more to people.
    fn words(&self, urdu: bool) -> f32 {
        self.speed[urdu as usize] * 60.0 / WORD[urdu as usize]
    }
    /// To the next ten words a minute.
    fn step(&mut self, urdu: bool, up: bool) {
        let n = self.words(urdu) / 10.0;
        let n = if up {
            (n + 0.05).floor() + 1.0
        } else {
            (n - 0.05).ceil() - 1.0
        };
        self.speed[urdu as usize] = (n * 10.0).clamp(60.0, 400.0) * WORD[urdu as usize] / 60.0
    }
}
/// Letters in a usual word, in English and in Urdu.
const WORD: [f32; 2] = [5.0, 4.0];

struct Word {
    from: usize,
    /// Letters before it, and its own.
    before: f32,
    long: f32,
    urdu: bool,
}
fn words(t: &str) -> impl Iterator<Item = &str> {
    t.split_whitespace()
}
/// The script as it is shown: no empty lines, one space between words.
fn lay(t: &str) -> (String, Vec<Word>) {
    let (mut s, mut v, mut n) = (String::new(), vec![], 0.0);
    for l in t.lines().filter(|l| !l.trim().is_empty()) {
        if !s.is_empty() {
            s.push('\n')
        }
        for (i, w) in words(l).enumerate() {
            if i > 0 {
                s.push(' ')
            }
            let long = w.chars().count() as f32;
            v.push(Word {
                from: s.len(),
                before: n,
                long,
                urdu: rtl(w),
            });
            n += long;
            s += w
        }
    }
    (s, v)
}

// ---- What is kept
/// Text size, which script, and the middle of the box's top edge, as you left them.
fn kept(s: &str) -> (f32, u32, Option<(i32, i32)>) {
    let v: Vec<&str> = s.split_whitespace().collect();
    let at = |i: usize| v.get(i).copied().unwrap_or("");
    let size = at(0).parse().ok().filter(|s| SIZES.contains(s));
    let place = at(2).parse().ok().zip(at(3).parse().ok());
    (size.unwrap_or(22.0), at(1).parse().unwrap_or(0), place)
}
/// A script file: where you were, a tab and the name, and below them the text. The first ones had no name.
fn parse(s: &str) -> (f32, &str, &str) {
    let (head, text) = s.split_once('\n').unwrap_or((s, ""));
    let (at, name) = head.split_once('\t').unwrap_or((head, ""));
    (at.parse().unwrap_or(0.0), name, text)
}
/// What it is called in the list: its name, or else how it begins.
fn title(name: &str, text: &str) -> String {
    let t = words(if name.is_empty() { text } else { name }).take(12);
    let t: String = t.collect::<Vec<_>>().join(" ").chars().take(80).collect();
    if t.is_empty() {
        "Empty script".into()
    } else {
        t
    }
}
enum Back {
    /// You pasted a new script. The number is the one before it.
    New(u32),
    /// You deleted this one.
    Gone(u32, Vec<u8>),
}

pub struct Prompter {
    dir: PathBuf,
    id: u32,
    name: Text,
    script: String,
    shown: String,
    words: Vec<Word>,
    /// Where you are, in letters.
    at: f32,
    /// How far the text has moved up.
    y: f32,
    last: Instant,
    block: Option<Block>,
    /// The top of each line and its first word.
    lines: Vec<(f32, usize)>,
    pub edit: Option<Area>,
    before: String,
    /// The list of your scripts is open.
    choosing: bool,
    all: Vec<(u32, String)>,
    list: List,
    /// The row with text size and speed is open.
    looks: bool,
    size: f32,
    /// The middle of its top edge, in the screen's own dots. None: under the webcam.
    pub place: Option<(i32, i32)>,
    voice: Option<Voice>,
    talking: bool,
    heard: Instant,
    pace: Pace,
    turned: Option<Instant>,
    note: Option<Note>,
    undo: Option<Back>,
    high: (f32, f32, Instant),
    broad: f32,
    /// The mouse is on it, and the keyboard is in it.
    pub near: bool,
    pub typing: bool,
    pub sel: Option<Act>,
    pub keys: bool,
    wheel: f32,
    dirty: Option<Instant>,
    /// Windows keeps it out of what others see.
    hidden: bool,
    still: bool,
}
impl Prompter {
    pub fn new(hidden: bool, still: bool) -> Prompter {
        Prompter::with(safety::mine(), hidden, still)
    }
    fn with(dir: PathBuf, hidden: bool, still: bool) -> Prompter {
        let now = Instant::now();
        let read = |n: &str| fs::read_to_string(dir.join(n)).ok();
        let (size, id, place) = kept(&read("prompter.txt").unwrap_or_default());
        let mut p = Prompter {
            pace: Pace::new(read("speeds.txt")),
            dir,
            id,
            name: Text::empty(40),
            script: String::new(),
            shown: String::new(),
            words: vec![],
            at: 0.0,
            y: 0.0,
            last: now,
            block: None,
            lines: vec![],
            edit: None,
            before: String::new(),
            choosing: false,
            all: vec![],
            list: List::default(),
            looks: false,
            size,
            place,
            voice: None,
            talking: false,
            heard: now,
            turned: None,
            note: None,
            undo: None,
            high: (0.0, 0.0, now),
            broad: 0.0,
            near: false,
            typing: true,
            sel: None,
            keys: false,
            wheel: 0.0,
            dirty: None,
            hidden,
            still,
        };
        let all = p.ids();
        p.open(match all.last() {
            Some(last) if !all.contains(&id) => *last,
            _ => id,
        });
        p.tall();
        p
    }
    fn file(&self, id: u32) -> PathBuf {
        self.dir.join(if id == 0 {
            "script.bin".into()
        } else {
            format!("script-{id}.bin")
        })
    }
    /// Every script there is, the oldest first.
    fn ids(&self) -> Vec<u32> {
        let id = |n: &str| match n {
            "script.bin" => Some(0),
            n => n
                .strip_prefix("script-")?
                .strip_suffix(".bin")?
                .parse()
                .ok(),
        };
        let mut v: Vec<u32> = (fs::read_dir(&self.dir).into_iter().flatten().flatten())
            .filter_map(|e| id(e.file_name().to_str()?))
            .collect();
        v.sort();
        v
    }
    /// Takes a script from the disk. A number without a file is an empty page.
    fn open(&mut self, id: u32) {
        let f = self.file(id);
        let s = clips::read(&f).and_then(|b| String::from_utf8(b).ok());
        let bad = s.is_none() && f.exists();
        let s = s.unwrap_or_default();
        let (at, name, text) = parse(&s);
        self.name = Text::new(name, 40);
        self.script = text.into();
        self.edit = None;
        self.choosing = false;
        self.sel = None;
        self.dirty = None;
        self.lay(at);
        if self.words.is_empty() {
            self.open_edit()
        }
        if bad {
            // Kept, in case it can be opened again some day.
            let _ = fs::rename(&f, f.with_extension("bad"));
            self.say("This script could not be opened.")
        }
        if id != self.id {
            self.id = id;
            self.keep()
        }
    }
    fn lay(&mut self, at: f32) {
        (self.shown, self.words) = lay(&self.script);
        self.at = at.clamp(0.0, self.long());
        self.block = None
    }
    fn long(&self) -> f32 {
        self.words.last().map_or(0.0, |w| w.before + w.long)
    }
    fn word(&self) -> usize {
        self.words
            .partition_point(|w| w.before + w.long <= self.at + 0.01)
    }
    fn urdu(&self) -> bool {
        let here = self.words.get(self.word()).or(self.words.last());
        here.is_some_and(|w| w.urdu)
    }
    /// False: it could not be written. It says so, tries again soon, and no other script may take its place until then.
    fn save(&mut self) -> bool {
        self.dirty = None;
        let t = self.edit.as_ref().map_or(&self.script, |a| &a.t.s);
        let name = words(&self.name.s).collect::<Vec<_>>().join(" ");
        let f = self.file(self.id);
        let done = if !name.is_empty() || !t.trim().is_empty() {
            let _ = fs::create_dir_all(&self.dir);
            clips::write(&f, format!("{}\t{name}\n{t}", self.at).as_bytes())
        } else if f.exists() {
            // You emptied it: no empty script stays in the list.
            fs::remove_file(f)
        } else {
            Ok(())
        };
        if done.is_err() {
            self.say(FULL);
            self.dirty = Some(Instant::now())
        }
        done.is_ok()
    }
    /// Remembers the text size, the script and the place.
    pub fn keep(&mut self) {
        let at = self
            .place
            .map_or(String::new(), |p| format!(" {} {}", p.0, p.1));
        let s = format!("{} {}{at}", self.size, self.id);
        if bits::save_to(&self.dir.join("prompter.txt"), &s).is_err() {
            self.say(FULL)
        }
    }
    fn keep_pace(&self) {
        let [a, b] = self.pace.speed;
        let _ = fs::write(self.dir.join("speeds.txt"), format!("{a} {b}"));
    }
    fn say(&mut self, t: &str) {
        self.note = Note::new(t.into(), false);
        self.undo = None
    }
    fn blank(&self) -> bool {
        self.edit.as_ref().is_some_and(|a| a.t.s.trim().is_empty())
    }

    // ---- Changes
    fn open_edit(&mut self) {
        self.stop();
        self.before = words(&self.shown)
            .take(self.word())
            .collect::<Vec<_>>()
            .join(" ");
        self.edit = Some(Area::new(&self.script, 15.0, 24.0, false));
        self.choosing = false;
        self.note = None;
        self.sel = None
    }
    /// False: there is no text yet, so there is nothing to go back to.
    fn done(&mut self) -> bool {
        let Some(a) = self.edit.take_if(|a| !a.t.s.trim().is_empty()) else {
            return false;
        };
        self.script = a.t.s;
        // It keeps your place when nothing before it changed.
        let all = words(&self.script).collect::<Vec<_>>().join(" ");
        let at = if all.starts_with(&self.before) {
            self.at
        } else {
            0.0
        };
        self.lay(at);
        self.sel = None;
        self.save();
        true
    }
    /// The list of your scripts. One that cannot be read is not in it, and stays on the disk.
    fn choose(&mut self) {
        self.note = None;
        self.stop();
        if !self.done() && self.edit.is_some() && self.save() {
            // You left it empty, so there is nothing behind the list.
            self.edit = None;
            self.script.clear();
            self.lay(0.0)
        }
        if self.dirty.is_some() && !self.save() {
            return;
        }
        let one = |id| {
            let s = String::from_utf8(clips::read(&self.file(id))?).ok()?;
            let (_, name, text) = parse(&s);
            Some((id, title(name, text)))
        };
        self.all = self.ids().into_iter().filter_map(one).collect();
        self.choosing = true;
        self.sel = (!self.words.is_empty()).then(|| Act::Read(self.id))
    }
    /// Begins a new script. The one you had stays in the list.
    fn begin(&mut self, text: String) {
        self.stop();
        self.note = None;
        self.undo = None;
        if !self.save() {
            return;
        }
        self.id = self.ids().last().map_or(0, |i| i + 1);
        self.keep();
        self.name = Text::empty(40);
        self.script = text;
        self.choosing = false;
        self.lay(0.0);
        if self.words.is_empty() {
            self.open_edit()
        } else {
            self.save();
        }
    }
    fn paste(&mut self) {
        let Some(t) = bits::copied().filter(|t| !t.trim().is_empty()) else {
            return;
        };
        let old = self.id;
        self.begin(t.replace("\r\n", "\n"));
        if self.dirty.is_none() {
            self.undo = Some(Back::New(old));
            self.note = Note::new("New script. The old one is in your list.".into(), true)
        }
    }
    fn toss(&mut self, id: u32) {
        let f = self.file(id);
        // Only what can be brought back is deleted.
        let Some(raw) = clips::read(&f).filter(|_| fs::remove_file(&f).is_ok()) else {
            return self.say("This script could not be deleted.");
        };
        if id == self.id {
            // Another one takes its place, or an empty page with a number of its own.
            self.open(self.ids().last().copied().unwrap_or(id + 1))
        }
        if self.edit.is_none() {
            self.choose()
        }
        self.undo = Some(Back::Gone(id, raw));
        self.note = Note::new("Script deleted.".into(), true)
    }
    fn undo(&mut self) {
        self.note = None;
        match self.undo.take() {
            Some(Back::New(old)) => {
                let _ = fs::remove_file(self.file(self.id));
                self.open(old)
            }
            Some(Back::Gone(id, raw)) => {
                if clips::write(&self.file(id), &raw).is_err() {
                    self.say(FULL)
                } else if self.choosing {
                    self.choose()
                } else if self.save() {
                    self.open(id)
                }
            }
            None => {}
        }
    }
    pub fn live(&self) -> bool {
        self.voice.is_some()
    }
    pub fn stop(&mut self) {
        if self.voice.take().is_some() {
            self.talking = false;
            self.save();
        }
    }
    /// True: it follows you now.
    fn follow(&mut self, muted: bool, tell: isize) -> bool {
        if self.live() {
            self.stop();
            return false;
        }
        if muted {
            self.say("Your microphone is muted in the strip.");
            return false;
        }
        self.voice = Voice::start(tell, NEWS);
        if self.voice.is_none() {
            self.say("The microphone did not open.");
            return false;
        }
        if self.at >= self.long() {
            self.at = 0.0
        }
        self.pace.begin(self.at);
        self.heard = Instant::now();
        self.last = Instant::now();
        self.note = None;
        true
    }
    pub fn muted(&mut self) {
        if self.live() {
            self.stop();
            self.say("Your microphone is muted in the strip.")
        }
    }
    /// You chose another place yourself.
    fn jump(&mut self, at: f32) {
        self.at = at;
        self.pace.begin(at);
        self.dirty = Some(Instant::now())
    }
    fn line(&self) -> usize {
        let w = self.word();
        self.lines.partition_point(|l| l.1 <= w).saturating_sub(1)
    }
    fn letters(&self, word: usize) -> f32 {
        self.words.get(word).map_or(self.long(), |w| w.before)
    }
    fn step(&mut self, n: i32) {
        let (k, last) = (self.line() as i32, self.lines.len() as i32 - 1);
        if last < 0 {
            return;
        }
        let to = (k + n).clamp(0, last) as usize;
        self.at = self.letters(self.lines[to].1);
        self.turned = Some(Instant::now());
        self.dirty = self.turned
    }
    fn next_size(&self, up: bool) -> Option<f32> {
        let i = SIZES.iter().position(|s| *s == self.size)?;
        let to = if up { i + 1 } else { i.checked_sub(1)? };
        SIZES.get(to).copied()
    }
    /// Gives true when it should close.
    pub fn act(&mut self, a: &Act, muted: bool, tell: isize) -> bool {
        match a {
            Act::Follow => {
                self.follow(muted, tell);
            }
            Act::Script => self.open_edit(),
            Act::Done => {
                self.back();
            }
            Act::Scripts => self.choose(),
            Act::Read(id) if *id == self.id && !self.words.is_empty() => {
                self.back();
            }
            Act::Read(id) => self.open(*id),
            Act::NewScript => self.begin(String::new()),
            Act::Toss(id) => self.toss(*id),
            Act::Looks => self.looks = !self.looks,
            Act::Size(up) => {
                if let Some(s) = self.next_size(*up) {
                    self.size = s;
                    self.block = None;
                    self.keep()
                }
            }
            Act::Speed(up) => {
                self.pace.step(self.urdu(), *up);
                self.pace.begin(self.at);
                self.keep_pace()
            }
            Act::Undo => self.undo(),
            Act::Shut => return true,
            _ => {}
        }
        false
    }
    /// The mouse went down on the text or on the name. `on`: it is held and moves.
    pub fn press(&mut self, g: &Gfx, a: &Act, r: Rect, x: f32, y: f32, on: bool) {
        if *a == Act::Title {
            if !on {
                self.sel = Some(Act::Title);
                self.name.press(g, name_at(r), 15.0, 500, x)
            }
            return;
        }
        if let Some(a) = &mut self.edit {
            if !on {
                self.sel = None
            }
            let t = text_at(r);
            a.press(g, x - t.x, y - t.y, on);
            return;
        }
        let Some(b) = self.block.as_ref().filter(|_| !on) else {
            return;
        };
        let i = b.find(x - r.x - 28.0, y - r.y - 20.0 - self.top() + self.y);
        let w = self
            .words
            .partition_point(|w| w.from <= i)
            .saturating_sub(1);
        self.jump(self.letters(w))
    }
    pub fn let_go(&mut self) {
        if let Some(a) = &mut self.edit {
            a.let_go()
        }
    }
    pub fn wheel(&mut self, n: f32) {
        if self.choosing {
            return self.list.move_by(-n * 60.0);
        }
        if let Some(a) = &mut self.edit {
            a.scroll -= n * 60.0;
            return;
        }
        self.wheel += n;
        if self.wheel.abs() >= 0.5 {
            self.step(-self.wheel.signum() as i32);
            self.wheel = 0.0
        }
    }
    pub fn char(&mut self, c: char) {
        match (&self.sel, &mut self.edit) {
            (Some(Act::Title), Some(_)) => self.name.put(&c.to_string()),
            (None, Some(a)) => a.put(&c.to_string(), true),
            _ => return,
        }
        self.dirty = Some(Instant::now())
    }
    /// Esc: one step back. True: there is none, so it should close.
    pub fn back(&mut self) -> bool {
        if self.choosing {
            // Behind the list is an empty page, when you chose nothing for it.
            self.choosing = self.words.is_empty();
            self.sel = None;
            return self.choosing;
        }
        if self.done() {
            return false;
        }
        let more = self.edit.is_some() && self.ids().iter().any(|i| *i != self.id);
        if more {
            self.choose()
        }
        !more
    }
    /// `all`: what can be used now, from top to bottom.
    pub fn key(&mut self, g: &Gfx, k: VIRTUAL_KEY, extra: bool, all: &[Act]) -> Option<Act> {
        self.keys = true;
        if k == VK_TAB {
            // None is the text itself.
            let of = |a: &Act| (*a != Act::Area).then(|| a.clone());
            let all: Vec<Option<Act>> = all.iter().map(of).collect();
            let i = all.iter().position(|a| *a == self.sel);
            let to = i.map_or(0, |i| i as i32 + if extra { -1 } else { 1 });
            self.sel = all
                .get(to.rem_euclid(all.len().max(1) as i32) as usize)?
                .clone();
            return None;
        }
        if self.sel == Some(Act::Title) {
            if k == VK_RETURN {
                self.sel = None
            } else if self.name.key(k, extra) {
                self.dirty = Some(Instant::now())
            }
            return None;
        }
        if let (true, VK_UP | VK_DOWN) = (self.choosing, k) {
            let by = if k == VK_UP { -1.0 } else { 1.0 };
            if let Some(a) = self.list.nearest(self.sel.as_ref(), 0.0, by) {
                self.list.reveal(&a);
                self.sel = Some(a)
            }
            return None;
        }
        if let (Some(a), VK_RETURN | VK_SPACE) = (&self.sel, k) {
            return Some(a.clone());
        }
        if let Some(a) = &mut self.edit {
            if self.sel.is_none() {
                let old = a.t.s.len();
                a.key(g, k, extra);
                if a.t.s.len() != old || k == VK_Z {
                    self.dirty = Some(Instant::now())
                }
            }
            return None;
        }
        match k {
            _ if self.choosing => {}
            VK_UP => self.step(-1),
            VK_DOWN => self.step(1),
            VK_SPACE => return Some(Act::Follow),
            VK_V if extra => self.paste(),
            _ => {}
        }
        None
    }

    // ---- Time and size
    fn line_high(&self) -> f32 {
        self.size / 22.0 * LINE
    }
    fn page(&self) -> bool {
        self.edit.is_some() || self.choosing
    }
    pub fn wide(&self) -> f32 {
        if self.page() {
            WIDE
        } else {
            (self.size / 22.0 * WIDE).max(WIDE)
        }
    }
    /// You talk and the mouse is somewhere else: only the text is there.
    fn bare(&self) -> bool {
        self.live() && !self.near
    }
    fn slim(&self) -> f32 {
        25.0 + 3.0 * self.line_high()
    }
    fn calm(&self) -> f32 {
        72.0 + 3.0 * self.line_high()
    }
    /// How far size and speed push the text down. They stand above it, so they stay under the mouse while the text grows.
    fn top(&self) -> f32 {
        if self.looks && !self.page() && !self.bare() {
            MORE
        } else {
            0.0
        }
    }
    fn want(&self) -> f32 {
        if self.page() {
            PAGE
        } else if self.bare() {
            self.slim()
        } else {
            self.calm() + self.top() + if self.note.is_some() { MORE } else { 0.0 }
        }
    }
    fn tall(&mut self) -> f32 {
        let (want, wide) = (self.want(), self.wide());
        if wide != self.broad {
            // The new width is there at once, so the height is too.
            self.broad = wide;
            self.high = (want, want, Instant::now())
        }
        let (a, b, t) = self.high;
        let part = if self.still {
            1.0
        } else {
            t.elapsed().as_secs_f32() / 0.2
        };
        let now = a + (b - a) * ease([0.2, 0.0, 0.0, 1.0], part);
        if want != b {
            self.high = (now, want, Instant::now())
        } else if part >= 1.0 {
            // It is there, so the window needs no more room than this.
            self.high.0 = b
        }
        now
    }
    /// How much of the window is there for the mouse.
    pub fn room(&self) -> f32 {
        self.high.0.max(self.high.1).max(self.want())
    }
    /// The line you read glides from the second row to the first, so your eyes stay under the webcam.
    fn goal(&self) -> f32 {
        let k = self.line();
        let Some(l) = self.lines.get(k) else {
            return 0.0;
        };
        if self.still {
            return l.0;
        }
        let line = self.line_high();
        let next = self.lines.get(k + 1);
        let (a, b) = (
            self.letters(l.1),
            next.map_or(self.long(), |n| self.letters(n.1)),
        );
        let part = ((self.at - a) / (b - a).max(1.0)).clamp(0.0, 1.0);
        (l.0 - line + next.map_or(line, |n| n.0 - l.0) * part).max(0.0)
    }
    pub fn moving(&self) -> bool {
        self.talking
            || self.high.0 != self.high.1
            || !self.page() && (self.goal() - self.y).abs() > 0.2
            || self.high.1 != self.want()
    }
    pub fn wake(&self) -> Option<Instant> {
        let ms = Duration::from_millis;
        let blink = match (&self.sel, &self.edit) {
            (Some(Act::Title), _) => Some(self.name.blink()),
            (None, Some(a)) => Some(a.t.blink()),
            _ => None,
        };
        [
            blink.filter(|_| self.typing),
            self.note.as_ref().map(|n| n.until),
            self.dirty.map(|t| t + ms(1500)),
            self.turned.map(|t| t + ms(1200)),
            self.voice.as_ref().map(|_| Instant::now() + ms(250)),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    /// Moves everything on by the time that passed.
    pub fn tick(&mut self) {
        let dt = self.last.elapsed().as_secs_f32().min(0.3);
        self.last = Instant::now();
        let old = |t: Option<Instant>, ms| t.is_some_and(|t| t.elapsed().as_millis() >= ms);
        while let Some(v) = self.voice.as_ref().and_then(|v| v.news.try_recv().ok()) {
            if v >= NONE {
                self.stop();
                self.say(if v == DEAF {
                    "The microphone did not open. Is another program using it?"
                } else {
                    "No microphone is connected."
                });
                break;
            }
            self.talking = v > 0;
            if v > 0 {
                self.heard = Instant::now()
            }
        }
        if self.talking {
            let urdu = self.urdu();
            self.at = (self.at + self.pace.talk(dt, urdu)).min(self.long())
        }
        if self.live() && self.at >= self.long() && self.heard.elapsed().as_secs() >= 4 {
            self.at = 0.0;
            self.stop()
        }
        if old(self.turned, 1200) {
            self.turned = None;
            if self.live() && self.pace.learn(self.at) {
                self.keep_pace()
            }
        }
        if old(self.dirty, 1500) {
            self.save();
        }
        self.note.take_if(|n| n.until <= Instant::now());
        // Undo goes away together with its note.
        if !self.note.as_ref().is_some_and(|n| n.undo) {
            self.undo = None
        }
        let d = self.goal() - self.y;
        self.y += if self.still || d.abs() < 0.2 {
            d
        } else {
            d * (1.0 - (-dt / 0.11).exp())
        };
        self.tall();
    }

    // ---- Drawing
    /// `hangs`: it touches the top of the screen, so its upper corners are out of sight.
    pub fn paint(&mut self, p: &mut Page, r: Rect, light: f32, hangs: bool) {
        let g = p.g;
        let h = self.tall();
        let b = Rect::new(r.x, r.y, r.w, h);
        let up = 30.0 * p.flow.at("hangs".into(), hangs as u8 as f32, 140.0);
        let top = p.flow.at("looks".into(), self.top(), 140.0);
        g.panel(Rect::new(b.x, b.y - up, b.w, h + up), 20.0, light);
        g.clip(b, || {
            if self.choosing {
                self.paint_list(p, b)
            } else if self.edit.is_some() {
                self.paint_edit(p, b)
            } else {
                self.paint_text(p, b, top)
            }
            if self.page() {
                return self.row(p, b, b.y + PAGE - 52.0);
            }
            if top > 1.0 {
                g.fade(top / MORE, || self.paint_looks(p, b))
            }
            let (slim, calm) = (self.slim() + top, self.calm() + top);
            let y = b.y + calm - 52.0;
            if h > slim + 1.0 {
                g.fade(((h - slim) / 40.0).min(1.0), || self.row(p, b, y))
            }
            if h > calm + 1.0 {
                g.fade(((h - calm) / MORE).min(1.0), || {
                    self.paint_note(p, b.x + 28.0, b.x + b.w - 20.0, y + 61.0)
                })
            }
        });
        let eye = (b.x + b.w / 2.0, b.y + 10.0);
        if self.talking && !self.still {
            let s = 0.55 + 0.45 * (self.at * 0.55).sin().abs();
            g.dot(eye.0, eye.1, 8.0 * s, (GREEN, 0.28))
        }
        let c = if self.live() { GREEN } else { 0x5C6462 };
        g.dot(eye.0, eye.1, 3.0, (c, 1.0));
        if let Some(i) = self
            .sel
            .as_ref()
            .filter(|_| self.keys && self.typing)
            .and_then(|s| p.items.iter().find(|i| i.act == *s))
        {
            for (o, c) in [(2.0, PANEL), (4.0, INK)] {
                g.frame(
                    Rect::new(i.r.x - o, i.r.y - o, i.r.w + 2.0 * o, i.r.h + 2.0 * o),
                    if i.act == Act::Follow { 18.0 } else { 11.0 } + o,
                    2.0,
                    (c, 1.0),
                )
            }
        }
    }
    fn paint_text(&mut self, p: &mut Page, b: Rect, top: f32) {
        let g = p.g;
        let (new, line) = (self.block.is_none(), self.line_high());
        let (shown, w, size) = (&self.shown, b.w - 56.0, self.size);
        let k = self
            .block
            .get_or_insert_with(|| g.block(shown, w, size, line));
        if new {
            self.lines.clear();
            for (i, w) in self.words.iter().enumerate() {
                let y = k.place(w.from).1;
                if self.lines.last().is_none_or(|l| y > l.0 + 1.0) {
                    self.lines.push((y, i))
                }
            }
            self.y = self.goal()
        }
        let now = self.word();
        let to = self.words.get(now).map_or(self.shown.len(), |w| w.from);
        let first = self.lines.get(self.line()).map_or(0, |l| l.1);
        let last = self
            .lines
            .get(self.line() + 1)
            .map_or(self.words.len(), |l| l.1);
        let said: Vec<&str> = words(&self.shown).skip(first).take(last - first).collect();
        let view = Rect::new(b.x, b.y + 20.0 + top, b.w, 3.0 * line);
        p.item(
            Act::Area,
            view,
            &format!("Your script: {}", said.join(" ")),
            Kind::Text,
        );
        let y = self.y;
        if let Some(k) = &mut self.block {
            k.said(to);
            g.clip(view, || {
                k.paint(g, b.x + 28.0, view.y - y, view, (INK, 1.0))
            })
        }
        let shade = |y: f32, h: f32, stops: &[(f32, u32, f32)]| {
            if let Some(k) = g.linear((0.0, y), (0.0, y + h), stops) {
                unsafe {
                    g.dc.FillRectangle(&Rect::new(b.x + 1.5, y, b.w - 3.0, h).d2d(), &k)
                }
            }
        };
        let k = line / LINE;
        shade(view.y, 7.0 * k, &[(0.0, PANEL, 1.0), (1.0, PANEL, 0.0)]);
        shade(
            view.y + 62.0 * k,
            34.0 * k,
            &[
                (0.0, PANEL, 0.0),
                (22.0 / 34.0, PANEL, 0.45),
                (1.0, PANEL, 1.0),
            ],
        )
    }
    fn paint_edit(&mut self, p: &mut Page, b: Rect) {
        let g = p.g;
        let hint = |t: &str, r: Rect, weight| g.text(t, r, 15.0, weight, Align::Left, (REST, 1.0));
        let r = name_at(b);
        p.item(
            Act::Title,
            Rect::new(r.x - 10.0, r.y, r.w + 20.0, r.h),
            &format!("Name of this script, {}", self.name.s),
            Kind::Text,
        );
        let on = self.typing && self.sel == Some(Act::Title);
        if self.name.s.is_empty() {
            hint("Name", r, 500)
        }
        self.name.paint(g, r, 15.0, 500, on, GREEN);
        let on = self.typing && self.sel.is_none();
        let Some(a) = &mut self.edit else { return };
        let r = text_at(b);
        p.item(Act::Area, r, "Your script", Kind::Text);
        if a.t.s.is_empty() {
            let first = Rect::new(r.x, r.y, r.w, 24.0);
            hint("Paste your notes or script here.", first, 400)
        }
        a.paint(g, r, on, GREEN);
        g.fade_ends(r, a.scroll > 1.0, a.below > 1.0, PANEL)
    }
    fn paint_list(&mut self, p: &mut Page, b: Rect) {
        let g = p.g;
        let v = Rect::new(b.x, b.y + 22.0, b.w, PAGE - 76.0);
        let list = &mut self.list;
        list.view = v;
        list.high = self.all.len() as f32 * 40.0;
        list.move_by(0.0);
        list.spots.clear();
        if self.all.is_empty() {
            let r = Rect::new(v.x + 28.0, v.y, v.w - 56.0, 40.0);
            g.text("No scripts yet.", r, 13.5, 400, Align::Left, (DIM, 1.0))
        }
        p.clip = Some(v);
        g.clip(v, || {
            for (i, (id, name)) in self.all.iter().enumerate() {
                let spot = Rect::new(14.0, i as f32 * 40.0, b.w - 28.0, 40.0);
                let r = Rect::new(v.x + spot.x, v.y + spot.y - list.scroll, spot.w, spot.h);
                list.spots.push((Act::Read(*id), spot));
                let here = *id == self.id;
                let say = format!("{name}{}", if here { ", open now" } else { "" });
                let l = p.item(
                    Act::Read(*id),
                    Rect::new(r.x, r.y, r.w - 42.0, r.h),
                    &say,
                    Kind::Button,
                );
                p.light(Rect::new(r.x, r.y, r.w - 42.0, r.h), 12.0, l);
                if here {
                    g.dot(r.x + 7.0, r.y + 20.0, 2.0, (GREEN, 1.0))
                }
                g.text(
                    name,
                    Rect::new(r.x + 16.0, r.y, r.w - 68.0, r.h),
                    13.5,
                    400,
                    Align::Left,
                    (mix(SOFT, WHITE, l), 1.0),
                );
                let t = Rect::new(r.x + r.w - 38.0, r.y + 2.0, 36.0, 36.0);
                let l = p.item(Act::Toss(*id), t, &format!("Delete {name}"), Kind::Button);
                p.light(t, 12.0, l);
                g.icon(
                    BIN,
                    t.x + 18.0,
                    t.y + 18.0,
                    18.0,
                    1.5,
                    (mix(REST, WHITE, l), 1.0),
                    false,
                )
            }
        });
        p.clip = None;
        let (up, down) = (list.scroll > 2.0, list.scroll < list.most() - 2.0);
        g.fade_ends(v, up, down, PANEL)
    }
    /// A button with a word on it. Gives how wide it is.
    fn button(p: &mut Page, a: Act, name: &str, x: f32, mid: f32) -> f32 {
        let r = Rect::new(x, mid - 16.0, p.g.width(name, 13.0, 500) + 24.0, 32.0);
        let l = p.item(a, r, name, Kind::Button);
        if l > 0.01 {
            p.g.pill(r, 10.0, (WHITE, 0.1 * l))
        }
        p.g.text(name, r, 13.0, 500, Align::Center, (WHITE, 1.0));
        r.w
    }
    /// What it has to say, with Undo behind it.
    fn paint_note(&self, p: &mut Page, x: f32, end: f32, mid: f32) {
        let Some(n) = &self.note else { return };
        let g = p.g;
        let undo = if self.undo.is_some() { 64.0 } else { 0.0 };
        let r = Rect::new(x, mid - 24.0, end - x - undo, 48.0);
        g.text(&n.text, r, 13.0, 400, Align::Left, (DIM, 1.0));
        if self.undo.is_some() {
            let w = g.width(&n.text, 13.0, 400).min(r.w);
            Self::button(p, Act::Undo, "Undo", x + w + 4.0, mid);
        }
    }
    /// The buttons, from left to right.
    fn row(&mut self, p: &mut Page, b: Rect, y: f32) {
        let g = p.g;
        let (page, mid) = (self.page(), y + 24.0);
        let mut x = b.x + 14.0;
        if self.choosing {
            x += Self::button(p, Act::NewScript, "New script", x + 2.0, mid) + 10.0
        } else if page {
            x += 14.0
        } else {
            let live = self.live();
            let r = Rect::new(x, mid - 18.0, 36.0, 36.0);
            let name = if live {
                "Stop following my voice"
            } else {
                "Follow my voice"
            };
            let l = p.item(Act::Follow, r, name, Kind::Button);
            let k = 20.0 * p.pressed(&Act::Follow);
            let (back, c) = if live {
                ((WHITE, 0.1 + 0.05 * l), GREEN)
            } else {
                ((mix(INK, WHITE, l), 1.0), PANEL)
            };
            g.pill(r, 18.0, back);
            g.icon(MIC, r.x + 18.0, mid, k, 1.5, (c, 1.0), false);
            x += 44.0
        }
        let mut tools = vec![];
        if !page {
            tools.push((Act::Looks, "Text size and speed", ""))
        }
        if !self.choosing {
            tools.push((Act::Scripts, "Your scripts", LIST))
        }
        if !page {
            tools.push((Act::Script, "Edit the script", PEN))
        }
        let shut = "M5.5 5.5l9 9M14.5 5.5l-9 9";
        tools.push((Act::Shut, "Close the teleprompter", shut));
        let back = match &self.edit {
            Some(_) if !self.blank() => "Done",
            None if self.choosing && !self.words.is_empty() => "Back",
            _ => "",
        };
        let mut at = b.x + b.w - 10.0 - 40.0 * tools.len() as f32;
        if !back.is_empty() {
            at -= g.width(back, 13.0, 500) + 28.0
        }
        if page && self.note.is_some() {
            self.paint_note(p, x, at, mid)
        } else {
            // Windows can refuse to hide it. Then it says so before you share your screen.
            let mut text = "Others see this when you share";
            if let Some(t) = tools.iter().find(|t| p.hover.as_ref() == Some(&t.0)) {
                text = t.1
            } else if self.hidden {
                g.icon(HIDDEN, x + 8.5, mid, 17.0, 1.5, (DIM, 1.0), false);
                x += 25.0;
                text = "Only you can see this"
            }
            let r = Rect::new(x, y, at - x, 48.0);
            g.text(text, r, 13.0, 400, Align::Left, (DIM, 1.0))
        }
        if !back.is_empty() {
            at += Self::button(p, Act::Done, back, at, mid) + 4.0
        }
        for (a, name, d) in tools {
            let r = Rect::new(at, mid - 18.0, 36.0, 36.0);
            let on = a == Act::Looks && self.looks;
            let l = p.item(a, r, name, Kind::Button).max(on as u8 as f32);
            if l > 0.01 {
                g.pill(r, 12.0, (WHITE, 0.1 * l))
            }
            let c = (mix(DIM, WHITE, l), 1.0);
            if d.is_empty() {
                g.text("Aa", r, 15.0, 500, Align::Center, c)
            } else {
                g.icon(d, at + 18.0, mid, 18.0, 1.5, c, false)
            }
            at += 40.0
        }
    }
    /// Text size and speed, around the middle of the box.
    fn paint_looks(&self, p: &mut Page, b: Rect) {
        let g = p.g;
        let wide = |t: &str| g.width(t, 13.0, 400);
        let words = |n: f32| format!("{n} words a minute");
        let (size, speed, most) = (wide("Text size"), wide("Speed"), wide(&words(400.0)));
        let n = self.pace.words(self.urdu()).round();
        let mid = b.y + 37.0;
        let mut x = b.x + (b.w - size - speed - most - 172.0) / 2.0;
        let say = |t: &str, x: f32, w: f32, side| {
            let r = Rect::new(x, mid - 17.0, w + 2.0, 34.0);
            g.text(t, r, 13.0, 400, side, (DIM, 1.0))
        };
        let mut sign = |a: Act, name: String, can: bool, x: f32| {
            let r = Rect::new(x, mid - 16.0, 32.0, 32.0);
            let more = matches!(a, Act::Size(true) | Act::Speed(true));
            let mut c = 0x4B5150;
            if can {
                let l = p.item(a, r, &name, Kind::Button);
                p.light(r, 10.0, l);
                c = mix(SOFT, WHITE, l)
            }
            let d = if more {
                "M10 4.6v10.8M4.6 10h10.8"
            } else {
                "M4.6 10h10.8"
            };
            g.icon(d, x + 16.0, mid, 16.0, 1.5, (c, 1.0), false)
        };
        say("Text size", x, size, Align::Left);
        x += size + 6.0;
        for up in [false, true] {
            let name = if up { "Bigger text" } else { "Smaller text" };
            sign(Act::Size(up), name.into(), self.next_size(up).is_some(), x);
            x += 34.0
        }
        x += 18.0;
        say("Speed", x, speed, Align::Left);
        x += speed + 6.0;
        let name = |t: &str| format!("{t}, now {}", words(n));
        sign(Act::Speed(false), name("Slower"), n > 60.0, x);
        say(&words(n), x + 34.0, most, Align::Center);
        sign(Act::Speed(true), name("Faster"), n < 400.0, x + most + 38.0)
    }
}
/// Where the name and the text stand while you write.
fn name_at(b: Rect) -> Rect {
    Rect::new(b.x + 28.0, b.y + 20.0, b.w - 56.0, 28.0)
}
fn text_at(b: Rect) -> Rect {
    Rect::new(b.x + 28.0, b.y + 54.0, b.w - 56.0, 192.0)
}
impl Drop for Prompter {
    fn drop(&mut self) {
        self.voice = None;
        self.done();
        if !self.words.is_empty() || self.dirty.is_some() {
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn learns_your_speed() {
        let mut p = Pace::new(None);
        assert_eq!(p.speed, [17.0, 9.1]);
        // A reader who is a third slower turns back one line every ten seconds.
        let mut real = 0.0;
        p.begin(real);
        for _ in 0..6 {
            for _ in 0..1000 {
                p.talk(0.01, false);
                real += 0.01 * 11.5
            }
            assert!(p.learn(real))
        }
        assert!((p.speed[0] - 11.5).abs() < 0.2, "{:?}", p.speed);
        assert_eq!(p.speed[1], 9.1, "Urdu stays as it was");
        // A jump back to the start teaches nothing.
        for _ in 0..1000 {
            p.talk(0.01, true);
        }
        let old = p.speed;
        assert!(!p.learn(0.0));
        assert_eq!(p.speed, old);
        assert_eq!(Pace::new(Some("12.5 8".into())).speed, [12.5, 8.0]);
        assert_eq!(Pace::new(Some("0 nan".into())).speed, [17.0, 9.1]);
    }
    #[test]
    fn speed_by_hand() {
        let mut p = Pace::new(None);
        assert_eq!(p.words(false).round(), 204.0);
        p.step(false, true);
        assert_eq!(p.words(false).round(), 210.0);
        p.step(false, true);
        assert_eq!(p.words(false).round(), 220.0);
        for _ in 0..50 {
            p.step(true, false)
        }
        assert_eq!(p.words(true).round(), 60.0);
        // Both ends are still there after a restart.
        let s = format!("{} {}", p.speed[0], p.speed[1]);
        assert_eq!(Pace::new(Some(s)).speed, p.speed);
    }
    #[test]
    fn what_is_kept() {
        assert_eq!(kept(""), (22.0, 0, None));
        assert_eq!(kept("29 3 960 0"), (29.0, 3, Some((960, 0))));
        assert_eq!(kept("29 3 960"), (29.0, 3, None));
        assert_eq!(kept("nan x -5 7"), (22.0, 0, Some((-5, 7))));
        // The biggest text still fits in the window.
        let k = SIZES[7] / 22.0;
        assert_eq!((WIDE * k, 72.0 + 3.0 * LINE * k + 2.0 * MORE), ROOM);
    }
    /// Your scripts must survive everything you can do here.
    #[test]
    fn scripts() {
        let dir = std::env::temp_dir().join(format!("quanta-scripts-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let new = || Prompter::with(dir.clone(), true, true);
        let on_disk = |id: u32| -> Option<String> {
            let f = dir.join(if id == 0 {
                "script.bin".into()
            } else {
                format!("script-{id}.bin")
            });
            String::from_utf8(clips::read(&f)?).ok()
        };
        // The one script from before there were several.
        clips::write(&dir.join("script.bin"), b"5\nHello there my friend").unwrap();
        let mut p = new();
        assert_eq!((p.id, p.at, p.name.s.as_str()), (0, 5.0, ""));
        assert_eq!(p.shown, "Hello there my friend");
        assert!(p.edit.is_none());
        // A new one beside it, with a name.
        p.act(&Act::Scripts, false, 0);
        assert_eq!(p.all, [(0, "Hello there my friend".to_string())]);
        p.act(&Act::NewScript, false, 0);
        assert!(p.edit.is_some() && p.id == 1);
        "Second one".chars().for_each(|c| p.char(c));
        p.sel = Some(Act::Title);
        "My  talk".chars().for_each(|c| p.char(c));
        assert!(!p.act(&Act::Done, false, 0));
        assert_eq!(on_disk(1).unwrap(), "0\tMy talk\nSecond one");
        assert!(on_disk(0).unwrap().ends_with("\nHello there my friend"));
        drop(p);
        // It opens with the one you had last, and the size.
        let mut p = new();
        assert_eq!((p.id, p.name.s.as_str()), (1, "My talk"));
        p.act(&Act::Size(true), false, 0);
        // Deleting the open one goes to the other, and Undo brings it back.
        p.act(&Act::Scripts, false, 0);
        p.act(&Act::Toss(1), false, 0);
        assert!(on_disk(1).is_none() && p.id == 0 && p.choosing);
        p.act(&Act::Undo, false, 0);
        assert_eq!(on_disk(1).unwrap(), "0\tMy talk\nSecond one");
        assert_eq!(p.all.len(), 2);
        // An empty new one leaves nothing behind, and Esc goes to the list and then closes.
        p.act(&Act::NewScript, false, 0);
        assert!(p.id == 2 && !p.back() && p.choosing && p.back());
        drop(p);
        assert!(on_disk(2).is_none());
        // Deleting everything gives an empty page, and Undo brings the last one back.
        let mut p = new();
        assert_eq!((p.id, p.size), (1, 25.0));
        p.act(&Act::Scripts, false, 0);
        p.act(&Act::Toss(1), false, 0);
        p.act(&Act::Toss(0), false, 0);
        assert!(p.edit.is_some() && p.words.is_empty());
        // What you began in the meantime stays too.
        "Quick note".chars().for_each(|c| p.char(c));
        p.act(&Act::Undo, false, 0);
        assert_eq!((p.shown.as_str(), p.id), ("Hello there my friend", 0));
        assert!(on_disk(1).unwrap().ends_with("\nQuick note"));
        // A script that cannot be saved is never left for another one.
        fs::remove_file(dir.join("script.bin")).unwrap();
        fs::create_dir(dir.join("script.bin")).unwrap();
        p.act(&Act::Script, false, 0);
        p.char('!');
        p.act(&Act::Scripts, false, 0);
        assert!(!p.choosing && p.note.is_some() && p.dirty.is_some());
        p.act(&Act::NewScript, false, 0);
        assert!(p.script.contains('!') && p.id == 0);
        fs::remove_dir(dir.join("script.bin")).unwrap();
        p.act(&Act::Scripts, false, 0);
        assert!(p.choosing && on_disk(0).unwrap().contains('!'));
        drop(p);
        // One that cannot be opened is put aside, not written over.
        fs::write(dir.join("script.bin"), "broken").unwrap();
        let p = new();
        assert!(p.note.is_some() && p.edit.is_some());
        drop(p);
        assert_eq!(fs::read(dir.join("script.bad")).unwrap(), b"broken");
        fs::remove_dir_all(dir).unwrap()
    }
    #[test]
    fn words_and_places() {
        let (s, w) = lay("  Hello   there.\n\n شکریہ آپ کا \n");
        assert_eq!(s, "Hello there.\nشکریہ آپ کا");
        let v: Vec<_> = w.iter().map(|w| (w.before, w.long, w.urdu)).collect();
        assert_eq!(
            v[..3],
            [(0.0, 5.0, false), (5.0, 6.0, false), (11.0, 5.0, true)]
        );
        assert!(s[w[2].from..].starts_with('ش'));
    }
    /// How far off the text would have been in the user's own recordings. Run by hand: QUANTA_VOICES is the folder of the voice test.
    #[test]
    #[ignore]
    fn recordings() {
        let dir = std::env::var("QUANTA_VOICES").unwrap();
        for (lang, letters) in [("Urdu", 257.0), ("English", 234.0)] {
            let t = fs::read_to_string(format!("{dir}/voice-{lang}.csv")).unwrap();
            let mark = |n: &str| -> usize {
                let l = t.lines().find(|l| l.ends_with(n)).unwrap();
                l[1..].split(' ').next().unwrap().parse().unwrap()
            };
            let span = if lang == "Urdu" {
                ("Read0", "end2")
            } else {
                ("Read3", "end4")
            };
            let (a, b) = (mark(span.0), mark(span.1));
            let mut j = crate::voice::Judge::new();
            let (mut talked, mut before) = (0, 0);
            for (i, l) in t.lines().filter(|l| !l.starts_with('#')).enumerate() {
                let on = j.hear(l.split(',').nth(1).unwrap().parse().unwrap()) > 0;
                talked += (on && (a..b).contains(&i)) as u32;
                before += (on && i < mark("Read0")) as u32
            }
            let s = talked as f32 / 100.0;
            println!(
                "{lang}: talked {s} s, {:.1} letters a second, {before} wrong frames in the quiet start",
                letters / s
            )
        }
    }
}
