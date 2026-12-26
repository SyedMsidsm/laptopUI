//! Pieces Start and Folders share: a text box, a menu, a short note, a list that scrolls, and pictures of apps and files.
use crate::{
    apps::{self, Pics},
    find,
    gfx::*,
    ui::*,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::{Com::*, DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::PostMessageW},
};

pub const BIN: &str = "M3.8 5.9h12.4M7.9 5.7V4.4a1.3 1.3 0 0 1 1.3-1.3h1.6a1.3 1.3 0 0 1 1.3 1.3v1.3M5.4 5.9l.6 8.9a2 2 0 0 0 2 1.9h4a2 2 0 0 0 2-1.9l.6-8.9M8.4 9.2v4.2M11.6 9.2v4.2";

// ---- Text box
/// `at` is the caret and `from` the other end of the selection, both counted in bytes.
#[derive(Default, Clone)]
pub struct Text {
    pub s: String,
    at: usize,
    from: usize,
    most: usize,
    /// More than one line.
    lines: bool,
    touched: Option<Instant>,
}
impl Text {
    pub fn new(s: &str, most: usize) -> Text {
        Text {
            s: s.into(),
            at: s.len(),
            from: 0,
            most,
            lines: false,
            touched: Some(Instant::now()),
        }
    }
    pub fn empty(most: usize) -> Text {
        Text::new("", most)
    }
    fn part(&self) -> (usize, usize) {
        (self.at.min(self.from), self.at.max(self.from))
    }
    /// Puts words where the caret is, instead of what is selected.
    pub fn put(&mut self, t: &str) {
        let (a, b) = self.part();
        let free = self
            .most
            .saturating_sub(self.s.chars().count() - self.s[a..b].chars().count());
        let t: String = t
            .chars()
            .filter(|c| !c.is_control() || self.lines && matches!(c, '\n' | '\t'))
            .take(free)
            .collect();
        self.s.replace_range(a..b, &t);
        self.at = a + t.len();
        self.from = self.at;
        self.touched = Some(Instant::now())
    }
    fn step(&self, on: bool, word: bool) -> usize {
        let one = |i: usize| -> Option<(usize, char)> {
            if on {
                self.s[i..].chars().next().map(|c| (i + c.len_utf8(), c))
            } else {
                self.s[..i]
                    .chars()
                    .next_back()
                    .map(|c| (i - c.len_utf8(), c))
            }
        };
        let mut i = self.at;
        let mut seen = false;
        while let Some((n, c)) = one(i) {
            if word && c.is_whitespace() && seen {
                break;
            }
            seen |= !c.is_whitespace();
            i = n;
            if !word {
                break;
            }
        }
        i
    }
    /// True when this key belonged to the text box.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> bool {
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        self.touched = Some(Instant::now());
        let (a, b) = self.part();
        match k {
            VK_BACK | VK_DELETE => {
                if a == b {
                    self.from = self.step(k == VK_DELETE, ctrl)
                }
                self.put("")
            }
            VK_LEFT | VK_RIGHT | VK_HOME | VK_END => {
                let start = self.s[..self.at].rfind('\n').map_or(0, |i| i + 1);
                let on = (k == VK_RIGHT) != rtl(self.s[start..].split('\n').next().unwrap_or(""));
                self.at = match k {
                    VK_HOME => 0,
                    VK_END => self.s.len(),
                    _ if a != b && !shift => {
                        if on {
                            b
                        } else {
                            a
                        }
                    }
                    _ => self.step(on, ctrl),
                };
                if !shift {
                    self.from = self.at
                }
            }
            VK_A if ctrl => {
                self.from = 0;
                self.at = self.s.len()
            }
            VK_V if ctrl => {
                if let Some(t) = copied() {
                    self.put(&t)
                }
            }
            VK_C | VK_X if ctrl => {
                if a != b {
                    copy(&self.s[a..b]);
                    if k == VK_X {
                        self.put("")
                    }
                }
            }
            _ => return false,
        }
        true
    }
    fn wide(&self, i: usize) -> u32 {
        self.s[..i].encode_utf16().count() as u32
    }
    pub fn paint(&self, g: &Gfx, r: Rect, size: f32, weight: u32, on: bool, green: u32) {
        let lit = self.lit();
        g.typing(
            &self.s,
            r,
            size,
            weight,
            (self.wide(self.at), self.wide(self.from)),
            (on && lit).then_some((green, 1.0)),
            (INK, 1.0),
        )
    }
    /// A press puts the caret there.
    pub fn press(&mut self, g: &Gfx, r: Rect, size: f32, weight: u32, x: f32) {
        let u = g.letter_at(&self.s, r, size, weight, self.wide(self.at), x) as usize;
        let mut n = 0;
        self.at = self
            .s
            .char_indices()
            .find(|(_, c)| {
                let here = n >= u;
                n += c.len_utf16();
                here
            })
            .map_or(self.s.len(), |x| x.0);
        self.from = self.at;
        self.touched = Some(Instant::now())
    }
    /// The caret blinks.
    fn lit(&self) -> bool {
        self.touched
            .is_none_or(|t| t.elapsed().as_millis() / 530 % 2 == 0)
    }
    pub fn blink(&self) -> Instant {
        let t = self.touched.unwrap_or_else(Instant::now);
        t + Duration::from_millis((t.elapsed().as_millis() as u64 / 530 + 1) * 530)
    }
}
pub fn copy(t: &str) {
    let t = t.replace("\r\n", "\n").replace('\n', "\r\n");
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let u: Vec<u16> = t.encode_utf16().chain([0]).collect();
        if let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, u.len() * 2) {
            let p = GlobalLock(m) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(u.as_ptr(), p, u.len());
                let _ = GlobalUnlock(m);
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(m.0)));
            }
        }
        let _ = CloseClipboard();
    }
}
pub fn copied() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let s = GetClipboardData(CF_UNICODETEXT.0 as u32)
            .ok()
            .and_then(|h| {
                let m = HGLOBAL(h.0);
                let p = GlobalLock(m) as *const u16;
                if p.is_null() {
                    return None;
                }
                let n = GlobalSize(m) / 2;
                let s = apps::wide(std::slice::from_raw_parts(p, n));
                let _ = GlobalUnlock(m);
                Some(s)
            });
        let _ = CloseClipboard();
        s
    }
}

// ---- Text box with many lines
pub struct Area {
    pub t: Text,
    pub scroll: f32,
    /// How much text is hidden below.
    pub below: f32,
    block: Option<Block>,
    size: f32,
    line: f32,
    w: f32,
    /// Going up and down keeps to the same place in the line.
    aim: Option<f32>,
    old: Vec<Text>,
    typed: Option<Instant>,
    /// The caret moved, so it must be in sight.
    see: bool,
    held: bool,
}
impl Area {
    /// `end`: the caret stands after the last word, else before the first.
    pub fn new(s: &str, size: f32, line: f32, end: bool) -> Area {
        let mut t = Text::new(s, 200_000);
        t.lines = true;
        t.at = if end { s.len() } else { 0 };
        t.from = t.at;
        Area {
            t,
            scroll: 0.0,
            below: 0.0,
            block: None,
            size,
            line,
            w: 0.0,
            aim: None,
            old: vec![],
            typed: None,
            see: true,
            held: false,
        }
    }
    fn keep(&mut self, typing: bool) {
        let more = typing && self.typed.is_some_and(|t| t.elapsed().as_millis() < 900);
        self.typed = typing.then(Instant::now);
        if !more {
            if self.old.len() == 60 {
                self.old.remove(0);
            }
            self.old.push(self.t.clone())
        }
    }
    fn moved(&mut self, new: bool) {
        if new {
            self.block = None
        }
        self.aim = None;
        self.see = true
    }
    pub fn put(&mut self, s: &str, typing: bool) {
        self.keep(typing);
        self.t.put(s);
        self.moved(true)
    }
    fn block<'a>(&'a mut self, g: &Gfx) -> &'a Block {
        let (w, size, line) = (self.w, self.size, self.line);
        self.block
            .get_or_insert_with(|| g.block(&self.t.s, w, size, line))
    }
    pub fn key(&mut self, g: &Gfx, k: VIRTUAL_KEY, ctrl: bool) {
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let line = self.line;
        match k {
            VK_RETURN => self.put("\n", false),
            VK_Z if ctrl => {
                if let Some(t) = self.old.pop() {
                    self.t = t;
                    self.moved(true)
                }
            }
            VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END
                if !(ctrl && matches!(k, VK_HOME | VK_END)) =>
            {
                let at = self.t.at;
                let aim = self.aim;
                let b = self.block(g);
                let (x, y) = b.place(at);
                let to = match k {
                    VK_HOME => b.find(-1.0, y + 1.0).min(b.find(1e5, y + 1.0)),
                    VK_END => b.find(-1.0, y + 1.0).max(b.find(1e5, y + 1.0)),
                    _ => {
                        let n = match k {
                            VK_UP => -1.0,
                            VK_DOWN => 1.0,
                            VK_PRIOR => -6.0,
                            _ => 6.0,
                        };
                        b.find(aim.unwrap_or(x), (y + n * line).max(0.0) + 1.0)
                    }
                };
                self.t.at = to;
                if !shift {
                    self.t.from = to
                }
                self.t.touched = Some(Instant::now());
                self.moved(false);
                if !matches!(k, VK_HOME | VK_END) {
                    self.aim = Some(aim.unwrap_or(x))
                }
            }
            _ => {
                let edits = matches!(k, VK_BACK | VK_DELETE) || ctrl && matches!(k, VK_V | VK_X);
                if edits {
                    self.keep(matches!(k, VK_BACK | VK_DELETE))
                }
                if self.t.key(k, ctrl) {
                    self.moved(edits)
                }
            }
        }
    }
    /// `x`, `y`: inside the text's own place. `on`: the mouse is held down and moves.
    pub fn press(&mut self, g: &Gfx, x: f32, y: f32, on: bool) -> bool {
        if on && !self.held {
            return false;
        }
        let y = y + self.scroll;
        let at = self.block(g).find(x, y.max(0.0));
        self.t.at = at;
        if !on {
            self.t.from = at
        }
        self.held = true;
        self.t.touched = Some(Instant::now());
        self.moved(false);
        true
    }
    pub fn let_go(&mut self) {
        self.held = false
    }
    pub fn paint(&mut self, g: &Gfx, r: Rect, on: bool, green: u32) {
        if self.w != r.w {
            self.w = r.w;
            self.block = None
        }
        let (at, line, (a, b)) = (self.t.at, self.line, self.t.part());
        let (lit, see) = (self.t.lit(), std::mem::take(&mut self.see));
        let k = self.block(g);
        let (x, y) = k.place(at);
        let high = k.high;
        if see {
            self.scroll = self.scroll.max(y + line - r.h).min(y)
        }
        self.scroll = self.scroll.clamp(0.0, (high - r.h).max(0.0));
        self.below = high - r.h - self.scroll;
        let top = r.y - self.scroll;
        let k = self.block(g);
        g.clip(Rect::new(r.x - 4.0, r.y, r.w + 8.0, r.h), || {
            for m in k.marks(a, b) {
                g.pill(
                    Rect::new(r.x + m.x, top + m.y + 1.0, m.w, m.h - 2.0),
                    3.0,
                    (WHITE, 0.2),
                )
            }
            k.paint(g, r.x, top, r, (WHITE, 1.0));
            if on && lit {
                g.fill(
                    Rect::new(
                        r.x + x.min(r.w - 1.5),
                        top + y + line * 0.14,
                        1.5,
                        line * 0.72,
                    ),
                    (green, 1.0),
                )
            }
        })
    }
}

// ---- Menu
pub struct Menu<T> {
    pub rows: Vec<(String, T)>,
    pub r: Rect,
    pub at: Option<usize>,
    /// What it belongs to: that stays lit.
    pub of: Act,
    began: Instant,
    up: bool,
    x: f32,
}
pub const MENU: f32 = 216.0;
impl<T: Clone> Menu<T> {
    /// Opens at x, y inside `room`. `up`: above that place. The last row has a line before it when `line` is set.
    pub fn new(
        of: Act,
        rows: Vec<(String, T)>,
        line: bool,
        x: f32,
        y: f32,
        up: bool,
        room: Rect,
    ) -> Menu<T> {
        let h = 12.0 + rows.len() as f32 * 34.0 + if line { 13.0 } else { 0.0 };
        let up = up || y + h > room.y + room.h - 8.0;
        let left = x.min(room.x + room.w - MENU - 8.0).max(room.x + 8.0);
        let top = if up { y - h } else { y }.max(room.y + 8.0);
        Menu {
            rows,
            r: Rect::new(left, top, MENU, h),
            at: None,
            of,
            began: Instant::now(),
            up,
            x,
        }
    }
    pub fn step(&mut self, n: i32) {
        let k = self.rows.len() as i32;
        self.at = Some(self.at.map_or(if n > 0 { 0 } else { k - 1 }, |a| {
            (a as i32 + n).rem_euclid(k)
        }) as usize)
    }
    pub fn moving(&self) -> bool {
        self.began.elapsed().as_millis() < 130
    }
    pub fn paint(&self, p: &mut Page, color: u32) {
        // Only the menu can be used while it is open.
        p.items.clear();
        p.clip = None;
        let g = p.g;
        let t = if p.flow.still {
            1.0
        } else {
            ease(
                [0.05, 0.7, 0.1, 1.0],
                self.began.elapsed().as_secs_f32() / 0.11,
            )
        };
        let line = self.r.h > 13.0 + 34.0 * self.rows.len() as f32;
        let k = 0.95 + 0.05 * t;
        let (ox, oy) = (
            self.x.clamp(self.r.x, self.r.x + self.r.w),
            if self.up {
                self.r.y + self.r.h
            } else {
                self.r.y
            },
        );
        let mut rows = vec![];
        for (i, (name, _)) in self.rows.iter().enumerate() {
            let last = line && i + 1 == self.rows.len();
            let b = Rect::new(
                self.r.x + 6.0,
                self.r.y + 6.0 + i as f32 * 34.0 + if last { 13.0 } else { 0.0 },
                self.r.w - 12.0,
                34.0,
            );
            p.items.push(Item {
                act: Act::Choice(i),
                r: b,
                name: name.clone(),
                kind: Kind::Button,
            });
            rows.push((b, last, name))
        }
        g.fade(t, || {
            g.at(k, ox - ox * k, oy - oy * k, || {
                for i in 0..10 {
                    let s = i as f32 * 2.4;
                    g.pill(
                        Rect::new(
                            self.r.x - s,
                            self.r.y - s + 8.0,
                            self.r.w + 2.0 * s,
                            self.r.h + 2.0 * s,
                        ),
                        14.0 + s,
                        (0, 0.05),
                    )
                }
                g.pill(self.r, 14.0, (color, 1.0));
                g.frame(
                    Rect::new(
                        self.r.x - 1.0,
                        self.r.y - 1.0,
                        self.r.w + 2.0,
                        self.r.h + 2.0,
                    ),
                    15.0,
                    1.0,
                    (WHITE, 0.1),
                );
                for (i, (b, last, name)) in rows.iter().enumerate() {
                    if *last {
                        g.fill(
                            Rect::new(b.x + 6.0, b.y - 7.0, b.w - 12.0, 1.0),
                            (WHITE, 0.12),
                        )
                    }
                    let on = self.at == Some(i);
                    if on {
                        g.pill(*b, 9.0, (WHITE, 0.1))
                    }
                    g.text(
                        name,
                        Rect::new(b.x + 12.0, b.y, b.w - 24.0, b.h),
                        13.5,
                        400,
                        Align::Left,
                        (if on { WHITE } else { 0xDDE1DF }, 1.0),
                    )
                }
            })
        })
    }
}

// ---- Note
pub struct Note {
    pub text: String,
    pub until: Instant,
    pub undo: bool,
}
impl Note {
    pub fn new(text: String, undo: bool) -> Option<Note> {
        Some(Note {
            text,
            until: Instant::now() + Duration::from_millis(if undo { 6000 } else { 2800 }),
            undo,
        })
    }
    /// Above the foot of the panel, in the middle.
    pub fn paint(&self, p: &mut Page, r: Rect, color: u32) {
        let g = p.g;
        let undo = if self.undo { 66.0 } else { 0.0 };
        let w = (g.width(&self.text, 13.0, 400) + 34.0 + undo).min(r.w - 40.0);
        let b = plate(g, r, w, color);
        g.text(
            &self.text,
            Rect::new(b.x + 16.0, b.y, b.w - 32.0 - undo, b.h),
            13.0,
            400,
            Align::Left,
            (INK, 1.0),
        );
        if self.undo {
            let u = Rect::new(b.x + b.w - 64.0, b.y + 4.0, 58.0, 32.0);
            let l = p.item(Act::Undo, u, "Undo", Kind::Button);
            p.light(u, 10.0, l);
            g.text("Undo", u, 13.0, 500, Align::Center, (WHITE, 1.0))
        }
    }
}

/// A small plate above the foot of the panel, in the middle.
fn plate(g: &Gfx, r: Rect, w: f32, color: u32) -> Rect {
    let b = Rect::new(r.x + (r.w - w) / 2.0, r.y + r.h - 110.0, w, 40.0);
    for i in 0..8 {
        let s = i as f32 * 2.2;
        g.pill(
            Rect::new(b.x - s, b.y - s + 6.0, b.w + 2.0 * s, b.h + 2.0 * s),
            12.0 + s,
            (0, 0.05),
        )
    }
    g.pill(b, 12.0, (color, 1.0));
    g.frame(b, 12.0, 1.0, (WHITE, 0.12));
    b
}

// ---- Several at once
/// What you selected with Ctrl or Shift, in the order you did it.
#[derive(Default)]
pub struct Picked {
    pub ids: Vec<String>,
    /// Where a row begins: the last one you clicked without Shift.
    from: Option<String>,
    /// The converter can make something of them together.
    pub fits: bool,
}
/// Start can show one file twice, for its name and for the words in it. The part before the line tells them apart.
fn bare(id: &str) -> &str {
    id.rsplit('|').next().unwrap_or(id)
}
impl Picked {
    pub fn has(&self, id: &str) -> bool {
        self.ids.iter().any(|i| i == bare(id))
    }
    pub fn clear(&mut self) {
        *self = Picked::default()
    }
    /// Ctrl adds one or takes it away again. Shift takes the whole row from the last one to this one. `all`: what can be selected, in the order it stands there.
    pub fn pick(&mut self, id: &str, (ctrl, shift): (bool, bool), all: &[&str]) {
        let at = |x: &str| all.iter().position(|a| *a == x);
        let from = self.from.as_deref().filter(|_| shift);
        let row = from.and_then(at).zip(at(id));
        if !ctrl {
            self.ids.clear()
        }
        if let Some((a, b)) = row {
            for x in &all[a.min(b)..=a.max(b)] {
                if !self.has(x) {
                    self.ids.push(bare(x).into())
                }
            }
        } else {
            if self.has(id) {
                self.ids.retain(|i| i != bare(id))
            } else {
                self.ids.push(bare(id).into())
            }
            self.from = Some(id.into())
        }
        self.fits = crate::ring::fits(&self.ids)
    }
    /// How a selected thing looks.
    pub fn mark(&self, g: &Gfx, id: &str, r: Rect, radius: f32) {
        if self.has(id) {
            let r = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
            g.pill(r, radius, (WHITE, 0.1));
            g.frame(r, radius, 1.5, (WHITE, 0.55))
        }
    }
    pub fn say(&self, id: &str, name: &str) -> String {
        format!("{name}{}", if self.has(id) { ", selected" } else { "" })
    }
    /// How many there are, and what you can do with all of them: on a plate of this colour, or without one in the foot of the panel.
    pub fn paint(&self, p: &mut Page, r: Rect, color: Option<u32>, text: &str, can: &[(u8, &str)]) {
        let g = p.g;
        let n = self.ids.len();
        let text = format!("{n} selected{text}");
        let long = g.width(&text, 13.0, 400);
        let wide = |t: &str| g.width(t, 13.0, 500) + 24.0;
        let all: f32 = can.iter().map(|c| wide(c.1)).sum();
        let b = match color {
            Some(c) => plate(g, r, 16.0 + long + 12.0 + all + 40.0, c),
            None => Rect::new(r.x + 15.0, r.y + r.h - 48.0, r.w - 27.0, 40.0),
        };
        g.text(
            &text,
            Rect::new(b.x + 16.0, b.y, long + 2.0, b.h),
            13.0,
            400,
            Align::Left,
            (INK, 1.0),
        );
        let mut x = b.x + 16.0 + long + 12.0;
        for (i, name) in can {
            let u = Rect::new(x, b.y + 4.0, wide(name), 32.0);
            let l = p.item(
                Act::Many(*i),
                u,
                &format!("{name}, {n} selected"),
                Kind::Button,
            );
            p.light(u, 10.0, l);
            g.text(name, u, 13.0, 500, Align::Center, (WHITE, 1.0));
            x += u.w
        }
        let u = Rect::new(b.x + b.w - 37.0, b.y + 4.0, 32.0, 32.0);
        let l = p.item(Act::Many(0), u, "Select nothing", Kind::Button);
        p.light(u, 10.0, l);
        g.icon(
            "M5.5 5.5l9 9M14.5 5.5l-9 9",
            u.x + 16.0,
            u.y + 16.0,
            16.0,
            1.5,
            (mix(SOFT, WHITE, l), 1.0),
            false,
        )
    }
}

// ---- A list that scrolls
/// Things in a list, with places that do not change when it scrolls.
#[derive(Default)]
pub struct List {
    pub spots: Vec<(Act, Rect)>,
    pub high: f32,
    pub scroll: f32,
    pub view: Rect,
}
impl List {
    pub fn most(&self) -> f32 {
        (self.high - self.view.h).max(0.0)
    }
    pub fn move_by(&mut self, d: f32) {
        self.scroll = (self.scroll + d).clamp(0.0, self.most())
    }
    /// The nearest thing in the direction of an arrow key.
    pub fn nearest(&self, cur: Option<&Act>, dx: f32, dy: f32) -> Option<Act> {
        let Some((_, c)) = self.spots.iter().find(|s| Some(&s.0) == cur) else {
            return if dy < 0.0 {
                None
            } else {
                self.spots.first().map(|s| s.0.clone())
            };
        };
        let (x, y) = c.mid();
        self.spots
            .iter()
            .filter_map(|(a, r)| {
                let (u, v) = r.mid();
                let (ahead, side) = if dx != 0.0 {
                    ((u - x) * dx, (v - y).abs())
                } else {
                    ((v - y) * dy, (u - x).abs())
                };
                (Some(a) != cur && ahead >= 6.0 && (dx == 0.0 || side <= c.h / 2.0))
                    .then_some((ahead * 12.0 + side, a))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1.clone())
    }
    /// Scrolls just far enough to see it.
    pub fn reveal(&mut self, a: &Act) {
        if let Some((_, r)) = self.spots.iter().find(|s| s.0 == *a) {
            let (top, end) = (r.y - 34.0, r.y + r.h + 34.0 - self.view.h);
            self.scroll = self.scroll.max(end).min(top).clamp(0.0, self.most())
        }
    }
}

// ---- Pictures
/// Finds pictures on a thread of its own, so a slow disk never stops the desktop.
pub struct Shelf {
    pics: HashMap<String, Option<Pics>>,
    ask: Sender<(String, String)>,
    news: Receiver<(String, Option<(Vec<u8>, u32, u32)>)>,
    asked: RefCell<HashSet<String>>,
}
impl Shelf {
    pub fn new(tell: isize, message: u32) -> Shelf {
        let ((ask, asked), (say, news)) = (channel::<(String, String)>(), channel());
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            while let Ok((key, from)) = asked.recv() {
                let p = apps::shell_pixels(&from);
                if say.send((key, p)).is_err() {
                    return;
                }
                let _ = unsafe {
                    PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0))
                };
            }
        });
        Shelf {
            pics: HashMap::new(),
            ask,
            news,
            asked: Default::default(),
        }
    }
    /// True when new pictures came.
    pub fn collect(&mut self, g: &Gfx) -> bool {
        let mut new = false;
        while let Ok((k, p)) = self.news.try_recv() {
            let p = p.and_then(|(px, w, h)| apps::both(g, &px, w, h));
            self.pics.insert(k, p);
            new = true
        }
        new
    }
    pub fn want(&self, id: &str) {
        let key = look(id);
        if self.asked.borrow_mut().insert(key.clone()) {
            let _ = self.ask.send((key, id.into()));
        }
    }
    /// Files are many. Their pictures are only kept while a panel is open.
    pub fn tidy(&mut self) {
        let keep = |k: &String| k.starts_with("shell:");
        self.pics.retain(|k, _| keep(k));
        self.asked.get_mut().retain(|k| keep(k))
    }
    /// Draws the picture of an app or file. `lit`: 0 grey, 1 in colour.
    pub fn draw(&self, g: &Gfx, id: &str, name: &str, r: Rect, lit: f32) {
        self.want(id);
        match self.pics.get(&look(id)) {
            Some(Some(p)) => {
                if lit < 1.0 {
                    g.picture(&p.grey, r, 0.86 * (1.0 - lit))
                }
                if lit > 0.0 {
                    g.picture(&p.full, r, lit)
                }
            }
            Some(None) => {
                g.pill(r, r.w * 0.26, (WHITE, 0.12));
                g.text(
                    &name.chars().take(1).collect::<String>().to_uppercase(),
                    r,
                    r.w * 0.5,
                    500,
                    Align::Center,
                    (mix(REST, WHITE, lit), 1.0),
                )
            }
            None => g.pill(r, r.w * 0.26, (WHITE, 0.05)),
        }
    }
}
/// Files of one type share a picture, except those that bring their own.
fn look(id: &str) -> String {
    if id.starts_with("shell:") || id.ends_with('\\') {
        return id.into();
    }
    let name = id.rsplit('\\').next().unwrap_or(id).to_lowercase();
    match name.rsplit_once('.') {
        Some((a, x))
            if !a.is_empty()
                && x.len() < 8
                && !matches!(x, "exe" | "lnk" | "url" | "ico" | "appref-ms") =>
        {
            format!("*.{x}")
        }
        _ => id.into(),
    }
}
pub fn file_name(path: &str) -> String {
    let n = path.trim_end_matches('\\').rsplit('\\').next();
    n.unwrap_or(path).into()
}
/// Words as a web address writes them.
pub fn web(s: &str) -> String {
    let one = |b: u8| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
        b => format!("%{b:02X}"),
    };
    s.bytes().map(one).collect()
}
/// What a file is, in plain words.
pub fn what(name: &str, folder: bool) -> String {
    if folder {
        return "Folder".into();
    }
    let x = name
        .rsplit_once('.')
        .map(|x| x.1.to_lowercase())
        .unwrap_or_default();
    match x.as_str() {
        "docx" | "doc" => "Word document",
        "xlsx" | "xls" => "Excel sheet",
        "pptx" | "ppt" => "PowerPoint slides",
        "pdf" => "PDF",
        "txt" | "md" => "Text file",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => "Picture",
        "mp4" | "mkv" | "mov" | "avi" | "webm" => "Video",
        "mp3" | "wav" | "m4a" | "flac" | "ogg" => "Sound",
        "zip" | "rar" | "7z" => "Zip file",
        "html" | "htm" => "Web page",
        "exe" | "msi" => "Program",
        "lnk" | "url" => "Shortcut",
        "" => "File",
        _ => return format!("{} file", x.to_uppercase()),
    }
    .into()
}

// ---- Installed apps
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// What Windows opens, like shell:AppsFolder\...
    pub id: String,
    pub name: String,
    pub low: String,
    /// The program itself, when there is one you can look at.
    pub target: String,
    /// The same name the strip uses for it.
    pub key: String,
}
/// True for things that sit between the apps but are not apps: web links, manuals, folders, uninstallers.
fn not_an_app(id: &str, low: &str) -> bool {
    let id = id.to_lowercase();
    id.starts_with("http")
        || low.starts_with("uninstall")
        || [
            ".url", ".htm", ".html", ".chm", ".txt", ".pdf", ".rtf", ".md",
        ]
        .iter()
        .any(|x| id.ends_with(x))
        || id
            .rsplit_once('\\')
            .is_some_and(|(_, n)| !n.contains('.') && !id.contains("://"))
}
pub fn installed(tell: isize, message: u32) -> Receiver<Vec<Entry>> {
    let (say, news) = channel();
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut v: Vec<Entry> = apps::folder_of_apps()
            .into_iter()
            .filter_map(|(id, name, target)| {
                let low = find::fold(&name);
                if name.is_empty() || not_an_app(&id, &low) {
                    return None;
                }
                let key = if id.contains('!') || id.contains("_crx_") || target.is_empty() {
                    id.to_lowercase()
                } else {
                    target.to_lowercase()
                };
                Some(Entry {
                    id: format!("shell:AppsFolder\\{id}"),
                    low,
                    target,
                    key,
                    name,
                })
            })
            .collect();
        v.sort_by(|a, b| a.low.cmp(&b.low).then(a.id.cmp(&b.id)));
        let _ = say.send(v);
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
        find::JOBS.get_or_init(|| {
            let all = apps::jobs().into_iter().map(|n| (find::fold(&n), n));
            // Internet Explorer is gone, but its jobs are still in the list.
            all.filter(|(low, _)| !low.contains("internet explorer"))
                .map(|(low, n)| (n, low))
                .collect()
        });
    });
    news
}

/// Writes next to the old file first, and only when all of it is on the disk it takes its place. So a power cut never leaves half a file.
pub fn save(name: &str, text: &str) -> std::io::Result<()> {
    save_to(&crate::safety::mine().join(name), text)
}
pub fn save_to(f: &std::path::Path, text: impl AsRef<[u8]>) -> std::io::Result<()> {
    let new = f.with_extension("new");
    let mut o = std::fs::File::create(&new)?;
    std::io::Write::write_all(&mut o, text.as_ref())?;
    o.sync_all()?;
    drop(o);
    std::fs::rename(new, f)
}
/// None: there is no such file, or it can't be read and was put aside.
pub fn load(name: &str) -> Option<String> {
    load_from(&crate::safety::mine().join(name))
}
fn load_from(f: &std::path::Path) -> Option<String> {
    use std::io::ErrorKind::*;
    for _ in 0..10 {
        match std::fs::read_to_string(f) {
            Ok(t) => return Some(t),
            Err(e) if e.kind() == NotFound => return None,
            Err(e) if e.kind() == InvalidData => break,
            // Another program, like a virus scanner, may hold it for a moment.
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    // shortcut: a file that stays locked can't be put aside either. Make `save` refuse it if that ever happens.
    aside(f);
    None
}
/// Out of the way, so that the next save never writes over something Quanta does not understand.
pub fn aside(f: &std::path::Path) {
    let (name, end) = (f.file_stem(), f.extension());
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let _ = std::fs::rename(f, f.with_file_name(format!("{}-not-read.{}", part(name), part(end))));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unreadable_is_put_aside() {
        let d = std::env::temp_dir().join(format!("quanta-bits-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("list.txt");
        assert!(load_from(&f).is_none());
        save_to(&f, "one").unwrap();
        assert_eq!(load_from(&f).as_deref(), Some("one"));
        std::fs::write(&f, [0xFF, 0xFE, 0xFF]).unwrap();
        assert!(load_from(&f).is_none() && !f.exists());
        save_to(&f, "new").unwrap();
        assert_eq!(std::fs::read(d.join("list-not-read.txt")).unwrap(), [0xFF, 0xFE, 0xFF]);
        std::fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn text_box() {
        let mut t = Text::empty(10);
        t.put("abc def");
        assert!(t.key(VK_BACK, true));
        assert_eq!(t.s, "abc ");
        t.put("کتاب");
        t.key(VK_HOME, false);
        t.put("x\n");
        assert_eq!(t.s, "xabc کتاب");
        t.put("123456");
        assert_eq!((t.s.as_str(), t.s.chars().count()), ("x1abc کتاب", 10));
        t.key(VK_A, true);
        t.put("");
        assert_eq!(t.s, "");
        t.key(VK_BACK, false);
        t.key(VK_LEFT, true);
        assert_eq!(t.s, "");
        let mut t = Text::new("کتاب", 40);
        // The first letter typed takes the place of the old name.
        t.put("n");
        assert_eq!(t.s, "n");
    }
    #[test]
    fn several() {
        let all = ["f|a.pdf", "f|b.txt", "f|c.zip", "t|a.pdf", "t|d.png"];
        let mut s = Picked::default();
        let ids = |s: &Picked| s.ids.join(" ");
        let (ctrl, shift) = ((true, false), (false, true));
        s.pick(all[2], ctrl, &all);
        assert!(!s.fits);
        s.pick(all[0], ctrl, &all);
        assert_eq!(ids(&s), "c.zip a.pdf");
        // The same file further down is the same file, and it takes it away again.
        assert!(s.has(all[3]) && s.fits);
        s.pick(all[3], ctrl, &all);
        assert_eq!(ids(&s), "c.zip");
        // A row begins at the one you clicked last, also when that one is no longer selected.
        s.pick(all[4], shift, &all);
        assert_eq!(ids(&s), "a.pdf d.png");
        s.pick(all[1], shift, &all);
        assert_eq!(ids(&s), "b.txt c.zip a.pdf");
        s.pick(all[4], (true, true), &all);
        assert_eq!(ids(&s), "b.txt c.zip a.pdf d.png");
        s.clear();
        s.pick(all[1], shift, &all);
        assert_eq!(ids(&s), "b.txt");
    }
    #[test]
    fn arrows() {
        let l = List {
            spots: (0..6)
                .map(|i| {
                    (
                        Act::Choice(i),
                        Rect::new((i % 3) as f32 * 90.0, (i / 3) as f32 * 80.0, 90.0, 80.0),
                    )
                })
                .collect(),
            high: 160.0,
            scroll: 0.0,
            view: Rect::new(0.0, 0.0, 270.0, 100.0),
        };
        let go = |c: usize, x, y| l.nearest(Some(&Act::Choice(c)), x, y);
        assert_eq!(go(0, 1.0, 0.0), Some(Act::Choice(1)));
        assert_eq!(go(1, 0.0, 1.0), Some(Act::Choice(4)));
        assert_eq!(go(2, 1.0, 0.0), None);
        assert_eq!(l.nearest(None, 0.0, 1.0), Some(Act::Choice(0)));
        assert_eq!(l.nearest(None, 0.0, -1.0), None);
    }
    #[test]
    fn only_apps() {
        let no = |id: &str, n: &str| not_an_app(id, &find::fold(n));
        assert!(no("https://nodejs.org/", "Node.js website"));
        assert!(no("{GUID}\\WinRAR\\WinRAR.chm", "WinRAR help"));
        assert!(no("C:\\Users\\a\\uploads", "uploads"));
        assert!(no("Microsoft.AutoGenerated.{A}", "Uninstall Node.js"));
        assert!(!no("steam://rungameid/1", "Game"));
        assert!(!no("Microsoft.Office.WINWORD.EXE.15", "Word"));
        assert!(!no("{GUID}\\services.msc", "Services"));
        assert_eq!(look("C:\\a\\Report.PDF"), "*.pdf");
        assert_eq!(look("C:\\a\\b.lnk"), "C:\\a\\b.lnk");
    }
}
