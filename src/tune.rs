//! The window "Quanta voice": what you used, your key, how it answers, and what may leave the laptop. It is a program of its own, so it takes no memory while it is closed.
use crate::{
    assist::{self, LOGO, NAME, Prefs, Reply, Use},
    bits::{self, Text},
    clips,
    gfx::*,
    keys, safety, sky,
    ui::{self, *},
};
use std::{
    path::Path,
    process::Command,
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Threading::INFINITE},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const TITLE: &str = "Quanta voice";
const CLASS: PCWSTR = w!("QuantaTune");
const SIZE: (f32, f32) = (760.0, 560.0);
/// Adaption's own page, with the keys and what is left on your account.
const SITE: &str = "https://adaptionlabs.ai";
const PAGES: [(&str, &str); 4] = [
    ("Usage", "M3.4 16.6h13.2M5.6 13.6v-3M10 13.6V4.4M14.4 13.6V7.6"),
    ("Key", "M12.7 3.4a3.9 3.9 0 1 1-2.3 7.05L4.4 16.6M6.3 14.7l2 2"),
    (
        "Customize",
        "M3.4 6.2h7.2M14.8 6.2h1.8M3.4 13.8h1.8M9.4 13.8h7.2M12.7 4.1a2.1 2.1 0 1 0 0 4.2 2.1 2.1 0 0 0 0-4.2zM7.3 11.7a2.1 2.1 0 1 0 0 4.2 2.1 2.1 0 0 0 0-4.2z",
    ),
    ("Privacy", "M10 2.8l6 2.2v4.6c0 3.7-2.5 6.4-6 7.6-3.5-1.2-6-3.9-6-7.6V5zM7.5 10l1.9 1.9 3.3-3.6"),
];
/// Its buttons: Act::Do with one of these, and which one.
const NAV: u8 = 1;
const SPAN: u8 = 2;
const WORD: u8 = 3;
const SMALL: Act = Act::Do(WORD, 0);
const SHUT: Act = Act::Do(WORD, 1);
const LESS: Act = Act::Do(WORD, 2);
const MORE: Act = Act::Do(WORD, 3);
const VISIT: Act = Act::Do(WORD, 4);
const TEST: Act = Act::Do(WORD, 5);
const REMOVE: Act = Act::Do(WORD, 6);
const KEEP: Act = Act::Do(WORD, 7);
const KEY: Act = Act::Do(WORD, 8);
const NAMED: Act = Act::Do(WORD, 9);
const TALK: Act = Act::Do(WORD, 10);
const SHORT: Act = Act::Do(WORD, 11);
const LONG: Act = Act::Do(WORD, 12);
const GLM: Act = Act::Do(WORD, 13);
const PAST: Act = Act::Do(WORD, 14);
const FORGET: Act = Act::Do(WORD, 15);
const NO: Act = Act::Do(WORD, 16);

/// Opens it, or brings it to the front.
pub fn open() {
    if let Ok(h) = unsafe { FindWindowW(CLASS, None) } {
        return crate::apps::front(h);
    }
    if let (Ok(me), false) = (std::env::current_exe(), cfg!(test)) {
        let _ = Command::new(me).args(["tune", &std::process::id().to_string()]).spawn();
    }
}
/// The desktop reads your choices again.
fn tell() {
    if let Ok(h) = unsafe { FindWindowW(safety::STRIP_CLASS, None) } {
        let _ = unsafe { PostMessageW(Some(h), ui::KEYS, WPARAM(keys::TUNED), LPARAM(0)) };
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        // You move it by its title. The two buttons there stay buttons.
        if m == WM_NCHITTEST {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            let k = GetDpiForWindow(h) as f32 / 96.0;
            let (x, y) = ((b.0 as i16 as i32 - r.left) as f32 / k, ((b.0 >> 16) as i16 as i32 - r.top) as f32 / k);
            if y < 50.0 && x < SIZE.0 - 110.0 {
                return LRESULT(HTCAPTION as isize);
            }
        }
        ui::proc(h, m, a, b)
    }
}

struct Tune {
    page: usize,
    span: usize,
    p: Prefs,
    uses: Vec<Use>,
    /// The end of your key.
    key: Option<String>,
    note: String,
    typed: Text,
    name: Text,
    /// The next letter you press is the one to talk with.
    catching: bool,
    /// It asks whether you mean it: the key, or the history.
    sure: bool,
    past: usize,
    test: Option<(Receiver<(Reply, [u64; 2])>, Instant)>,
    /// Where the keyboard is, and whether it shows.
    sel: Option<Act>,
    keys: bool,
    dirty: bool,
}
/// What the loop has to do.
#[derive(PartialEq, Debug)]
enum Out {
    Nothing,
    Small,
    Close,
    Visit,
}
/// A name in its box, with nothing chosen.
fn plain(t: &str) -> Text {
    let mut x = Text::empty(20);
    x.put(t);
    x
}
fn end_of(k: &str) -> String {
    let n = k.chars().count();
    k.chars().skip(n.saturating_sub(4)).collect()
}
fn added() -> String {
    let t = std::fs::metadata(assist::key_file()).and_then(|m| m.modified()).ok();
    let ms = t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
    if ms == 0 {
        return String::new();
    }
    let t = clips::local(ms);
    format!("Added on {} {}", t.wDay, MONTHS[(t.wMonth as usize + 11) % 12])
}
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];
fn money(v: f64) -> String {
    // A few questions cost less than a cent.
    if v > 0.0 && v < 0.01 { "Under $0.01".into() } else { format!("${v:.2}") }
}
/// The questions of each day of this month, up to today.
fn days(uses: &[Use], today: &str) -> Vec<u64> {
    let last: usize = today[8..].parse().unwrap_or(1);
    (1..=last)
        .map(|d| {
            let day = format!("{}-{d:02}", &today[..7]);
            uses.iter().filter(|u| u.day == day).map(|u| u.n[0]).sum()
        })
        .collect()
}
impl Tune {
    fn new() -> Tune {
        let p = Prefs::load();
        let key = assist::key().map(|k| end_of(&k));
        Tune {
            page: if key.is_some() { 0 } else { 1 },
            span: 1,
            name: plain(&p.name),
            p,
            uses: assist::uses(),
            note: if key.is_some() { added() } else { String::new() },
            key,
            typed: Text::empty(400),
            catching: false,
            sure: false,
            past: assist::past().len(),
            test: None,
            sel: None,
            keys: false,
            dirty: true,
        }
    }
    fn save(&mut self) {
        self.p.save();
        tell()
    }
    /// You leave the box for its name.
    fn keep_name(&mut self) {
        let n: String = self.name.s.trim().replace('\t', " ");
        let n = if n.is_empty() { NAME.into() } else { n };
        if n != self.p.name {
            self.p.name = n.clone();
            self.save()
        }
        self.name = plain(&n)
    }
    fn try_key(&mut self, tell: isize) {
        if let Some(k) = assist::key() {
            self.note = "Testing".into();
            self.test = Some((assist::ask(k, "Say hello.".into(), self.p.clone(), tell, ui::NEWS), Instant::now()))
        }
    }
    fn hear(&mut self) {
        let Some((r, t)) = &self.test else { return };
        let Ok((reply, n)) = r.try_recv() else { return };
        self.note = match reply {
            Reply::Bad(a, _) => format!("{a}."),
            _ => format!("It works. GLM answered in {:.1} seconds.", t.elapsed().as_secs_f32()),
        };
        self.test = None;
        self.dirty = true;
        if n != [0, 0] {
            assist::used(n);
            self.uses = assist::uses()
        }
    }
    fn new_key(&mut self, to: isize) {
        let k = self.typed.s.trim().to_string();
        if !assist::is_key(&k) {
            self.note = "This is not a whole key. Copy it again, then press Ctrl V here.".into();
            return;
        }
        if !assist::save_key(&k) {
            self.note = "It could not be saved. Is the disk full?".into();
            return;
        }
        // You copied it, so it is in the clipboard. There it must not stay.
        if bits::copied().is_some_and(|t| t.trim() == k) {
            clips::empty()
        }
        self.typed = Text::empty(400);
        self.key = Some(end_of(&k));
        self.sel = Some(TEST);
        tell();
        self.try_key(to)
    }
    fn act(&mut self, a: &Act, to: isize) -> Out {
        self.dirty = true;
        if *a != TALK {
            self.catching = false
        }
        if !matches!(*a, REMOVE | FORGET) {
            self.sure = false
        }
        if *a != NAMED {
            self.keep_name()
        }
        self.sel = Some(a.clone());
        match *a {
            Act::Do(NAV, i) => {
                self.page = i.min(3);
                self.uses = assist::uses();
                self.past = assist::past().len()
            }
            Act::Do(SPAN, i) => self.span = i,
            SMALL => return Out::Small,
            SHUT => return Out::Close,
            VISIT => return Out::Visit,
            LESS | MORE => {
                let d = if *a == LESS { -1 } else { 1 };
                self.p.limit = (self.p.limit as i32 + d).clamp(1, 50) as u32;
                self.save()
            }
            TEST if self.test.is_none() => self.try_key(to),
            REMOVE if !self.sure => {
                self.sure = true;
                self.sel = Some(NO)
            }
            REMOVE => {
                self.sure = false;
                match std::fs::remove_file(assist::key_file()) {
                    Ok(()) => {
                        self.key = None;
                        self.note.clear();
                        self.sel = Some(KEY)
                    }
                    Err(_) => self.note = "It could not be removed. Try it again.".into(),
                }
            }
            KEEP => self.new_key(to),
            TALK => self.catching = !self.catching,
            SHORT | LONG => {
                self.p.long = *a == LONG;
                self.save()
            }
            GLM => {
                self.p.glm = !self.p.glm;
                self.save()
            }
            PAST => {
                self.p.history = !self.p.history;
                self.save()
            }
            FORGET if !self.sure => {
                self.sure = true;
                self.sel = Some(NO)
            }
            FORGET => {
                self.sure = false;
                if assist::forget_past() {
                    self.past = 0
                }
                tell()
            }
            _ => {}
        }
        Out::Nothing
    }
    fn char(&mut self, c: char) {
        self.dirty = true;
        if self.catching {
            let c = c.to_ascii_uppercase();
            if keys::free(c) {
                self.p.talk = c;
                self.catching = false;
                self.save()
            } else if c.is_ascii_alphabetic() {
                self.note = format!("Windows or Quanta already uses Win {c}. Free are B, C, F, J, O, Q, W and Y.")
            }
            return;
        }
        match self.sel {
            Some(KEY) => {
                self.note.clear();
                self.typed.put(&c.to_string())
            }
            Some(NAMED) => self.name.put(&c.to_string()),
            _ => {}
        }
    }
    fn key(&mut self, k: VIRTUAL_KEY, extra: bool, items: &[Item], to: isize) -> Out {
        self.dirty = true;
        if self.catching {
            if k == VK_ESCAPE {
                self.catching = false
            }
            return Out::Nothing;
        }
        if k == VK_ESCAPE {
            self.sure = false;
            return Out::Nothing;
        }
        if k == VK_TAB {
            self.keys = true;
            if self.sel == Some(NAMED) {
                self.keep_name()
            }
            let i = items.iter().position(|i| Some(&i.act) == self.sel.as_ref());
            let n = items.len().max(1) as i32;
            let i = i.map_or(0, |i| (i as i32 + if extra { -1 } else { 1 }).rem_euclid(n));
            self.sel = items.get(i as usize).map(|i| i.act.clone());
            return Out::Nothing;
        }
        match self.sel.clone() {
            Some(KEY) if k == VK_RETURN => self.new_key(to),
            Some(KEY) => {
                // Your key can't be copied out of its box.
                if !(extra && matches!(k, VK_C | VK_X)) {
                    self.typed.key(k, extra);
                }
            }
            Some(NAMED) if k == VK_RETURN => self.keep_name(),
            Some(NAMED) => _ = self.name.key(k, extra),
            Some(a) if matches!(k, VK_RETURN | VK_SPACE) => return self.act(&a, to),
            _ => {}
        }
        Out::Nothing
    }
    /// How the caret in a text box blinks.
    fn blink(&self) -> Option<Instant> {
        match self.sel {
            Some(KEY) => Some(Instant::now() + Duration::from_millis(500)),
            Some(NAMED) => Some(self.name.blink()),
            _ => None,
        }
    }

    // ---- Drawing
    fn paint(&self, p: &mut Page) {
        let g = p.g;
        let all = Rect::new(0.0, 0.0, SIZE.0, SIZE.1);
        g.panel(all, 18.0, sky::light());
        g.at(1.0, 36.0, 26.0, || {
            g.icon(LOGO, 0.0, 0.0, 20.0, 0.0, (INK, 1.0), true);
            g.dot(5.03, 5.03, 2.67, (GREEN, 1.0))
        });
        g.text(TITLE, Rect::new(57.0, 8.0, 300.0, 36.0), 14.0, 500, Align::Left, (INK, 1.0));
        for (a, x, name, d) in [
            (SMALL, SIZE.0 - 100.0, "Minimize", "M5 10h10"),
            (SHUT, SIZE.0 - 50.0, "Close", "M5.5 5.5l9 9M14.5 5.5l-9 9"),
        ] {
            let b = Rect::new(x, 9.0, 40.0, 34.0);
            let l = p.item(a, b, name, Kind::Button);
            p.light(b, 10.0, l);
            let (x, y) = b.mid();
            g.icon(d, x, y, 15.0, 1.6, (mix(DIM, WHITE, l), 1.0), false)
        }
        for (i, (name, d)) in PAGES.into_iter().enumerate() {
            let b = Rect::new(12.0, 58.0 + i as f32 * 48.0, 164.0, 44.0);
            let l = p.item(Act::Do(NAV, i), b, name, Kind::Button);
            let on = self.page == i;
            if on {
                g.pill(b, 12.0, (WHITE, 0.1))
            } else {
                p.light(b, 12.0, l)
            }
            let c = (mix(DIM, WHITE, if on { 1.0 } else { l }), 1.0);
            g.icon(d, b.x + 24.0, b.y + 22.0, 19.0, 1.5, c, false);
            g.text(name, Rect::new(b.x + 46.0, b.y, 110.0, 44.0), 14.0, 400, Align::Left, c)
        }
        let r = Rect::new(212.0, 60.0, 516.0, SIZE.1 - 80.0);
        let head = Rect::new(r.x, r.y, 260.0, 32.0);
        g.text(PAGES[self.page].0, head, 20.0, 300, Align::Left, (INK, 1.0));
        match self.page {
            0 => self.usage(p, r),
            1 => self.key_page(p, r),
            2 => self.custom(p, r),
            _ => self.privacy(p, r),
        }
    }
    /// A line, a name, and what it means. Gives where the next row begins.
    fn row(g: &Gfx, r: Rect, y: f32, name: &str, note: &str, room: f32) -> f32 {
        g.fill(Rect::new(r.x, y, r.w, 1.0), (WHITE, 0.08));
        g.text(name, Rect::new(r.x, y + 13.0, r.w - room, 22.0), 14.0, 500, Align::Left, (INK, 1.0));
        if note.is_empty() {
            return y + 50.0;
        }
        y + 38.0 + g.words(note, r.x, y + 37.0, r.w - room, 12.5, 400, (DIM, 1.0)) + 12.0
    }
    fn usage(&self, p: &mut Page, r: Rect) {
        let (g, today) = (p.g, assist::today());
        let mut x = r.x + r.w;
        for (i, name) in ["Today", "This month", "All time"].into_iter().enumerate().rev() {
            let w = g.width(name, 13.5, 400).ceil() + 22.0;
            x -= w;
            let b = Rect::new(x, r.y, w, 32.0);
            let l = p.item(Act::Do(SPAN, i), b, name, Kind::Button);
            let on = self.span == i;
            if on {
                g.pill(b, 10.0, (WHITE, 0.1))
            } else {
                p.light(b, 10.0, l)
            }
            g.text(name, b, 13.5, 400, Align::Center, (mix(DIM, WHITE, if on { 1.0 } else { l }), 1.0))
        }
        let part = [&today[..], &today[..7], ""][self.span.min(2)];
        let some: Vec<&Use> = self.uses.iter().filter(|u| u.day.starts_with(part)).collect();
        let sum = |i: usize| some.iter().map(|u| u.n[i]).sum::<u64>().to_string();
        for (i, (v, name)) in [
            (money(some.iter().map(|u| u.cost()).sum()), "for GLM"),
            (sum(0), "questions to GLM"),
            (sum(3), "done by the laptop, free"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = r.x + i as f32 * 180.0;
            g.text(&v, Rect::new(x, r.y + 44.0, 176.0, 34.0), 24.0, 300, Align::Left, (INK, 1.0));
            g.text(name, Rect::new(x, r.y + 76.0, 176.0, 22.0), 13.0, 400, Align::Left, (DIM, 1.0))
        }
        let days = days(&self.uses, &today);
        let top = days.iter().copied().max().unwrap_or(0).max(1) as f32;
        let (n, foot) = (days.len(), r.y + 194.0);
        // The first days of a month must not become huge bars.
        let step = (r.w / n.max(20) as f32).min(26.0);
        for (i, v) in days.iter().enumerate() {
            let h = (*v as f32 / top * 80.0).max(2.0);
            let c = if i + 1 == n { GREEN } else { 0x6E7674 };
            let b = Rect::new(r.x + i as f32 * step, foot - h, step - 4.0, h);
            g.pill(b, 3.0_f32.min(h / 2.0), (c, 1.0))
        }
        let month = MONTHS[(today[5..7].parse::<usize>().unwrap_or(1) + 11) % 12];
        let t = Rect::new(r.x, foot + 4.0, r.w, 22.0);
        let words = format!("Questions to GLM each day, 1 to {n} {month}");
        g.text(&words, t, 12.5, 400, Align::Left, (DIM, 1.0));
        let l = self.p.limit;
        let note = format!(
            "{} used so far. At ${l} GLM stops until next month. Simple commands go on.",
            money(self.uses.iter().filter(|u| u.day[..7] == today[..7]).map(Use::cost).sum())
        );
        let y = foot + 40.0;
        let next = Self::row(g, r, y, "Monthly limit", &note, 150.0);
        let x = r.x + r.w - 126.0;
        p.button(LESS, Rect::new(x, y + 24.0, 36.0, 36.0), "\u{2212}", false);
        g.text(&format!("${l}"), Rect::new(x + 36.0, y + 24.0, 54.0, 36.0), 14.0, 500, Align::Center, (INK, 1.0));
        p.button(MORE, Rect::new(x + 90.0, y + 24.0, 36.0, 36.0), "+", false);
        let note = "Adaption shows this only on its own site. Here you see what this laptop used.";
        Self::row(g, r, next, "What is left on your account", note, 150.0);
        p.button(VISIT, Rect::new(r.x + r.w - 126.0, next + 24.0, 126.0, 36.0), "Open Adaption", false)
    }
    fn field(&self, p: &mut Page, a: Act, b: Rect, t: &Text, empty: &str, secret: bool) {
        let (g, on) = (p.g, self.sel.as_ref() == Some(&a));
        p.item(a, b, empty, if secret { Kind::Field } else { Kind::Text });
        g.pill(b, 12.0, (0x1B1F20, 1.0));
        g.frame(b, 12.0, 1.0, (WHITE, if on { 0.5 } else { 0.16 }));
        let r = Self::inside(b);
        if t.s.is_empty() {
            g.text(empty, r, 14.0, 400, Align::Left, (REST, 1.0))
        }
        if secret {
            // Nobody who looks at your screen can read it.
            let dots = "\u{2022}".repeat(t.s.chars().count().min(48));
            Text::new(&dots, 48).paint(g, r, 14.0, 400, on, GREEN)
        } else {
            t.paint(g, r, 14.0, 400, on, GREEN)
        }
    }
    fn inside(b: Rect) -> Rect {
        Rect::new(b.x + 13.0, b.y, b.w - 26.0, b.h)
    }
    fn key_page(&self, p: &mut Page, r: Rect) {
        let (g, y) = (p.g, r.y + 46.0);
        let end = r.x + r.w;
        let next = match &self.key {
            Some(k) if self.sure => {
                let next = Self::row(g, r, y, "Remove this key?", &format!("It ends in {k}. To use GLM again you have to paste a key again."), 190.0);
                p.button(NO, Rect::new(end - 170.0, y + 20.0, 76.0, 36.0), "Cancel", false);
                p.button(REMOVE, Rect::new(end - 86.0, y + 20.0, 86.0, 36.0), "Remove", true);
                next
            }
            Some(k) => {
                let next = Self::row(g, r, y, &format!("Your Adaption key, ending in {k}"), &self.note, 170.0);
                p.button(TEST, Rect::new(end - 152.0, y + 17.0, 58.0, 36.0), "Test", false);
                p.button(REMOVE, Rect::new(end - 86.0, y + 17.0, 86.0, 36.0), "Remove", false);
                next
            }
            None => {
                g.fill(Rect::new(r.x, y, r.w, 1.0), (WHITE, 0.08));
                self.field(p, KEY, Rect::new(r.x, y + 16.0, r.w - 82.0, 40.0), &self.typed, "Your Adaption key", true);
                p.button(KEEP, Rect::new(end - 70.0, y + 18.0, 70.0, 36.0), "Save", !self.typed.s.is_empty());
                let t = if self.note.is_empty() {
                    "No key yet? Make one on Adaption's site, under Settings, API keys. Without a key the simple commands still work."
                } else {
                    &self.note
                };
                let h = g.words(t, r.x, y + 68.0, r.w - 150.0, 12.5, 400, (DIM, 1.0));
                p.button(VISIT, Rect::new(end - 126.0, y + 70.0, 126.0, 36.0), "Open Adaption", false);
                y + 68.0 + h.max(40.0) + 14.0
            }
        };
        let note = "It is locked with your Windows account and never shown again, so keep a copy in your password manager.";
        let next = Self::row(g, r, next, "The key stays on this laptop", note, 40.0);
        let y = Self::row(g, r, next, "Who answers", "From Adaption Labs. It gets only text.", 150.0);
        let b = Rect::new(end - 140.0, next + 8.0, 140.0, y - next - 16.0);
        g.text("GLM-5.3 Flash", b, 14.0, 400, Align::Right, (SOFT, 1.0))
    }
    fn custom(&self, p: &mut Page, r: Rect) {
        let (g, y, end) = (p.g, r.y + 46.0, r.x + r.w);
        let next = Self::row(g, r, y, "Name", "What you call it: \"Hey Quanta, open Chrome\".", 220.0);
        self.field(p, NAMED, Rect::new(end - 200.0, y + 15.0, 200.0, 40.0), &self.name, "Name", false);
        let y = next;
        let note = match self.catching {
            true if self.note.starts_with("Windows or") => &self.note[..],
            true => "Press one letter now. Esc keeps the old one.",
            _ => "Hold to talk, press briefly to type.",
        };
        let next = Self::row(g, r, y, "Key to talk", note, 150.0);
        let t = if self.catching { "Press a letter".into() } else { format!("Win {}", self.p.talk) };
        let w = g.width(&t, 13.5, 400) + 30.0;
        p.button(TALK, Rect::new(end - w, y + 17.0, w, 36.0), &t, self.catching);
        let y = next;
        Self::row(g, r, y, "Answers", "How long an answer may be when you ask a question.", 200.0);
        let mut x = end;
        for (a, name, on) in [(LONG, "Longer", self.p.long), (SHORT, "Short", !self.p.long)] {
            let w = g.width(name, 13.5, 400) + 26.0;
            x -= w;
            let b = Rect::new(x, y + 18.0, w, 34.0);
            let l = p.item(a, b, name, Kind::Button);
            if on {
                g.pill(b, 10.0, (WHITE, 0.12))
            } else {
                p.light(b, 10.0, l)
            }
            g.text(name, b, 13.5, 400, Align::Center, (mix(DIM, WHITE, if on { 1.0 } else { l }), 1.0));
            x -= 4.0
        }
    }
    fn privacy(&self, p: &mut Page, r: Rect) {
        let (g, end) = (p.g, r.x + r.w);
        let t = "Your voice never leaves this laptop. GLM gets only the text of what you ask. Adaption passes it on to the companies that run its models.";
        let mut y = r.y + 40.0 + g.words(t, r.x, r.y + 38.0, r.w, 13.5, 400, (SOFT, 1.0)) + 14.0;
        let glm = if self.p.glm {
            "For everything the laptop does not understand by itself."
        } else {
            "Off: only simple commands work, and nothing leaves the laptop."
        };
        for (a, name, note, on) in [
            (GLM, "Ask GLM", glm, self.p.glm),
            (PAST, "Keep a history", "What you asked in the last 30 days, locked on this laptop. The up arrow brings it back while you type.", self.p.history),
        ] {
            let next = Self::row(g, r, y, name, note, 90.0);
            p.switch(a, end - 44.0, y + 20.0, name, on, GREEN);
            y = next
        }
        let n = self.past;
        let (name, note) = match (self.sure, n) {
            (true, _) => ("Clear the whole history?", "It cannot be brought back.".to_string()),
            (_, 0) => ("Clear history", "The history is empty.".into()),
            (_, 1) => ("Clear history", "1 question is kept.".into()),
            _ => ("Clear history", format!("{n} questions are kept.")),
        };
        let next = Self::row(g, r, y, name, &note, 180.0);
        if n > 0 {
            if self.sure {
                p.button(NO, Rect::new(end - 150.0, y + 17.0, 76.0, 36.0), "Cancel", false)
            }
            p.button(FORGET, Rect::new(end - 66.0, y + 17.0, 66.0, 36.0), "Clear", self.sure)
        }
        let note = "Before it deletes, ends a program, restarts or shuts down. This can't be turned off.";
        Self::row(g, r, next, "Quanta always asks first", note, 20.0);
    }
}

pub fn run() -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let g = Gfx::new()?;
        let k = GetDpiForSystem() as f32 / 96.0;
        let (w, h) = ((SIZE.0 * k) as i32, (SIZE.1 * k) as i32);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (x, y) = ((sw - w) / 2, ((sh - h) / 2).max(0));
        let at = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let name = HSTRING::from(TITLE);
        // shortcut: it keeps its size on a second screen with other text sizes
        let s = Surface::new(&g, CLASS, Some(proc), WS_EX_APPWINDOW, PCWSTR(name.as_ptr()), at, k)?;
        let ex = GetWindowLongPtrW(s.hwnd, GWL_EXSTYLE) & !(WS_EX_TOOLWINDOW.0 as isize);
        SetWindowLongPtrW(s.hwnd, GWL_EXSTYLE, ex);
        let style = GetWindowLongPtrW(s.hwnd, GWL_STYLE) | (WS_MINIMIZEBOX.0 | WS_SYSMENU.0) as isize;
        SetWindowLongPtrW(s.hwnd, GWL_STYLE, style);
        let id = s.hwnd.0 as isize;
        let mut motion = BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut motion).cast()), Default::default());
        let mut flow = Flow::new(!motion.as_bool());
        let mut t = Tune::new();
        let (mut hover, mut down): (Option<Act>, Option<Act>) = (None, None);
        let mut there = false;
        loop {
            while let Some(e) = ui::next() {
                let mut out = Out::Nothing;
                match e {
                    Ev::Move(_, x, y) => {
                        let now = ui::hit(id, x, y).map(|i| i.act);
                        t.dirty |= now != hover;
                        hover = now
                    }
                    Ev::Leave(_) => {
                        hover = None;
                        t.dirty = true
                    }
                    Ev::Down(_, x, y) => {
                        let hit = ui::hit(id, x, y);
                        t.keys = false;
                        t.dirty = true;
                        if let Some(i) = &hit {
                            if i.act == NAMED {
                                t.name.press(&g, Tune::inside(i.r), 14.0, 400, x)
                            }
                        }
                        down = hit.map(|i| i.act)
                    }
                    Ev::Up(_, x, y, false) => {
                        let hit = ui::hit(id, x, y).map(|i| i.act);
                        t.dirty = true;
                        if let Some(a) = down.take().filter(|a| hit.as_ref() == Some(a)) {
                            out = t.act(&a, id)
                        }
                    }
                    Ev::Use(a) => out = t.act(&a, id),
                    Ev::Char(c) => t.char(c),
                    Ev::Key(k, extra) => {
                        let items = ui::view(id).map_or(vec![], |v| v.items);
                        out = t.key(k, extra, &items, id)
                    }
                    Ev::Shut(_) | Ev::Bye => out = Out::Close,
                    Ev::News => t.hear(),
                    _ => {}
                }
                match out {
                    Out::Nothing => {}
                    Out::Small => _ = ShowWindow(s.hwnd, SW_MINIMIZE),
                    Out::Visit => crate::apps::open(Path::new(SITE)),
                    Out::Close => {
                        t.keep_name();
                        return Ok(());
                    }
                }
            }
            let blink = t.blink();
            if t.dirty || flow.moving || blink.is_some() {
                t.dirty = false;
                flow.moving = false;
                let mut items = vec![];
                s.draw(false, |g| {
                    let mut p = Page { g, flow: &mut flow, hover: hover.clone(), down: down.clone(), items: vec![], clip: None };
                    t.paint(&mut p);
                    if let Some(i) = p.items.iter().find(|i| t.keys && Some(&i.act) == t.sel.as_ref()) {
                        let r = i.r;
                        g.frame(Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), 14.0, 1.5, (WHITE, 0.7))
                    }
                    items = p.items
                })?;
                let old = ui::view(id).and_then(|v| v.focus);
                ui::show(s.hwnd, View { name: TITLE.into(), items, scale: k, focus: t.sel.clone() });
                if let Some(a) = t.sel.as_ref().filter(|a| old.as_ref() != Some(a)) {
                    crate::access::focused(s.hwnd, a)
                }
            }
            if !std::mem::replace(&mut there, true) {
                let _ = ShowWindow(s.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(s.hwnd);
            }
            let wait = if flow.moving {
                8
            } else {
                blink.map_or(INFINITE, |b| b.saturating_duration_since(Instant::now()).as_millis().clamp(10, 1000) as u32)
            };
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_month_of_questions() {
        let u = |day: &str, n| Use { day: day.into(), n: [n, 0, 0, 0] };
        let all = [u("2026-11-30", 9), u("2026-12-01", 2), u("2026-12-03", 5)];
        assert_eq!(days(&all, "2026-12-03"), [2, 0, 5]);
        assert_eq!((money(0.0), money(0.004), money(1.239)), ("$0.00".into(), "Under $0.01".into(), "$1.24".into()));
        assert_eq!((end_of("sk-123456"), end_of("ab")), ("3456".into(), "ab".into()))
    }
}
