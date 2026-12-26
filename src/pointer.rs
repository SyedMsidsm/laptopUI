//! The pointer panel: three sets, all 17 shapes, and a board to draw your own. Drawing them and giving them to Windows is in cursor.rs.
use crate::{
    bits::List,
    cursor::{self, BUSY, Drawn, Form, Look, Own, Piece, ROLES, Set},
    gfx::*,
    ui::*,
};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};
use windows::Win32::{Graphics::Direct2D::ID2D1Bitmap, UI::Input::KeyboardAndMouse::*};

pub const WIDE: f32 = 600.0;
const HEAD: f32 = 72.0;
const FOOT: f32 = 57.0;
const MOVE: u8 = 0;
const BRUSH: u8 = 1;
const RUB: u8 = 6;
const TOOLS: [(&str, &str); 7] = [
    (
        "Move a piece or its corners",
        "M4 3.4l11.6 4.7-5.1 2.2-2.2 5.3z",
    ),
    (
        "Brush",
        "M3.2 16.8c2.8 0 4.4-.8 4.4-2.8a2 2 0 0 0-3.9-.5c-.3 1.2.3 2.2-.5 3.3zM7.2 12.2L15.6 3.6a1.2 1.2 0 0 1 1.7 1.7L8.8 13.6",
    ),
    ("Line", "M4 16L16 4"),
    ("Ring", "M10 3.2a6.8 6.8 0 1 0 0 13.6a6.8 6.8 0 1 0 0-13.6z"),
    ("Square", "M4 4h12v12H4z"),
    ("Triangle", "M10 3.8l7 12.4H3z"),
    (
        "Rub out a piece",
        "M8 16.4l-4.2-4.2a1.4 1.4 0 0 1 0-2l6-6a1.4 1.4 0 0 1 2 0l4.2 4.2a1.4 1.4 0 0 1 0 2L10 16.4H8zM7 7.2l6.2 6.2M10 16.4h6.6",
    ),
];
const INKS: [(&str, u32); 3] = [("White", INK), ("Black", 0x08090A), ("Green", GREEN)];

enum Drag {
    Rub,
    Grip(usize),
    Spot,
    Piece(usize, bool),
    Draw(Vec<[f32; 2]>),
}
struct Hold {
    what: Drag,
    from: [f32; 2],
    all: Vec<Piece>,
    hot: [f32; 2],
    sel: Option<usize>,
}
/// What the next piece looks like.
#[derive(Clone, Copy)]
struct Ink {
    c: u32,
    e: Option<u32>,
    w: f32,
    full: bool,
}
pub struct Pointer {
    step: Option<usize>,
    tool: u8,
    sel: Option<usize>,
    ink: Ink,
    past: Vec<Own>,
    next: Vec<Own>,
    live: Option<Drawn>,
    hold: Option<Hold>,
    /// The colour you mix for the edge or the inside: colour, strength, light.
    mix: Option<(bool, [f32; 3])>,
    /// A slider that moves through many values is one step to undo.
    slid: Option<(u8, Instant)>,
    list: List,
    /// Where the board stands.
    board: Rect,
    art: HashMap<String, (u64, ID2D1Bitmap)>,
    /// Busy turns while you point at it: the time of its next picture.
    pub turn_at: Option<Instant>,
    born: Instant,
    /// The keyboard should go here.
    pub want: Option<Act>,
    /// Windows and the file should hear of a change.
    pub fresh: bool,
}

fn round(p: [f32; 2]) -> [f32; 2] {
    p.map(|v| (v * 5.0).round() / 5.0)
}
fn far(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
/// Only pieces with few corners show them.
fn corners(q: Option<&Piece>) -> &[[f32; 2]] {
    q.map_or(&[], |q| if q.p.len() < 13 { &q.p } else { &[] })
}
/// Fewer points, the same line.
fn thin(p: &[[f32; 2]], by: f32) -> Vec<[f32; 2]> {
    let (Some(&a), Some(&z)) = (p.first(), p.last()) else {
        return vec![];
    };
    let len = far(a, z);
    let off = |q: &[f32; 2]| {
        if len < 0.01 {
            far(*q, a)
        } else {
            ((z[0] - a[0]) * (a[1] - q[1]) - (a[0] - q[0]) * (z[1] - a[1])).abs() / len
        }
    };
    let (at, most) = p
        .iter()
        .map(off)
        .enumerate()
        .fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    if p.len() < 3 || most <= by {
        return if p.len() == 1 { vec![a] } else { vec![a, z] };
    }
    let mut v = thin(&p[..=at], by);
    v.pop();
    v.extend(thin(&p[at..], by));
    v
}
fn rgb([h, s, v]: [f32; 3]) -> u32 {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [5.0, 3.0, 1.0]
        .iter()
        .fold(0, |c, n| c << 8 | (f(*n) * 255.0).round() as u32)
}
fn hsv(c: u32) -> [f32; 3] {
    let [r, g, b] = [16, 8, 0].map(|s| (c >> s & 255) as f32 / 255.0);
    let (v, low) = (r.max(g).max(b), r.min(g).min(b));
    let d = v - low;
    let h = if d == 0.0 {
        0.0
    } else if v == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if v == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, if v > 0.0 { d / v } else { 0.0 }, v]
}

impl Pointer {
    pub fn new() -> Pointer {
        Pointer {
            step: None,
            tool: MOVE,
            sel: None,
            ink: Ink {
                c: INK,
                e: Some(GREEN),
                w: 1.6,
                full: true,
            },
            past: vec![],
            next: vec![],
            live: None,
            hold: None,
            mix: None,
            slid: None,
            list: List::default(),
            board: Rect::default(),
            art: HashMap::new(),
            turn_at: None,
            born: Instant::now(),
            want: None,
            fresh: false,
        }
    }
    pub fn moving(&self) -> bool {
        self.turn_at.is_some_and(|t| t <= Instant::now())
    }
    pub fn scroll(&mut self, d: f32) {
        self.list.move_by(d)
    }
    /// Which of Windows' pointers the mouse shows on this thing.
    pub fn shows(&self, a: Option<&Act>) -> Option<u32> {
        match a? {
            Act::Role(i) => Some(ROLES[*i as usize].2),
            Act::Try => self.step.map(|i| ROLES[i].2),
            Act::Board if self.tool != MOVE => Some(32515),
            _ => None,
        }
    }
    /// Esc: first out of the board. False: nothing left to go back from.
    pub fn back(&mut self) -> bool {
        let Some(i) = self.step.take() else {
            return false;
        };
        self.hold = None;
        self.live = None;
        self.sel = None;
        self.mix = None;
        self.want = Some(Act::Role(i as u8));
        true
    }

    // ---- Changes
    fn open(&mut self, l: &mut Look, role: usize) {
        self.step = Some(role);
        self.fresh |= l.set != Set::Yours;
        l.set = Set::Yours;
        self.tool = MOVE;
        self.past.clear();
        self.next.clear();
        self.live = None;
        self.slid = None;
        self.choose(l, Some(0));
        self.want = Some(Act::Back)
    }
    fn now(&self, l: &Look) -> Vec<Piece> {
        self.step.map_or(vec![], |r| l.pieces(r, Set::Yours))
    }
    fn hot(&self, l: &Look) -> [f32; 2] {
        l.hot(self.step.unwrap_or(0), Set::Yours)
    }
    fn choose(&mut self, l: &Look, i: Option<usize>) {
        let all = self.now(l);
        self.sel = i.filter(|i| *i < all.len());
        if let Some(q) = self.sel.map(|i| &all[i]) {
            self.ink = Ink {
                c: q.c,
                e: q.e,
                w: q.w,
                full: q.full,
            }
        }
        if let Some((edge, _)) = self.mix {
            self.start_mix(edge)
        }
    }
    fn keep(&mut self, l: &Look) {
        if self.past.len() > 60 {
            self.past.remove(0);
        }
        self.past.push(l.own.clone());
        self.next.clear()
    }
    /// Every change is live and can be undone.
    fn save(&mut self, l: &mut Look, pieces: Vec<Piece>, hot: [f32; 2]) {
        self.keep(l);
        self.put(l, pieces, hot);
        self.slid = None
    }
    fn put(&mut self, l: &mut Look, pieces: Vec<Piece>, hot: [f32; 2]) {
        let Some(role) = self.step else { return };
        l.own[role] = Some(Drawn { pieces, hot });
        self.live = None;
        self.fresh = true
    }
    fn undo(&mut self, l: &mut Look, back: bool) {
        let (from, to) = if back {
            (&mut self.past, &mut self.next)
        } else {
            (&mut self.next, &mut self.past)
        };
        if let Some(o) = from.pop() {
            to.push(std::mem::replace(&mut l.own, o));
            self.live = None;
            self.hold = None;
            self.slid = None;
            self.fresh = true;
            self.choose(l, self.sel)
        }
    }
    /// The colours, the thickness and the fill change the chosen piece, or the next one you draw. `slide`: which slider.
    fn paint_with(&mut self, l: &mut Look, slide: Option<u8>, f: impl Fn(&mut Ink)) {
        f(&mut self.ink);
        let mut all = self.now(l);
        let Some(q) = self.sel.and_then(|i| all.get_mut(i)) else {
            return;
        };
        let mut k = Ink {
            c: q.c,
            e: q.e,
            w: q.w,
            full: q.full,
        };
        f(&mut k);
        (q.c, q.e, q.w, q.full) = (k.c, k.e, k.w, k.full);
        let same = slide.is_some()
            && self
                .slid
                .is_some_and(|s| Some(s.0) == slide && s.1.elapsed().as_millis() < 1200);
        if !same {
            self.keep(l)
        }
        let hot = self.hot(l);
        self.put(l, all, hot);
        self.slid = slide.map(|s| (s, Instant::now()))
    }
    fn start_mix(&mut self, edge: bool) {
        let c = if edge {
            self.ink.e.unwrap_or(INK)
        } else {
            self.ink.c
        };
        let mut m = hsv(c);
        // From white or black the first slider would show nothing.
        if INKS.iter().any(|i| i.1 == c) {
            m = [0.53, 0.7, 1.0]
        }
        self.mix = Some((edge, m))
    }
    /// A slider was moved, 0 to 100.
    pub fn set(&mut self, l: &mut Look, a: &Act, v: u8) {
        let f = v as f32 / 100.0;
        match a {
            Act::Glow => {
                l.glow = v;
                self.fresh = true
            }
            Act::Thick => {
                let w = ((0.4 + 5.6 * f) * 10.0).round() / 10.0;
                self.paint_with(l, Some(3), |k| k.w = w)
            }
            Act::Mix(i) => {
                if let Some((edge, m)) = &mut self.mix {
                    m[*i as usize] = f;
                    let (edge, c) = (*edge, rgb(*m));
                    self.paint_with(l, Some(*i), |k| if edge { k.e = Some(c) } else { k.c = c })
                }
            }
            _ => {}
        }
    }
    /// True: the panel should close.
    pub fn act(&mut self, l: &mut Look, a: &Act) -> bool {
        match a {
            Act::Close => return true,
            Act::Wear(i) => {
                let set = [Set::Quanta, Set::Yours, Set::Windows][*i as usize];
                if set == Set::Yours && !l.edited() {
                    self.open(l, 0)
                } else {
                    l.set = set;
                    self.list.scroll = 0.0;
                    self.fresh = true
                }
            }
            Act::Role(i) => self.open(l, *i as usize),
            Act::Glass => {
                l.glass = !l.glass;
                self.fresh = true
            }
            Act::Back => {
                self.back();
            }
            Act::Undo => self.undo(l, true),
            Act::Redo => self.undo(l, false),
            Act::Again => {
                if let Some(r) = self.step.filter(|r| l.own[*r].is_some()) {
                    self.keep(l);
                    l.own[r] = None;
                    self.live = None;
                    self.fresh = true;
                    self.choose(l, Some(0))
                }
            }
            Act::Brush(i) => {
                self.tool = *i;
                if *i != MOVE {
                    self.sel = None
                }
            }
            Act::Inside(i) => self.paint_with(l, None, |k| k.c = INKS[*i as usize].1),
            Act::Rim(i) => self.paint_with(l, None, |k| {
                k.e = (*i as usize).checked_sub(1).map(|i| INKS[i].1)
            }),
            Act::AnyInk(edge) => {
                if self.mix.is_some_and(|m| m.0 == *edge) {
                    self.mix = None
                } else {
                    self.start_mix(*edge)
                }
            }
            Act::Full => {
                let on = !self.ink.full;
                self.paint_with(l, None, |k| k.full = on)
            }
            _ => {}
        }
        if matches!(a, Act::Inside(_) | Act::Rim(_)) {
            self.mix = None
        }
        false
    }

    // ---- The board
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let k = 32.0 / self.board.w.max(1.0);
        [(x - self.board.x) * k, (y - self.board.y) * k].map(|v| v.clamp(0.0, 32.0))
    }
    fn hit(g: &Gfx, all: &[Piece], [x, y]: [f32; 2]) -> Option<usize> {
        [false, true]
            .into_iter()
            .find_map(|more| all.iter().rposition(|q| q.touched(g, x, y, more)))
    }
    /// The mouse went down on the board. True: it belongs to the drawing.
    pub fn press(&mut self, g: &Gfx, l: &mut Look, hit: Option<&Item>, x: f32, y: f32) -> bool {
        if hit.is_none_or(|i| i.act != Act::Board) {
            return false;
        }
        // The arrow keys and Delete then work on the piece you clicked.
        self.want = Some(Act::Board);
        let (all, at, hot) = (self.now(l), self.at(x, y), self.hot(l));
        let grab = 14.0 / self.board.w.max(1.0) * 32.0;
        let grip = corners(self.sel.and_then(|i| all.get(i)))
            .iter()
            .map(|p| far(*p, at))
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, d)| *d < grab && *d <= far(hot, at));
        let what = if self.tool == RUB {
            Drag::Rub
        } else if let Some((i, _)) = grip {
            Drag::Grip(i)
        } else if far(hot, at) < grab {
            Drag::Spot
        } else if self.tool == MOVE {
            let i = Self::hit(g, &all, at);
            self.choose(l, i);
            match i {
                Some(i) => Drag::Piece(i, false),
                None => return true,
            }
        } else {
            Drag::Draw(vec![at])
        };
        let rub = matches!(what, Drag::Rub);
        self.hold = Some(Hold {
            what,
            from: at,
            all,
            hot,
            sel: self.sel,
        });
        if rub {
            self.drag(g, l, x, y);
        }
        true
    }
    /// The mouse moves. True: something of the drawing moves with it.
    pub fn drag(&mut self, g: &Gfx, l: &mut Look, x: f32, y: f32) -> bool {
        let at = self.at(x, y);
        let Some(mut h) = self.hold.take() else {
            return false;
        };
        let (mut pieces, mut hot) = (h.all.clone(), h.hot);
        match &mut h.what {
            Drag::Rub => {
                let mut all = self.now(l);
                let mut more = true;
                if let Some(i) = Self::hit(g, &all, at) {
                    all.remove(i);
                    // What is left over from Quanta's shape after the last piece must not be rubbed out too.
                    more = !all.is_empty();
                    self.save(l, all, hot);
                    self.sel = None
                }
                if more {
                    self.hold = Some(h)
                }
                return true;
            }
            Drag::Spot => hot = round(at),
            Drag::Grip(k) => {
                if let Some(p) = h.sel.and_then(|i| pieces.get_mut(i)?.p.get_mut(*k)) {
                    *p = round(at)
                }
            }
            Drag::Piece(i, begun) => {
                if !*begun && far(at, h.from) < 0.3 {
                    self.hold = Some(h);
                    return true;
                }
                *begun = true;
                shift(
                    &mut pieces[*i],
                    round([at[0] - h.from[0], at[1] - h.from[1]]),
                )
            }
            Drag::Draw(v) => {
                if self.tool != BRUSH {
                    v.truncate(1);
                    v.push(at)
                } else if v.last().is_none_or(|p| far(*p, at) > 0.35) {
                    v.push(at)
                }
                pieces.extend(self.make(v, true))
            }
        }
        self.live = Some(Drawn { pieces, hot });
        self.hold = Some(h);
        true
    }
    pub fn release(&mut self, l: &mut Look) {
        let Some(h) = self.hold.take() else { return };
        if let Drag::Draw(v) = &h.what {
            // A dot of the brush needs no movement.
            let new = self
                .make(v, false)
                .filter(|_| self.live.is_some() || self.tool == BRUSH);
            self.live = None;
            if let Some(q) = new {
                let n = h.all.len();
                self.save(l, [h.all, vec![q]].concat(), h.hot);
                self.sel = (self.tool != BRUSH).then_some(n)
            }
        } else if let Some(d) = self.live.take() {
            self.save(l, d.pieces, d.hot)
        }
    }
    fn make(&self, v: &[[f32; 2]], live: bool) -> Option<Piece> {
        let (a, z) = (*v.first()?, *v.last()?);
        let big = v.iter().map(|p| far(*p, a)).fold(0.0, f32::max);
        let k = self.ink;
        let new = |form, p, closed, full| Piece {
            form,
            p,
            at: [0.0, 0.0, 1.0],
            w: k.w,
            c: k.c,
            e: k.e,
            closed,
            full,
        };
        if big < 1.0 && (self.tool != BRUSH || live) {
            return None;
        }
        let (s, e) = (round(a), round(z));
        Some(match self.tool {
            BRUSH => {
                let closed = v.len() > 8 && big > 3.0 && far(a, z) < 2.2;
                let mut p = v.to_vec();
                if !live {
                    p = thin(&p, 0.14).into_iter().map(round).collect()
                }
                if p.len() == 1 {
                    p.push([p[0][0] + 0.01, p[0][1]])
                }
                new(Form::Curve, p, closed, closed && k.full)
            }
            2 => new(Form::Poly, vec![s, e], false, false),
            3 => new(Form::Ring, vec![s, e], false, k.full),
            4 => new(Form::Box, vec![s, e], false, k.full),
            _ => new(
                Form::Poly,
                vec![[(s[0] + e[0]) / 2.0, s[1]], e, [s[0], e[1]]],
                true,
                k.full,
            ),
        })
    }

    // ---- The keyboard. `extra`: Ctrl, and with Tab the shift key.
    pub fn key(
        &mut self,
        l: &mut Look,
        k: VIRTUAL_KEY,
        extra: bool,
        focus: Option<&Act>,
        items: &[Item],
    ) -> Option<Act> {
        if self.step.is_some() && extra && matches!(k, VK_Z | VK_Y) {
            self.undo(l, k == VK_Z);
            return None;
        }
        let way = match k {
            VK_LEFT => [-1.0, 0.0],
            VK_RIGHT => [1.0, 0.0],
            VK_UP => [0.0, -1.0],
            VK_DOWN => [0.0, 1.0],
            _ => [0.0, 0.0],
        };
        let arrow = way != [0.0, 0.0];
        if focus == Some(&Act::Board) && self.hold.is_none() {
            let mut all = self.now(l);
            let hot = self.hot(l);
            match (k, self.sel.filter(|i| *i < all.len())) {
                (VK_SPACE | VK_RETURN, s) => {
                    let to = s.map_or(0, |i| i + 1) % all.len().max(1);
                    self.choose(l, Some(to));
                    return None;
                }
                (VK_DELETE | VK_BACK, Some(i)) => {
                    all.remove(i);
                    self.save(l, all, hot);
                    self.sel = None;
                    return None;
                }
                (_, Some(i)) if arrow => {
                    shift(&mut all[i], way.map(|v| v * 0.4));
                    self.save(l, all, hot);
                    return None;
                }
                _ if arrow => return None,
                _ => {}
            }
        }
        let here = items.iter().position(|i| Some(&i.act) == focus);
        if let (Some(Kind::Slider(v)), true) = (here.map(|i| &items[i].kind), way[0] != 0.0) {
            let v = (*v as i32 + way[0] as i32 * 2).clamp(0, 100) as u8;
            self.set(l, focus.unwrap(), v);
            return None;
        }
        if arrow && matches!(focus, Some(Act::Role(_))) {
            if let Some(a) = self.list.nearest(focus, way[0], way[1]) {
                self.list.reveal(&a);
                self.want = Some(a)
            }
            return None;
        }
        match k {
            VK_RETURN | VK_SPACE => {
                return here
                    .filter(|i| !matches!(items[*i].kind, Kind::Slider(_)))
                    .map(|i| items[i].act.clone());
            }
            _ if arrow || k == VK_TAB => {
                let n = items.len() as i32;
                let back = if arrow { way[0] + way[1] < 0.0 } else { extra };
                let to = match here {
                    Some(i) => i as i32 + if back { -1 } else { 1 },
                    None if back => -1,
                    None => 0,
                };
                if n > 0 {
                    let a = &items[to.rem_euclid(n) as usize].act;
                    self.list.reveal(a);
                    self.want = Some(a.clone())
                }
            }
            _ => {}
        }
        None
    }

    // ---- How it looks
    /// A pointer as a picture of `size` points in a square of 32 + 2 x `pad` parts, drawn again only when it changed.
    fn art(
        &mut self,
        g: &Gfx,
        slot: &str,
        v: &[Piece],
        style: (f32, bool),
        r: Rect,
        pad: f32,
        a: f32,
    ) {
        let mut m = Default::default();
        unsafe { g.dc.GetTransform(&mut m) };
        let mut dpi = (96.0, 96.0);
        unsafe { g.dc.GetDpi(&mut dpi.0, &mut dpi.1) };
        let grow = 1.0 + pad / 16.0;
        let r = Rect::new(
            r.x - r.w * pad / 32.0,
            r.y - r.h * pad / 32.0,
            r.w * grow,
            r.h * grow,
        );
        let px = (r.w * m.M11 * dpi.0 / 96.0).round().max(1.0) as u32;
        let mut h = DefaultHasher::new();
        (format!("{v:?}{style:?}"), px).hash(&mut h);
        let h = h.finish();
        if self.art.get(slot).is_none_or(|x| x.0 != h) {
            if let Some(b) =
                cursor::raster(g, v, style, px, pad, None).and_then(|p| g.bitmap(&p, px, px))
            {
                self.art.insert(slot.into(), (h, b));
            }
        }
        if let Some((_, b)) = self.art.get(slot) {
            g.picture(b, r, a)
        }
    }
    fn tab(&self, p: &mut Page, a: Act, r: Rect, name: &str, icon: &str, on: bool, can: bool) {
        let l = if can {
            p.item(
                a,
                r,
                name,
                if on { Kind::Switch(true) } else { Kind::Button },
            )
        } else {
            0.0
        };
        p.light(r, 10.0, if on { 1.9 } else { l });
        let c = if can {
            mix(SOFT, WHITE, if on { 1.0 } else { l })
        } else {
            0x5F6664
        };
        if icon.is_empty() {
            p.g.text(name, r, 13.5, 400, Align::Center, (c, 1.0))
        } else {
            let (x, y) = r.mid();
            p.g.icon(icon, x, y, 19.0, 1.5, (c, 1.0), false)
        }
    }
    fn foot(&self, p: &Page, r: Rect, t: &str, dot: bool) {
        let y = r.y + r.h - FOOT;
        p.g.fill(Rect::new(r.x + 1.0, y, r.w - 2.0, 1.0), (WHITE, 0.08));
        let x = r.x + 31.0;
        if dot {
            p.g.dot(x + 4.5, y + FOOT / 2.0, 4.5, (GREEN, 1.0))
        }
        let from = if dot { 19.0 } else { 0.0 };
        p.g.text(
            t,
            Rect::new(x + from, y, r.w - 62.0 - from, FOOT),
            13.5,
            400,
            Align::Left,
            (DIM, 1.0),
        )
    }
    pub fn paint(&mut self, p: &mut Page, r: Rect, l: &Look) {
        self.turn_at = None;
        match self.step {
            Some(role) => self.paint_board(p, r, l, role),
            None => self.paint_all(p, r, l),
        }
    }
    fn paint_all(&mut self, p: &mut Page, r: Rect, l: &Look) {
        let g = p.g;
        g.text(
            "Pointer",
            Rect::new(r.x + 31.0, r.y, 300.0, HEAD),
            20.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        let x = Rect::new(r.x + r.w - 46.0, r.y + 20.0, 32.0, 32.0);
        self.tab(
            p,
            Act::Close,
            x,
            "Close",
            "M5.5 5.5l9 9M14.5 5.5l-9 9",
            false,
            true,
        );
        let edited = l.edited();
        let w = (r.w - 38.0 - 16.0) / 3.0;
        let sets = [
            (Set::Quanta, "Quanta"),
            (Set::Yours, if edited { "Yours" } else { "Draw your own" }),
            (Set::Windows, "Windows"),
        ];
        for (i, (set, name)) in sets.into_iter().enumerate() {
            let b = Rect::new(r.x + 19.0 + i as f32 * (w + 8.0), r.y + HEAD, w, 122.0);
            let on = l.set == set;
            let a = Act::Wear(i as u8);
            let lit = p.item(
                a,
                b,
                name,
                if on { Kind::Switch(true) } else { Kind::Button },
            );
            if on {
                g.pill(b, 14.0, (0x1C2021, 1.0))
            } else {
                p.light(b, 14.0, lit)
            }
            let pic = Rect::new(b.x + b.w / 2.0 - 26.0, b.y + 27.0, 52.0, 52.0);
            match set {
                Set::Windows => g.at(52.0 / 32.0, pic.x, pic.y, || {
                    let d = "M9 4v19.5l4.6-4.3 2.9 6.6 3.2-1.4-2.9-6.5h6.3z";
                    if let Some(s) = g.path(d) {
                        unsafe {
                            g.dc.FillGeometry(&s, g.ink((WHITE, 1.0)), None);
                            g.dc.DrawGeometry(&s, g.ink((0x08090A, 1.0)), 1.1, g.pen())
                        }
                    }
                }),
                Set::Yours if !edited => {
                    let q = Rect::new(pic.x + 5.0, pic.y + 5.0, 42.0, 42.0);
                    g.dashes(q, 13.0, 1.6, (SOFT, 0.5));
                    let (x, y) = q.mid();
                    g.icon("M10 5.5v9M5.5 10h9", x, y, 26.0, 1.4, (SOFT, 1.0), false)
                }
                _ => self.art(g, name, &l.pieces(0, set), l.style(set), pic, 4.0, 1.0),
            }
            g.text(
                name,
                Rect::new(b.x, b.y + 88.0, b.w, 22.0),
                13.5,
                400,
                Align::Center,
                (mix(DIM, WHITE, if on { 1.0 } else { lit }), 1.0),
            )
        }
        let mut y = r.y + HEAD + 122.0;
        if l.set == Set::Yours {
            let end = r.x + r.w - 23.0;
            let tab = Rect::new(end - 56.0, y + 12.0, 56.0, 32.0);
            g.text(
                "Glow",
                Rect::new(r.x + 31.0, y, 60.0, 56.0),
                13.5,
                400,
                Align::Left,
                (DIM, 1.0),
            );
            let s = Rect::new(r.x + 78.0, y + 14.0, tab.x - 22.0 - r.x - 78.0, 28.0);
            p.slider(Act::Glow, s, "Glow", l.glow, GREEN);
            self.tab(p, Act::Glass, tab, "Glass", "", l.glass, true);
            y += 56.0
        }
        let v = Rect::new(r.x, y, r.w, r.y + r.h - FOOT - y);
        self.list.view = v;
        self.list.spots.clear();
        if l.set == Set::Windows {
            self.list.high = 0.0;
            for (i, t) in [
                "Windows shows its own pointers again.",
                "What you drew is kept under Yours.",
            ]
            .iter()
            .enumerate()
            {
                let b = Rect::new(r.x, y + 74.0 + i as f32 * 24.0, r.w, 24.0);
                g.text(t, b, 15.0, 400, Align::Center, (SOFT, 1.0))
            }
        } else {
            let w = (r.w - 38.0 - 16.0) / 5.0;
            for i in 0..ROLES.len() {
                let b = Rect::new(
                    r.x + 19.0 + (i % 5) as f32 * (w + 4.0),
                    14.0 + (i / 5) as f32 * 100.0,
                    w,
                    96.0,
                );
                self.list.spots.push((Act::Role(i as u8), b))
            }
            self.list.high = 28.0 + 396.0;
            self.list.move_by(0.0);
            let scroll = self.list.scroll;
            p.clip = Some(v);
            unsafe {
                g.dc.PushAxisAlignedClip(
                    &v.d2d(),
                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                )
            }
            for (i, role) in ROLES.iter().enumerate() {
                let mut b = self.list.spots[i].1;
                b.y += y - scroll;
                if b.y + b.h < v.y || b.y > v.y + v.h {
                    continue;
                }
                let a = Act::Role(i as u8);
                let on = p.hover.as_ref() == Some(&a);
                let lit = p.item(a, b, role.1, Kind::Button);
                p.light(b, 14.0, lit);
                let pic = Rect::new(b.x + b.w / 2.0 - 21.0, b.y + 16.0, 42.0, 42.0);
                let (pieces, style) = (l.pieces(i, l.set), l.style(l.set));
                if i == BUSY && on && !p.flow.still {
                    // As many pictures as the real one has.
                    self.turn_at = Some(Instant::now() + Duration::from_millis(50));
                    let a = self.born.elapsed().as_secs_f32() / 1.1 * std::f32::consts::TAU;
                    let ((s, c), (x, y)) = (a.sin_cos(), pic.mid());
                    let m = windows_numerics::Matrix3x2 {
                        M11: c,
                        M12: s,
                        M21: -s,
                        M22: c,
                        M31: x,
                        M32: y,
                    };
                    let o = Rect::new(-21.0, -21.0, 42.0, 42.0);
                    // Only the finished picture turns, so it is not drawn again each time.
                    let ready = self.art.get(role.0).map(|x| x.1.clone());
                    g.with(m, || {
                        if let Some(b) = ready {
                            g.picture(&b, Rect::new(o.x - 5.25, o.y - 5.25, 52.5, 52.5), 1.0)
                        }
                    })
                } else {
                    self.art(g, role.0, &pieces, style, pic, 4.0, 1.0)
                }
                g.text(
                    role.1,
                    Rect::new(b.x, b.y + 65.0, b.w, 19.0),
                    12.5,
                    400,
                    Align::Center,
                    (mix(DIM, WHITE, lit), 1.0),
                )
            }
            unsafe { g.dc.PopAxisAlignedClip() }
            p.clip = None;
            g.fade_ends(
                Rect::new(v.x + 1.0, v.y, v.w - 2.0, v.h),
                scroll > 2.0,
                scroll < self.list.most() - 2.0,
                PANEL,
            )
        }
        let t = if l.set == Set::Windows {
            "You can come back to Quanta at any time."
        } else {
            "Point at a shape to try it. Click it to draw your own."
        };
        self.foot(p, r, t, false)
    }
    fn paint_board(&mut self, p: &mut Page, r: Rect, l: &Look, role: usize) {
        let g = p.g;
        let (now, hot) = match &self.live {
            Some(d) => (d.pieces.clone(), d.hot),
            None => (l.pieces(role, Set::Yours), l.hot(role, Set::Yours)),
        };
        let style = l.style(Set::Yours);
        let top = r.y + 20.0;
        self.tab(
            p,
            Act::Back,
            Rect::new(r.x + 19.0, top, 36.0, 32.0),
            "Back to all shapes",
            "M12.4 4.8L7.2 10l5.2 5.2",
            false,
            true,
        );
        g.text(
            ROLES[role].1,
            Rect::new(r.x + 61.0, r.y, 260.0, HEAD),
            20.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        let end = r.x + r.w - 19.0;
        let own = l.own[role].is_some();
        for (a, x, w, name, icon, can) in [
            (Act::Again, 166.0, 96.0, "Start again", "", own),
            (
                Act::Undo,
                68.0,
                33.0,
                "Undo",
                "M7 4L3.6 7.4 7 10.8M3.8 7.4h7.9a4.3 4.3 0 0 1 0 8.6H7.4",
                !self.past.is_empty(),
            ),
            (
                Act::Redo,
                33.0,
                33.0,
                "Redo",
                "M13 4l3.4 3.4L13 10.8M16.2 7.4H8.3a4.3 4.3 0 0 0 0 8.6h4.3",
                !self.next.is_empty(),
            ),
        ] {
            self.tab(
                p,
                a,
                Rect::new(end - x, top, w, 32.0),
                name,
                icon,
                false,
                can,
            )
        }
        // The board gets smaller on a low screen, and when you mix a colour.
        let rows = 102.0 + if self.mix.is_some() { 126.0 } else { 0.0 };
        let b = (r.h - HEAD - FOOT - rows).clamp(120.0, 408.0);
        let y = r.y + HEAD;
        let step = 48.0f32.min((b + 4.0) / 7.0);
        for (i, (name, d)) in TOOLS.iter().enumerate() {
            let t = Rect::new(r.x + 19.0, y + i as f32 * step, 44.0, step - 4.0);
            let on = self.tool == i as u8;
            let kind = if on { Kind::Switch(true) } else { Kind::Button };
            let lit = p.item(Act::Brush(i as u8), t, name, kind);
            p.light(t, 12.0, if on { 1.9 } else { lit });
            let (x, y) = t.mid();
            let c = mix(DIM, WHITE, if on { 1.0 } else { lit });
            g.icon(d, x, y, 22.0, 1.4, (c, 1.0), false)
        }
        let board = Rect::new(r.x + 75.0 + (r.w - 182.0 - b) / 2.0, y, b, b);
        self.board = board;
        p.item(
            Act::Board,
            board,
            "Drawing board. Space chooses a piece, the arrow keys move it, Delete removes it",
            Kind::Button,
        );
        g.pill(board, 14.0, (0x1C2021, 1.0));
        g.clip(board, || {
            let k = b / 16.0;
            for i in 0..256 {
                let (x, y) = ((i % 16) as f32 + 0.5, (i / 16) as f32 + 0.5);
                g.dot(board.x + x * k, board.y + y * k, 1.0, (WHITE, 0.13))
            }
            self.art(g, "board", &now, style, board, 0.0, 1.0);
            let to = |p: [f32; 2]| (board.x + p[0] * b / 32.0, board.y + p[1] * b / 32.0);
            if self.tool != RUB {
                for c in corners(self.sel.and_then(|i| now.get(i))) {
                    let (x, y) = to(*c);
                    g.pill(
                        Rect::new(x - 5.5, y - 5.5, 11.0, 11.0),
                        3.0,
                        (0x08090A, 1.0),
                    );
                    g.pill(Rect::new(x - 4.0, y - 4.0, 8.0, 8.0), 1.8, (WHITE, 1.0))
                }
            }
            let (x, y) = to(hot);
            g.dot(x, y, 9.5, (WHITE, 1.0));
            g.dot(x, y, 8.0, (0x08090A, 1.0));
            g.dot(x, y, 5.0, (GREEN, 1.0))
        });
        // The real size on dark, on white and on a picture.
        let side = Rect::new(end - 76.0, y, 76.0, b);
        let high = (b - 16.0) / 3.0;
        p.item(
            Act::Try,
            side,
            "Real size. Move your mouse here to try it",
            Kind::Button,
        );
        for i in 0..3 {
            let t = Rect::new(side.x, y + i as f32 * (high + 8.0), 76.0, high);
            match i {
                0 => g.pill(t, 12.0, (0x08090A, 1.0)),
                1 => g.pill(t, 12.0, (WHITE, 1.0)),
                _ => {
                    let sky = [
                        (0.0, 0x24507A, 1.0),
                        (0.55, 0xB9A7A0, 1.0),
                        (1.0, 0x5B7A3C, 1.0),
                    ];
                    if let Some(s) = g.linear((t.x, t.y), (t.x + 20.0, t.y + t.h), &sky) {
                        g.pill_of(t, 12.0, &s)
                    }
                }
            }
            let (x, m) = t.mid();
            let pic = Rect::new(x - 16.0, m - 16.0, 32.0, 32.0);
            self.art(g, "real", &now, style, pic, 4.0, 1.0)
        }
        self.paint_inks(p, r, y + b + 14.0);
        let empty = own && l.own[role].as_ref().is_some_and(|d| d.pieces.is_empty());
        let t = if empty && self.live.is_none() {
            "The board is empty, so the matching shape stays in use."
        } else {
            "The green dot is where it clicks. Drag it to move it."
        };
        self.foot(p, r, t, true)
    }
    fn paint_inks(&mut self, p: &mut Page, r: Rect, mut y: f32) {
        let g = p.g;
        let k = self.ink;
        let label = |t: &str, x: f32, y: f32| {
            g.text(
                t,
                Rect::new(x, y, 90.0, 44.0),
                13.5,
                400,
                Align::Left,
                (DIM, 1.0),
            )
        };
        let mut x = r.x + 31.0;
        label("Inside", x, y);
        x += 78.0;
        let ink = |p: &mut Page, a: Act, x: &mut f32, name: &str, c: Option<u32>, on: bool| {
            let b = Rect::new(*x, y + 6.0, 32.0, 32.0);
            let any = matches!(a, Act::AnyInk(_));
            let kind = if on { Kind::Switch(true) } else { Kind::Button };
            let l = p.item(a, b, name, kind);
            p.light(b, 10.0, if on { 2.4 } else { l });
            let (cx, cy) = b.mid();
            if any {
                for i in 0..6 {
                    let a = i as f32 / 6.0 * std::f32::consts::TAU;
                    let (s, c) = a.sin_cos();
                    let c6 = rgb([i as f32 / 6.0, 0.72, 1.0]);
                    g.dot(cx + 5.6 * s, cy - 5.6 * c, 3.2, (c6, 1.0))
                }
            } else {
                if let Some(c) = c {
                    g.dot(cx, cy, 9.0, (c, 1.0))
                }
                g.ring(cx, cy, 8.5, 1.0, (WHITE, 0.4));
                if c.is_none() {
                    g.icon(
                        "M4.500 15.500L15.500 4.500",
                        cx,
                        cy,
                        20.0,
                        1.3,
                        (DIM, 1.0),
                        false,
                    )
                }
            }
            *x += 36.0
        };
        let odd = |c: Option<u32>| c.is_some_and(|c| INKS.iter().all(|i| i.1 != c));
        for (i, (name, c)) in INKS.iter().enumerate() {
            let on = k.c == *c;
            let name = format!("{name} inside");
            ink(p, Act::Inside(i as u8), &mut x, &name, Some(*c), on)
        }
        let on = odd(Some(k.c)) || self.mix.is_some_and(|m| !m.0);
        ink(p, Act::AnyInk(false), &mut x, "Any colour inside", None, on);
        x += 20.0;
        label("Edge", x, y);
        x += 44.0;
        ink(p, Act::Rim(0), &mut x, "No edge", None, k.e.is_none());
        for (i, (name, c)) in INKS.iter().enumerate() {
            let on = k.e == Some(*c);
            let name = format!("{name} edge");
            ink(p, Act::Rim(i as u8 + 1), &mut x, &name, Some(*c), on)
        }
        let on = odd(k.e) || self.mix.is_some_and(|m| m.0);
        ink(
            p,
            Act::AnyInk(true),
            &mut x,
            "Any colour for the edge",
            None,
            on,
        );
        y += 44.0;
        label("Thickness", r.x + 31.0, y);
        let end = r.x + r.w - 23.0;
        let tab = Rect::new(end - 60.0, y + 6.0, 60.0, 32.0);
        let wide = Rect::new(r.x + 105.0, y + 8.0, tab.x - 12.0 - r.x - 105.0, 28.0);
        let v = ((k.w - 0.4) / 5.6 * 100.0).round().clamp(0.0, 100.0) as u8;
        p.slider(Act::Thick, wide, "Thickness", v, GREEN);
        self.tab(p, Act::Full, tab, "Filled", "", k.full, true);
        let Some((_, m)) = self.mix else { return };
        y += 44.0;
        for (i, name) in ["Colour", "Strength", "Light"].iter().enumerate() {
            label(name, r.x + 31.0, y);
            let s = Rect::new(r.x + 105.0, y + 8.0, end - r.x - 105.0, 28.0);
            let v = (m[i] * 100.0).round() as u8;
            p.item(Act::Mix(i as u8), s, name, Kind::Slider(v));
            let stops: Vec<_> = (0..=6)
                .map(|n| {
                    let f = n as f32 / 6.0;
                    let c = match i {
                        0 => [f.min(0.999), 0.8, 1.0],
                        1 => [m[0], f, m[2].max(0.3)],
                        _ => [m[0], m[1], f],
                    };
                    (f, rgb(c), 1.0)
                })
                .collect();
            let line = Rect::new(s.x, s.y + 11.0, s.w, 6.0);
            if let Some(b) = g.linear((s.x, 0.0), (s.x + s.w, 0.0), &stops) {
                g.pill_of(line, 3.0, &b)
            }
            let x = s.x + 9.0 + (s.w - 18.0) * m[i];
            g.dot(x, s.y + 14.0, 11.0, (PANEL, 1.0));
            g.dot(x, s.y + 14.0, 9.0, (INK, 1.0));
            g.dot(x, s.y + 14.0, 6.0, (rgb(m), 1.0));
            y += 42.0
        }
    }
}
fn shift(q: &mut Piece, by: [f32; 2]) {
    q.p.iter_mut()
        .for_each(|p| *p = [p[0] + by[0], p[1] + by[1]]);
    if let Form::Fixed(_) = q.form {
        q.at[0] += by[0];
        q.at[1] += by[1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours() {
        for c in [
            0xFFFFFF, 0, 0x39FF5A, 0x3DD9FF, 0x808080, 0xFF0000, 0x123456,
        ] {
            assert_eq!(rgb(hsv(c)), c, "{c:06X}")
        }
    }
    #[test]
    fn lines_get_thin() {
        let v: Vec<[f32; 2]> = (0..50).map(|i| [i as f32 / 2.0, 3.0]).collect();
        assert_eq!(thin(&v, 0.14), vec![[0.0, 3.0], [24.5, 3.0]]);
        let bend = [[0.0, 0.0], [5.0, 5.0], [10.0, 0.0]];
        assert_eq!(thin(&bend, 0.14).len(), 3);
    }
    #[test]
    fn change_undo_and_start_again() {
        let (mut p, mut l) = (Pointer::new(), Look::default());
        p.act(&mut l, &Act::Wear(1));
        assert!(p.step == Some(0) && l.set == Set::Yours && !l.edited());
        p.act(&mut l, &Act::Inside(2));
        assert_eq!(l.pieces(0, Set::Yours)[0].c, GREEN);
        // One slide is one step, however many values it passes.
        (0..50).for_each(|v| p.set(&mut l, &Act::Thick, v));
        assert_eq!(p.past.len(), 2);
        p.act(&mut l, &Act::Undo);
        assert_eq!(l.pieces(0, Set::Yours)[0].w, 1.8);
        p.act(&mut l, &Act::Undo);
        assert!(l.own[0].is_none() && p.past.is_empty());
        p.act(&mut l, &Act::Redo);
        assert_eq!(l.pieces(0, Set::Yours)[0].c, GREEN);
        p.act(&mut l, &Act::Again);
        assert_eq!(l.pieces(0, Set::Yours)[0].c, INK);
        assert!(p.back() && !p.back() && p.fresh)
    }
}
