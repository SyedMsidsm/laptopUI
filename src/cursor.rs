//! The 17 mouse pointers: their shapes, how they are drawn, and how Windows gets them.
//! Windows' own settings are never touched: these pointers live only in the memory of this session, so one call brings yours back.
use crate::gfx::{GREEN, Gfx, INK};
use std::{
    f32::consts::TAU,
    hash::{Hash, Hasher},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::*, Gdi::*},
        System::Registry::*,
        UI::WindowsAndMessaging::*,
    },
    core::*,
};
use windows_numerics::Matrix3x2;

/// Name in the file, name you see, Windows' number.
pub const ROLES: [(&str, &str, u32); 17] = [
    ("normal", "Normal", 32512),
    ("link", "Link", 32649),
    ("text", "Text", 32513),
    ("busy", "Busy", 32514),
    ("working", "Working", 32650),
    ("help", "Help", 32651),
    ("precise", "Precise", 32515),
    ("pen", "Handwriting", 32631),
    ("no", "Not allowed", 32648),
    ("move", "Move", 32646),
    ("ud", "Up and down", 32645),
    ("lr", "Side to side", 32644),
    ("nwse", "Corner", 32642),
    ("nesw", "Other corner", 32643),
    ("up", "Up", 32516),
    ("pin", "Place", 32671),
    ("person", "Person", 32672),
];
pub const BUSY: usize = 3;
const WORKING: usize = 4;
const DARK: u32 = 0x08090A;
/// Fixed shapes that you can move and colour, but not bend.
const FIXED: [&str; 4] = [
    "M12.02 17.43A7.7 7.7 0 1 1 17.43 12.02A3.85 3.85 0 0 0 16.2 11.36A5.33 5.33 0 1 0 11.36 16.2A3.85 3.85 0 0 0 12.02 17.43Z",
    "M11.5 18.6V6.2a2.1 2.1 0 0 1 4.2 0v6.6c.3-1 1-1.6 1.9-1.6 1.1 0 1.9.8 1.9 2 .3-.8.9-1.3 1.7-1.3 1.1 0 1.9.8 1.9 2 .3-.6.8-.9 1.4-.9 1 0 1.7.8 1.7 1.9v4.6c0 4.4-2.6 7.2-6.8 7.2h-1.7c-2.4 0-4.1-.9-5.4-2.9l-4.2-6.3c-.7-1.1-.5-2.2.4-2.8.9-.6 1.9-.4 2.7.6z",
    "M22.4 28.4c-3-3.3-4.6-5.5-4.6-7.7a4.6 4.6 0 0 1 9.2 0c0 2.2-1.6 4.4-4.6 7.7z",
    "M17.6 27.8c0-3 1.9-4.8 4.8-4.8s4.8 1.8 4.8 4.8z",
];
const FORMS: [&str; 5] = ["poly", "curve", "ring", "box", "fixed"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Form {
    Poly,
    Curve,
    Ring,
    Box,
    Fixed(usize),
}
use Form::*;
/// One piece of a pointer, on a board of 32 by 32.
#[derive(Clone, PartialEq, Debug)]
pub struct Piece {
    pub form: Form,
    pub p: Vec<[f32; 2]>,
    /// Only for fixed shapes: where, and how big.
    pub at: [f32; 3],
    pub w: f32,
    pub c: u32,
    pub e: Option<u32>,
    pub closed: bool,
    pub full: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Drawn {
    pub pieces: Vec<Piece>,
    pub hot: [f32; 2],
}
pub type Own = Vec<Option<Drawn>>;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Set {
    Quanta,
    Yours,
    Windows,
}
const SETS: [(&str, Set); 3] = [
    ("quanta", Set::Quanta),
    ("yours", Set::Yours),
    ("windows", Set::Windows),
];
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    pub set: Set,
    pub glow: u8,
    pub glass: bool,
    pub own: Own,
}
impl Default for Look {
    fn default() -> Look {
        Look {
            set: Set::Quanta,
            glow: 0,
            glass: false,
            own: vec![None; ROLES.len()],
        }
    }
}

// ---- Quanta's own shapes
fn piece(form: Form, p: &[[f32; 2]], w: f32) -> Piece {
    Piece {
        form,
        p: p.to_vec(),
        at: [0.0, 0.0, 1.0],
        w,
        c: INK,
        e: Some(GREEN),
        closed: false,
        full: false,
    }
}
fn full(p: Piece) -> Piece {
    Piece {
        closed: true,
        full: true,
        ..p
    }
}
fn dot(x: f32, y: f32, r: f32) -> Piece {
    Piece {
        c: GREEN,
        e: None,
        ..full(piece(Ring, &[[x - r, y - r], [x + r, y + r]], 0.3))
    }
}
fn fixed(i: usize, at: [f32; 3], w: f32) -> Piece {
    Piece {
        at,
        ..full(piece(Fixed(i), &[], w))
    }
}
fn turned(v: Vec<Piece>, deg: f32) -> Vec<Piece> {
    let (s, c) = deg.to_radians().sin_cos();
    v.into_iter()
        .map(|mut q| {
            for p in &mut q.p {
                let (x, y) = (p[0] - 16.0, p[1] - 16.0);
                *p = [16.0 + x * c - y * s, 16.0 + x * s + y * c]
            }
            q
        })
        .collect()
}
fn arrow() -> Piece {
    full(piece(
        Poly,
        &[[4.8, 3.8], [22.4, 10.8], [14.2, 14.2], [10.8, 22.4]],
        1.8,
    ))
}
fn shapes(role: usize) -> Vec<Piece> {
    let ud = || {
        vec![
            piece(Poly, &[[16.0, 6.0], [16.0, 26.0]], 2.0),
            piece(Poly, &[[11.6, 10.0], [16.0, 5.6], [20.4, 10.0]], 2.0),
            piece(Poly, &[[11.6, 22.0], [16.0, 26.4], [20.4, 22.0]], 2.0),
        ]
    };
    match ROLES[role].0 {
        "link" => vec![fixed(1, [-1.6, 0.0, 1.0], 0.8)],
        "text" => vec![
            piece(Curve, &[[12.4, 5.8], [16.0, 7.8], [19.6, 5.8]], 1.7),
            piece(Poly, &[[16.0, 7.4], [16.0, 24.6]], 1.7),
            piece(Curve, &[[12.4, 26.2], [16.0, 24.2], [19.6, 26.2]], 1.7),
        ],
        "busy" => vec![fixed(0, [3.4, 3.4, 1.26], 0.8), dot(22.3, 22.3, 2.9)],
        "working" => vec![
            arrow(),
            fixed(0, [14.8, 14.8, 0.8], 0.4),
            dot(26.8, 26.8, 1.9),
        ],
        "help" => vec![
            arrow(),
            piece(
                Curve,
                &[
                    [19.4, 18.4],
                    [21.0, 16.2],
                    [24.6, 16.2],
                    [25.6, 19.0],
                    [22.6, 21.4],
                    [22.4, 23.4],
                ],
                1.7,
            ),
            dot(22.4, 27.4, 1.5),
        ],
        "precise" => vec![
            piece(Poly, &[[16.0, 5.0], [16.0, 12.0]], 1.4),
            piece(Poly, &[[16.0, 20.0], [16.0, 27.0]], 1.4),
            piece(Poly, &[[5.0, 16.0], [12.0, 16.0]], 1.4),
            piece(Poly, &[[20.0, 16.0], [27.0, 16.0]], 1.4),
            dot(16.0, 16.0, 1.2),
        ],
        "pen" => vec![
            full(piece(
                Poly,
                &[
                    [5.0, 5.0],
                    [12.2, 7.4],
                    [26.2, 21.4],
                    [21.4, 26.2],
                    [7.4, 12.2],
                ],
                1.6,
            )),
            Piece {
                c: GREEN,
                e: None,
                ..piece(Poly, &[[13.0, 8.4], [8.4, 13.0]], 1.0)
            },
        ],
        "no" => vec![
            piece(Ring, &[[7.0, 7.0], [25.0, 25.0]], 2.6),
            piece(Poly, &[[10.2, 10.2], [21.8, 21.8]], 2.6),
        ],
        "move" => {
            let short = vec![
                piece(Poly, &[[16.0, 5.0], [16.0, 27.0]], 1.5),
                piece(Poly, &[[13.0, 7.2], [16.0, 4.2], [19.0, 7.2]], 1.5),
                piece(Poly, &[[13.0, 24.8], [16.0, 27.8], [19.0, 24.8]], 1.5),
            ];
            [short.clone(), turned(short, 90.0)].concat()
        }
        "ud" => ud(),
        "lr" => turned(ud(), 90.0),
        "nwse" => turned(ud(), -45.0),
        "nesw" => turned(ud(), 45.0),
        "up" => vec![
            piece(Poly, &[[16.0, 26.0], [16.0, 6.4]], 2.4),
            piece(Poly, &[[9.4, 12.6], [16.0, 6.0], [22.6, 12.6]], 2.4),
        ],
        "pin" => vec![
            arrow(),
            fixed(2, [0.0, 0.0, 1.0], 0.6),
            dot(22.4, 20.8, 1.5),
        ],
        "person" => vec![
            arrow(),
            Piece {
                full: true,
                ..piece(Ring, &[[20.0, 15.4], [24.8, 20.2]], 0.6)
            },
            fixed(3, [0.0, 0.0, 1.0], 0.8),
        ],
        _ => vec![arrow()],
    }
}
fn spot(role: usize) -> [f32; 2] {
    match ROLES[role].0 {
        "normal" | "working" | "help" | "pin" | "person" => [4.0, 3.0],
        "link" => [13.6, 3.6],
        "pen" => [4.0, 4.0],
        _ => [16.0, 16.0],
    }
}

impl Look {
    fn mine(&self, role: usize, set: Set) -> Option<&Drawn> {
        self.own[role].as_ref().filter(|_| set == Set::Yours)
    }
    pub fn edited(&self) -> bool {
        self.glow > 0 || self.glass || self.own.iter().flatten().any(|d| !d.pieces.is_empty())
    }
    pub fn hot(&self, role: usize, set: Set) -> [f32; 2] {
        self.mine(role, set).map_or(spot(role), |d| d.hot)
    }
    /// A shape in a set. What you did not draw follows your normal pointer: its colours, and its arrow where a shape has one.
    pub fn pieces(&self, role: usize, set: Set) -> Vec<Piece> {
        let drawn = |r| self.mine(r, set).filter(|d| !d.pieces.is_empty());
        if let Some(d) = drawn(role) {
            return d.pieces.clone();
        }
        let base = shapes(role);
        let Some(yours) = drawn(0).map(|d| &d.pieces) else {
            return base;
        };
        let (c, e) = (yours[0].c, yours[0].e);
        let ink = |mut q: Piece| {
            q.c = if q.c == GREEN { e.unwrap_or(c) } else { c };
            q.e = q.e.and(e);
            q
        };
        if base[0] != arrow() {
            return base.into_iter().map(ink).collect();
        }
        let [hx, hy] = self.hot(0, set);
        let far = yours
            .iter()
            .flat_map(|q| &q.p)
            .fold(17.0f32, |m, p| m.max(p[0] - hx).max(p[1] - hy));
        let s = 17.0 / far;
        let to = |x: f32, y: f32| [4.0 + (x - hx) * s, 3.0 + (y - hy) * s];
        yours
            .iter()
            .cloned()
            .map(|mut q| {
                q.w *= s;
                q.p.iter_mut().for_each(|p| *p = to(p[0], p[1]));
                let [x, y] = to(q.at[0], q.at[1]);
                q.at = [x, y, q.at[2] * s];
                q
            })
            .chain(base.into_iter().skip(1).map(ink))
            .collect()
    }
    /// Which pieces turn, and around what.
    pub fn spins(&self, role: usize, set: Set, pieces: &[Piece]) -> Option<(usize, f32)> {
        match role {
            BUSY => Some((0, 16.0)),
            WORKING if self.mine(role, set).is_none_or(|d| d.pieces.is_empty()) => {
                Some((pieces.len() - 2, 22.8))
            }
            _ => None,
        }
    }
    pub fn style(&self, set: Set) -> (f32, bool) {
        if set == Set::Yours {
            (self.glow as f32 / 100.0, self.glass)
        } else {
            (0.0, false)
        }
    }

    // ---- The file. One line for each shape you drew, and one for each piece of it.
    pub fn text(&self) -> String {
        let set = SETS.iter().find(|s| s.1 == self.set).unwrap().0;
        let mut t = format!(
            "set {set}\nglow {}\nglass {}\n",
            self.glow, self.glass as u8
        );
        for (d, r) in self.own.iter().zip(ROLES) {
            let Some(d) = d else { continue };
            t += &format!("shape {} {} {}\n", r.0, d.hot[0], d.hot[1]);
            for q in &d.pieces {
                let (k, i) = match q.form {
                    Poly => (0, 0),
                    Curve => (1, 0),
                    Ring => (2, 0),
                    Box => (3, 0),
                    Fixed(i) => (4, i),
                };
                let e = q.e.map_or("none".into(), |e| format!("{e:06X}"));
                t += &format!(
                    "{} {i} {} {:06X} {e} {} {} {} {} {}",
                    FORMS[k], q.w, q.c, q.closed as u8, q.full as u8, q.at[0], q.at[1], q.at[2]
                );
                q.p.iter().for_each(|p| t += &format!(" {},{}", p[0], p[1]));
                t.push('\n')
            }
        }
        t
    }
    /// Lines that make no sense are left out.
    pub fn read(t: &str) -> Look {
        let mut l = Look::default();
        let mut role = None;
        for line in t.lines() {
            let w: Vec<&str> = line.split(' ').collect();
            let n = |i: usize| -> Option<f32> {
                let v: f32 = w.get(i)?.parse().ok()?;
                (v.is_finite() && v.abs() < 1000.0).then_some(v)
            };
            match w[0] {
                "set" => {
                    let s = SETS.iter().find(|s| Some(&s.0) == w.get(1));
                    l.set = s.map_or(l.set, |s| s.1)
                }
                "glow" => l.glow = n(1).unwrap_or(0.0).clamp(0.0, 100.0) as u8,
                "glass" => l.glass = n(1) == Some(1.0),
                "shape" => {
                    role = ROLES.iter().position(|r| Some(&r.0) == w.get(1));
                    if let (Some(r), Some(x), Some(y)) = (role, n(2), n(3)) {
                        l.own[r] = Some(Drawn {
                            pieces: vec![],
                            hot: [x.clamp(0.0, 32.0), y.clamp(0.0, 32.0)],
                        })
                    }
                }
                k => {
                    let one = || -> Option<Piece> {
                        let form = match FORMS.iter().position(|f| *f == k)? {
                            0 => Poly,
                            1 => Curve,
                            2 => Ring,
                            3 => Box,
                            _ => Fixed((n(1)? as usize).min(FIXED.len() - 1)),
                        };
                        let hex = |i: usize| {
                            u32::from_str_radix(w.get(i)?, 16)
                                .ok()
                                .filter(|c| *c <= 0xFFFFFF)
                        };
                        let p: Vec<[f32; 2]> = w[10.min(w.len())..]
                            .iter()
                            .filter_map(|p| {
                                let (x, y) = p.split_once(',')?;
                                let v = [x.parse::<f32>().ok()?, y.parse::<f32>().ok()?];
                                v.iter()
                                    .all(|v| v.is_finite() && v.abs() < 1000.0)
                                    .then_some(v)
                            })
                            .collect();
                        (p.len() > 1 || matches!(form, Fixed(_))).then_some(Piece {
                            form,
                            p,
                            w: n(2)?.clamp(0.1, 12.0),
                            c: hex(3)?,
                            e: hex(4),
                            closed: n(5)? == 1.0,
                            full: n(6)? == 1.0,
                            at: [n(7)?, n(8)?, n(9)?.clamp(0.05, 8.0)],
                        })
                    };
                    if let (Some(q), Some(d)) = (one(), role.and_then(|r| l.own[r].as_mut())) {
                        d.pieces.push(q)
                    }
                }
            }
        }
        l
    }
}

// ---- Drawing
impl Piece {
    pub fn path(&self) -> String {
        let p = &self.p;
        let close = if self.closed { "z" } else { "" };
        if let Fixed(i) = self.form {
            return FIXED[i].into();
        }
        let (Some(&[a, b]), Some(&[c, d])) = (p.first(), p.last()) else {
            return String::new();
        };
        match self.form {
            Ring => {
                let (x, y) = ((a + c) / 2.0, (b + d) / 2.0);
                let (u, v) = ((c - a).abs() / 2.0, (d - b).abs() / 2.0);
                let (k, l) = (u * 0.5523, v * 0.5523);
                format!(
                    "M{} {y}C{} {} {} {} {x} {}C{} {} {} {} {} {y}C{} {} {} {} {x} {}C{} {} {} {} {} {y}z",
                    x - u,
                    x - u,
                    y - l,
                    x - k,
                    y - v,
                    y - v,
                    x + k,
                    y - v,
                    x + u,
                    y - l,
                    x + u,
                    x + u,
                    y + l,
                    x + k,
                    y + v,
                    y + v,
                    x - k,
                    y + v,
                    x - u,
                    y + l,
                    x - u
                )
            }
            Box => format!("M{a} {b}H{c}V{d}H{a}z"),
            Curve if p.len() > 2 => {
                // Smooth: through the middle of every two points, with the point itself as the bend.
                let mid =
                    |i: usize, j: usize| [(p[i][0] + p[j][0]) / 2.0, (p[i][1] + p[j][1]) / 2.0];
                let last = p.len() - 1;
                let mut at = if self.closed { mid(last, 0) } else { p[0] };
                let mut t = format!("M{} {}", at[0], at[1]);
                let mut bend = |by: [f32; 2], to: [f32; 2]| {
                    let k = |u: f32, v: f32| u + (v - u) * 2.0 / 3.0;
                    t += &format!(
                        "C{} {} {} {} {} {}",
                        k(at[0], by[0]),
                        k(at[1], by[1]),
                        k(to[0], by[0]),
                        k(to[1], by[1]),
                        to[0],
                        to[1]
                    );
                    at = to
                };
                if self.closed {
                    (0..=last).for_each(|i| bend(p[i], mid(i, (i + 1) % p.len())))
                } else {
                    (1..last).for_each(|i| {
                        bend(
                            p[i],
                            if i + 1 == last {
                                p[last]
                            } else {
                                mid(i, i + 1)
                            },
                        )
                    })
                }
                t + close
            }
            _ => {
                let all: Vec<String> = p.iter().map(|p| format!("{} {}", p[0], p[1])).collect();
                format!("M{}{close}", all.join("L"))
            }
        }
    }
    fn place(&self) -> Matrix3x2 {
        let [x, y, s] = self.at;
        Matrix3x2 {
            M11: s,
            M12: 0.0,
            M21: 0.0,
            M22: s,
            M31: x,
            M32: y,
        }
    }
    /// True when x, y lies on it. `more`: also on its edge.
    pub fn touched(&self, g: &Gfx, x: f32, y: f32, more: bool) -> bool {
        let [ax, ay, s] = self.at;
        let w = self.w + if more { 4.5 } else { 0.0 };
        g.within(&self.path(), (x - ax) / s, (y - ay) / s, w / s, self.full)
    }
}
/// Draws a pointer into a square of `px` pixels (blue first, see-through multiplied in). `pad`: room around the board. `spin`: from which piece on, around what, how far.
/// From the back: glow, a thin dark line so it never gets lost on white, the edge, the inside.
pub fn raster(
    g: &Gfx,
    v: &[Piece],
    (glow, glass): (f32, bool),
    px: u32,
    pad: f32,
    spin: Option<(usize, f32, f32)>,
) -> Option<Vec<u8>> {
    let k = px as f32 / (32.0 + 2.0 * pad);
    let world = Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: pad * k,
        M32: pad * k,
    };
    let shapes: Vec<_> = v.iter().map(|q| g.shape(&q.path())).collect();
    let mut out = g.canvas(px, |dc| unsafe {
        let ink = |c: u32, a: f32| dc.CreateSolidColorBrush(&crate::gfx::color(c, a), None);
        let one = |i: usize, more: f32, b: &ID2D1Brush| {
            let (q, Some(shape)) = (&v[i], &shapes[i]) else {
                return;
            };
            let turn = match spin {
                Some((from, at, a)) if i >= from => {
                    Matrix3x2::translation(-at, -at) * around(a) * Matrix3x2::translation(at, at)
                }
                _ => Matrix3x2::identity(),
            };
            dc.SetTransform(&(q.place() * turn * world));
            if q.full {
                dc.FillGeometry(shape, b, None)
            }
            dc.DrawGeometry(shape, b, (q.w + more) / q.at[2], g.pen())
        };
        let edge = if glass { 1.0 } else { 1.5 };
        let dark = ink(DARK, 1.0)?;
        for (i, q) in v.iter().enumerate() {
            one(i, if q.e.is_some() { 2.0 * edge } else { 0.0 } + 1.5, &dark)
        }
        for (i, q) in v.iter().enumerate() {
            if let Some(e) = q.e {
                one(i, 2.0 * edge, &ink(e, 1.0)?.cast()?)
            }
        }
        if glass {
            // First a hole where the inside is, then a shine that lets the world through.
            let none = ink(0, 0.0)?;
            dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            (0..v.len()).for_each(|i| one(i, 0.0, &none));
            dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
        for (i, q) in v.iter().enumerate() {
            let shine = shapes[i].as_ref().filter(|_| glass).and_then(|s| {
                let b = s.GetBounds(None).ok()?;
                let h = q.w / 2.0;
                g.shine(
                    dc,
                    (b.left - h, b.top - h),
                    (b.right + h, b.bottom + h),
                    &[(0.0, q.c, 0.85), (0.55, q.c, 0.16), (1.0, q.c, 0.5)],
                )
            });
            match shine {
                Some(b) => one(i, 0.0, &b.cast()?),
                None => one(i, 0.0, &ink(q.c, 1.0)?.cast()?),
            }
        }
        Ok(())
    })?;
    if let Some(q) = v.first().filter(|_| glow > 0.0) {
        let r = glow * 2.6 * k;
        for s in [r / 2.0, r] {
            shadow(&mut out, px as usize, s, q.e.unwrap_or(q.c))
        }
    }
    Some(out)
}
fn around(a: f32) -> Matrix3x2 {
    let (s, c) = a.sin_cos();
    Matrix3x2 {
        M11: c,
        M12: s,
        M21: -s,
        M22: c,
        M31: 0.0,
        M32: 0.0,
    }
}
/// Puts a soft light in this colour behind a picture.
fn shadow(px: &mut [u8], n: usize, sigma: f32, c: u32) {
    // Three times an even blur looks like a real one, and takes the same time at every size.
    let q = 12.0 * sigma * sigma;
    let mut low = (q / 3.0 + 1.0).sqrt() as i32;
    low -= (low % 2 == 0) as i32;
    let f = low as f32;
    let few = ((q - 3.0 * f * f - 12.0 * f - 9.0) / (-4.0 * f - 4.0)).round() as i32;
    let mut a: Vec<f32> = px.chunks_exact(4).map(|p| p[3] as f32).collect();
    let mut b = vec![0.0; a.len()];
    for i in 0..3 {
        let r = (if i < few { low } else { low + 2 } / 2) as usize;
        for (step, line) in [(1, n), (n, 1)] {
            for l in 0..n {
                let at = |i: usize| l * line + i * step;
                let mut sum: f32 = (0..r.min(n)).map(|i| a[at(i)]).sum();
                for i in 0..n {
                    if i + r < n {
                        sum += a[at(i + r)]
                    }
                    if i > r {
                        sum -= a[at(i - r - 1)]
                    }
                    b[at(i)] = sum / (2 * r + 1) as f32
                }
            }
            std::mem::swap(&mut a, &mut b)
        }
    }
    for (p, a) in px.chunks_exact_mut(4).zip(a) {
        let left = a.clamp(0.0, 255.0) * (255 - p[3]) as f32 / 255.0;
        for (i, v) in [c & 255, c >> 8 & 255, c >> 16 & 255, 255]
            .iter()
            .enumerate()
        {
            p[i] = (p[i] as f32 + left * *v as f32 / 255.0).round().min(255.0) as u8
        }
    }
}

// ---- Windows
/// How big Windows shows a pointer now: the design's 32 points, or more if you asked Windows for bigger ones.
pub fn size(scale: f32) -> u32 {
    let (mut v, mut n) = (32u32, 4u32);
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\Cursors"),
            w!("CursorBaseSize"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as _),
            Some(&mut n),
        )
    };
    (v.clamp(32, 256) as f32 * scale).round() as u32
}
fn plain(px: &mut [u8]) {
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 {
            p[..3]
                .iter_mut()
                .for_each(|v| *v = (*v as u32 * 255 / a).min(255) as u8)
        }
    }
}
/// One picture the way a .cur file holds it.
fn file(px: &[u8], n: u32, hot: (u32, u32)) -> Vec<u8> {
    let mask = n.div_ceil(32) * 4 * n;
    let mut f = vec![0, 0, 2, 0, 1, 0, n as u8, n as u8, 0, 0];
    f.extend((hot.0 as u16).to_le_bytes());
    f.extend((hot.1 as u16).to_le_bytes());
    f.extend((40 + n * n * 4 + mask).to_le_bytes());
    f.extend(22u32.to_le_bytes());
    f.extend([40, n, n * 2].iter().flat_map(|v| v.to_le_bytes()));
    f.extend([1, 0, 32, 0]);
    f.extend([0; 24]);
    for row in px.chunks_exact(n as usize * 4).rev() {
        f.extend(row)
    }
    f.extend(vec![0; mask as usize]);
    f
}
/// A moving pointer, the way an .ani file holds it: each picture stays 3/60 of a second.
fn film(all: &[Vec<u8>]) -> Vec<u8> {
    let chunk = |name: &[u8], body: &[u8]| {
        let mut v = name.to_vec();
        v.extend((body.len() as u32).to_le_bytes());
        v.extend(body);
        if body.len() % 2 == 1 {
            v.push(0)
        }
        v
    };
    let n = all.len() as u32;
    let head: Vec<u8> = [36, n, n, 0, 0, 0, 0, 3, 1u32]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut list = b"fram".to_vec();
    all.iter().for_each(|f| list.extend(chunk(b"icon", f)));
    let mut body = b"ACON".to_vec();
    body.extend(chunk(b"anih", &head));
    body.extend(chunk(b"LIST", &list));
    chunk(b"RIFF", &body)
}
fn still(px: &[u8], n: u32, hot: (u32, u32)) -> Result<HCURSOR> {
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: n as i32,
                biHeight: -(n as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut to = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut to, None, 0)?;
        std::ptr::copy_nonoverlapping(px.as_ptr(), to as *mut u8, px.len());
        let mask = CreateBitmap(n as i32, n as i32, 1, 1, None);
        let c = CreateIconIndirect(&ICONINFO {
            fIcon: FALSE,
            xHotspot: hot.0,
            yHotspot: hot.1,
            hbmMask: mask,
            hbmColor: color,
        });
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        Ok(HCURSOR(c?.0))
    }
}
/// The pointer for one shape, `n` pixels big.
fn made(g: &Gfx, look: &Look, role: usize, n: u32) -> Option<HCURSOR> {
    let v = look.pieces(role, look.set);
    let style = look.style(look.set);
    let [x, y] = look.hot(role, look.set);
    let to = |v: f32| ((v * n as f32 / 32.0).round() as u32).min(n - 1);
    let hot = (to(x), to(y));
    let shot = |a: Option<(usize, f32, f32)>| {
        let mut p = raster(g, &v, style, n, 0.0, a)?;
        plain(&mut p);
        Some(p)
    };
    let Some((from, at)) = look.spins(role, look.set, &v) else {
        return still(&shot(None)?, n, hot).ok();
    };
    let all: Option<Vec<_>> = (0..22)
        .map(|i| {
            Some(file(
                &shot(Some((from, at, i as f32 / 22.0 * TAU)))?,
                n,
                hot,
            ))
        })
        .collect();
    let film = film(&all?);
    let h = unsafe {
        CreateIconFromResourceEx(&film, false, 0x30000, n as i32, n as i32, LR_DEFAULTCOLOR)
    };
    h.ok().map(|h| HCURSOR(h.0))
}
/// Every program shows these pointers from now on, until `restore`.
pub fn wear(g: &Gfx, look: &Look, scale: f32) {
    if look.set == Set::Windows {
        return restore();
    }
    let n = size(scale);
    for (i, r) in ROLES.iter().enumerate() {
        if let Some(c) = made(g, look, i, n) {
            // Windows keeps the pointer when this works.
            if unsafe { SetSystemCursor(c, SYSTEM_CURSOR_ID(r.2)) }.is_err() {
                let _ = unsafe { DestroyCursor(c) };
            }
        }
    }
}
/// Tells the normal pointer Windows shows now from any other.
pub fn mark() -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    unsafe {
        let mut i = ICONINFO::default();
        if LoadCursorW(None, IDC_ARROW).is_ok_and(|c| GetIconInfo(c.into(), &mut i).is_ok()) {
            let mut px = vec![0u8; 256 * 256 * 4];
            let n = GetBitmapBits(i.hbmColor, px.len() as i32, px.as_mut_ptr() as _);
            (i.xHotspot, i.yHotspot, &px[..n.max(0) as usize]).hash(&mut h);
            let _ = DeleteObject(i.hbmColor.into());
            let _ = DeleteObject(i.hbmMask.into());
        }
    }
    h.finish()
}
/// Windows reads your own pointers from its settings again.
pub fn restore() {
    let _ = unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, Default::default()) };
}
fn path() -> std::path::PathBuf {
    crate::safety::mine().join("pointer.txt")
}
pub fn load() -> Look {
    std::fs::read_to_string(path()).map_or_else(|_| Look::default(), |t| Look::read(&t))
}
/// Writes next to the old file first, so a power cut never leaves half a file.
pub fn save(l: &Look) -> std::io::Result<()> {
    let new = path().with_extension("new");
    std::fs::write(&new, l.text())?;
    std::fs::rename(new, path())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::*;
    fn drawn() -> Look {
        let mut l = Look {
            set: Set::Yours,
            glow: 55,
            glass: true,
            ..Default::default()
        };
        let mut a = full(piece(
            Poly,
            &[
                [5.0, 4.0],
                [21.0, 12.6],
                [14.4, 14.6],
                [17.6, 21.0],
                [14.0, 22.6],
                [11.0, 16.2],
                [6.4, 20.6],
            ],
            1.4,
        ));
        a.c = 0xDFF6FF;
        a.e = Some(0x3DD9FF);
        l.own[0] = Some(Drawn {
            pieces: vec![a],
            hot: [4.0, 3.0],
        });
        l
    }
    #[test]
    fn file_and_followers() {
        let mut l = drawn();
        l.own[1] = Some(Drawn {
            pieces: vec![fixed(1, [-1.6, 0.2, 1.0], 0.8), dot(3.0, 4.0, 1.0)],
            hot: [13.6, 3.6],
        });
        l.own[2] = Some(Drawn {
            pieces: vec![],
            hot: [16.0, 16.0],
        });
        assert_eq!(Look::read(&l.text()), l);
        // A broken file never breaks Quanta, and an empty board falls back to the matching shape.
        assert_eq!(
            Look::read("set what\nshape x\npoly\nshape text 1 NaN\nring 0 1 FF"),
            Look::default()
        );
        assert_eq!(l.pieces(2, Set::Yours).len(), 3);
        assert_eq!(l.pieces(2, Set::Yours)[0].c, 0xDFF6FF);
        assert_eq!(l.pieces(0, Set::Quanta), vec![arrow()]);
        // Working takes your arrow, and Quanta's little logo in your colours.
        let w = l.pieces(WORKING, Set::Yours);
        assert_eq!((w.len(), w[0].c, w[2].c), (3, 0xDFF6FF, 0x3DD9FF));
        assert_eq!(l.spins(WORKING, Set::Yours, &w), Some((1, 22.8)));
    }
    #[test]
    fn pictures() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let g = Gfx::new().unwrap();
        let mut l = drawn();
        for set in [Set::Quanta, Set::Yours] {
            l.set = set;
            let t = std::time::Instant::now();
            for i in 0..ROLES.len() {
                let p = raster(&g, &l.pieces(i, set), l.style(set), 40, 0.0, None).unwrap();
                let seen = p.chunks(4).filter(|p| p[3] > 0).count();
                assert!(seen > 60 && seen < 1500, "{} {seen}", ROLES[i].1);
                assert!(p.chunks(4).all(|p| p[..3].iter().all(|v| *v <= p[3])));
                let c = made(&g, &l, i, 40).expect(ROLES[i].1);
                let _ = unsafe { DestroyCursor(c) };
            }
            println!("{set:?} {} ms", t.elapsed().as_millis())
        }
        // The arrow is white inside, with green around it.
        let p = raster(&g, &shapes(0), (0.0, false), 320, 0.0, None).unwrap();
        let at = |x: usize, y: usize| &p[(y * 320 + x) * 4..][..4];
        assert_eq!(at(110, 100), [0xF4, 0xF5, 0xF3, 255]);
        assert_eq!(at(160, 65), [0x5A, 0xFF, 0x39, 255]);
        assert_eq!(at(300, 300), [0; 4]);
        assert!(shapes(0)[0].touched(&g, 11.0, 10.0, false));
        assert!(!shapes(0)[0].touched(&g, 28.0, 28.0, true))
    }
}
