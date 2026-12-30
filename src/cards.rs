//! The three live cards: NASA as a small machine from the seventies with a clear screen, GitHub as a screen
//! from a spaceship, and the news with a garland from India. What they show comes from live.rs.
use crate::{
    gfx::*,
    live::{CODE, Hit, Live, NASA, PRESS, REPO, TABS},
    side::{EDGE, FOOT, SMALL},
    ui::{Act, mix},
};
use std::f32::consts::TAU;
use windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush;
use windows_numerics::Matrix3x2;

/// GitHub keeps the size of its drawing, 380 wide, and stands as small as the clock. The other two are drawn as big as they are.
const WIDE: f32 = 380.0;
const IN: f32 = 24.0;
const CODE_H: f32 = 146.0;
/// Its list: three repos at a time.
const LIST: Rect = Rect { x: 12.0, y: 40.0, w: 356.0, h: 3.0 * REPO };
/// The news: as wide as the clock on the screen.
const PRESS_W: f32 = WIDE * SMALL;
const PRESS_H: f32 = 299.0;
/// Lower than this it has no room for a story.
const PRESS_LEAST: f32 = 120.0;
const PRESS_TOP: f32 = 56.0;
/// The biggest of all.
const MACHINE: (f32, f32) = (460.0, 330.0);
/// Between two cards on the screen.
const GAP: f32 = 9.0;
const SAFFRON: u32 = 0xFF9F43;

/// Something to use on a card: what it does, where, and its name.
pub type Thing = (Act, Rect, String);
/// Where the cards stand on a screen of this size, and how many units of the screen one unit of their drawing is.
/// GitHub and the news stand below the games, `below` is where those end. NASA stands in the middle, at the bottom.
pub fn places((w, h): (f32, f32), below: f32, on: [bool; 3]) -> [Option<(Rect, f32)>; 3] {
    let mut out = [None; 3];
    let (wide, mut y) = (WIDE * SMALL, below + GAP);
    let x = w - EDGE - wide;
    let end = h - FOOT;
    let code = CODE_H * SMALL;
    // On a low screen the news gets shorter first. Then GitHub goes, and then the news.
    if on[CODE] && end - y >= code + if on[PRESS] { GAP + PRESS_LEAST } else { 0.0 } {
        out[CODE] = Some((Rect::new(x, y, wide, code), SMALL));
        y += code + GAP
    }
    if on[PRESS] && end - y >= PRESS_LEAST {
        out[PRESS] = Some((Rect::new(x, y, wide, PRESS_H.min(end - y)), 1.0))
    }
    // It keeps clear of the cards on the right and of the notch at the top.
    let k = ((w - 2.0 * (EDGE + wide + 12.0)) / MACHINE.0).min((h - FOOT - 130.0) / MACHINE.1).min(1.0);
    if on[NASA] && k >= 0.6 {
        let (mw, mh) = (MACHINE.0 * k, MACHINE.1 * k);
        out[NASA] = Some((Rect::new((w - mw) / 2.0, end - mh, mw, mh), k))
    }
    out
}
/// A list on a card that the wheel turns: where it is, and how much of it does not fit.
pub type Reel = (Rect, f32);

pub struct Paint<'a> {
    pub g: &'a Gfx,
    /// Pixels for one unit here, to keep small things sharp.
    pub k: f32,
    pub light: f32,
    pub live: &'a Live,
    pub hover: Option<Hit>,
    pub now: i64,
    pub ahead: i64,
    pub items: &'a mut Vec<Thing>,
}
impl Paint<'_> {
    fn item(&mut self, hit: Hit, r: Rect, name: impl Into<String>) -> bool {
        self.items.push((Act::Live(hit), r, name.into()));
        self.hover == Some(hit)
    }
    /// On a whole pixel.
    fn snap(&self, v: f32) -> f32 {
        (v * self.k).round() / self.k
    }
    fn down(&self, r: Rect, top: u32, end: u32) -> Option<ID2D1LinearGradientBrush> {
        self.g.linear((0.0, r.y), (0.0, r.y + r.h), &[(0.0, top, 1.0), (1.0, end, 1.0)])
    }
    fn shaded(&self, r: Rect, radius: f32, top: u32, end: u32) {
        if let Some(b) = self.down(r, top, end) {
            self.g.pill_of(r, radius, &b)
        }
    }
    /// One dot of a letter, in whole pixels.
    fn cell(&self, cell: f32) -> f32 {
        (cell * self.k).round().max(1.0) / self.k
    }
    /// Letters of dots, from x to the right and from y down.
    fn dots(&self, t: &str, x: f32, y: f32, cell: f32, c: Rgba) {
        let cell = self.cell(cell);
        let (x, y) = (self.snap(x), self.snap(y));
        for (i, l) in t.chars().enumerate() {
            for (row, bits) in letter(l).into_iter().enumerate() {
                for k in (0..5).filter(|k| bits >> (4 - k) & 1 == 1) {
                    let at = (i * 6 + k) as f32;
                    self.g.fill(Rect::new(x + at * cell, y + row as f32 * cell, cell * 0.94, cell * 0.94), c)
                }
            }
        }
    }
    /// The same in the middle of a place.
    fn dots_in(&self, t: &str, r: Rect, cell: f32, c: Rgba) {
        let one = self.cell(cell);
        let wide = (t.chars().count() as f32 * 6.0 - 1.0) * one;
        self.dots(t, r.x + (r.w - wide) / 2.0, r.y + (r.h - 7.0 * one) / 2.0, cell, c)
    }
    /// "11:09", or with the day when it is not today.
    fn when(&self, at: i64) -> String {
        let day = |t: i64| (t + self.ahead).div_euclid(86400);
        let time = crate::side::hour(at, self.ahead);
        if day(at) == day(self.now) {
            time
        } else {
            format!("{} {time}", crate::side::short(day(at)).to_uppercase())
        }
    }
    /// How far a list is turned here, on whole pixels, and how much of it does not fit.
    fn turned(&self, card: usize, full: f32, list: Rect) -> (f32, f32) {
        let over = (full - list.h).max(0.0);
        (self.snap(self.live.roll(card).min(over)), over)
    }
    /// The small mark beside a list: how long it is and where you are.
    fn thumb(&self, list: Rect, x: f32, w: f32, (roll, over): (f32, f32), c: Rgba) {
        if over > 0.0 {
            let part = list.h / (list.h + over);
            self.g.pill(Rect::new(x, list.y + roll * part, w, list.h * part), w / 2.0, c)
        }
    }

    // ---- NASA
    pub fn nasa(&mut self) {
        let (g, live) = (self.g, self.live);
        let (w, h) = MACHINE;
        let case = Rect::new(0.0, 0.0, w, h);
        g.raised(case, 26.0, self.light, 1.8);
        self.shaded(case, 26.0, 0x262928, 0x171918);
        g.through_pill(case, 26.0, || {
            if let Some(b) = g.radial(w / 2.0, -60.0, 330.0, &[(0.0, WHITE, 0.2), (1.0, WHITE, 0.0)]) {
                unsafe { g.dc.FillRectangle(&case.d2d(), &b) }
            }
        });
        g.fill(Rect::new(24.0, 0.5, w - 48.0, 1.0), (WHITE, 0.2));
        g.fill(Rect::new(24.0, h - 2.0, w - 48.0, 2.0), (0, 0.3));
        // The name between fine lines, in wide letters.
        let step = |l: &str| 1.25 * (g.width(l, 20.0, 800) + 2.8);
        let name = ["N", "A", "S", "A"];
        let wide: f32 = name.iter().map(|l| step(l)).sum::<f32>() - 3.5;
        let from = (w - wide) / 2.0;
        let mut x = from;
        for l in name {
            let m = Matrix3x2 { M11: 1.25, M12: 0.0, M21: 0.0, M22: 1.0, M31: x, M32: 10.0 };
            g.with(m, || g.text(l, Rect::new(0.0, 0.0, 24.0, 26.0), 20.0, 800, Align::Left, (INK, 1.0)));
            x += step(l)
        }
        for i in 0..4 {
            let (y, thin) = (self.snap(16.5 + i as f32 * 4.0), 1.0 / self.k);
            for (a, b) in [(22.0, from - 16.0), (from + wide + 16.0, w - 22.0)] {
                g.fill(Rect::new(a, y, b - a, thin), (DIM, 0.8))
            }
        }
        // A clear, flat screen.
        let frame = Rect::new(18.0, 44.0, 304.0, 236.0);
        g.pill(Rect::new(frame.x, frame.y + 1.0, frame.w, frame.h), 12.0, (WHITE, 0.2));
        g.pill(frame, 12.0, (0x050607, 1.0));
        let glass = Rect::new(24.0, 50.0, 292.0, 224.0);
        let what = match (live.radar, live.rock(self.now), live.photos.get(live.day)) {
            (true, Some(r), _) => format!("Asteroid {}, it passes at {}, {:.1} times as far as the Moon. Open its page", r.name, self.when(r.at), r.moons),
            (false, _, Some(p)) => format!("NASA's picture of {}: {}. Open its page", p.0.day, p.0.title),
            _ => live.why(NASA).into(),
        };
        let on = self.item(Hit::Screen, glass, what);
        g.pill(glass, 7.0, (0x07090A, 1.0));
        self.screen(glass);
        if on {
            g.frame(glass, 7.0, 1.0, (WHITE, 0.4))
        }
        for i in 0..108 {
            g.dot(30.0 + (i % 36) as f32 * 8.0, 294.0 + (i / 36) as f32 * 8.0, 2.0, (0, 0.85))
        }
        // The keys at the right.
        let x = 338.0;
        let tag = |t: &str, y: f32| {
            g.text(t, Rect::new(x - 8.0, y, 120.0, 14.0), 12.0, 600, Align::Center, (INK, 1.0))
        };
        let last = live.photos.len().saturating_sub(1);
        let (a, b, can) = (x + 3.0, x + 54.0, !live.radar);
        tag("Screen", 44.0);
        self.well(x, 62.0);
        self.key(Hit::Photo, a, 65.0, "Photo", "Show the picture", !live.radar, true);
        self.key(Hit::Rock, b, 65.0, "Rock", "Show the next asteroid", live.radar, true);
        tag("Day", 109.0);
        self.well(x, 127.0);
        self.key(Hit::Older, a, 130.0, "<", "The picture of the day before", false, can && live.day < last);
        self.key(Hit::Newer, b, 130.0, ">", "The picture of the day after", false, can && live.day > 0);
        // The next asteroid, always in sight.
        tag("Next asteroid", 174.0);
        let slot = Rect::new(x, 192.0, 104.0, 36.0);
        g.pill(Rect::new(slot.x, slot.y + 1.0, slot.w, slot.h), 7.0, (WHITE, 0.14));
        g.pill(slot, 7.0, (0x050807, 1.0));
        match live.rock(self.now) {
            Some(r) => {
                let t = self.when(r.at);
                self.dots_in(&t, slot, if t.len() > 6 { 1.6 } else { 3.2 }, (GREEN, 1.0));
                let r = Rect::new(x - 8.0, 231.0, 120.0, 15.0);
                g.text(&format!("{:.1} moons away", live.rock(self.now).map_or(0.0, |r| r.moons)), r, 11.5, 400, Align::Center, (DIM, 1.0))
            }
            None => self.dots_in("--:--", slot, 3.2, (GREEN, 0.35)),
        }
        let r = Rect::new(x, 255.0, 104.0, 32.0);
        let on = self.item(Hit::Page, r, "Open the page at NASA");
        self.cap(r, (0x93C9C8, 0x6FA9A9), on, false);
        g.text("Open page", Rect::new(r.x, r.y - 1.5, r.w, r.h), 13.0, 600, Align::Center, (0x10292A, 1.0));
        // Green only while what you see is fresh.
        let (say, c) = match (live.old(NASA), live.photos.is_empty()) {
            (Some(h), _) => (format!("{h} h old"), SAFFRON),
            (_, true) => ("Waiting".into(), DIM),
            _ => ("Live".into(), GREEN),
        };
        let wide = g.width(&say, 12.0, 600);
        let from = x + (104.0 - wide - 15.0) / 2.0;
        g.dot(from + 4.0, 304.0, 7.0, (c, 0.14));
        g.dot(from + 4.0, 304.0, 5.5, (0, 0.6));
        g.dot(from + 4.0, 304.0, 4.0, (c, 1.0));
        g.text(&say, Rect::new(from + 15.0, 297.0, wide + 4.0, 14.0), 12.0, 600, Align::Left, (INK, 1.0))
    }
    /// The dark groove around two keys.
    fn well(&self, x: f32, y: f32) {
        self.g.pill(Rect::new(x, y + 1.0, 104.0, 38.0), 8.0, (WHITE, 0.12));
        self.g.pill(Rect::new(x, y, 104.0, 38.0), 8.0, (0x0C0E0D, 1.0))
    }
    /// A key as you press it: a lighter top, a dark foot. `down`: it stays pressed.
    fn cap(&self, r: Rect, (top, end): (u32, u32), on: bool, down: bool) {
        let g = self.g;
        let lit = |c| if on { mix(c, WHITE, 0.1) } else { c };
        let (dy, foot) = if down { (1.0, 1.0) } else { (0.0, 3.0) };
        let r = Rect::new(r.x, r.y + dy, r.w, r.h - dy);
        g.pill(r, 5.0, (mix(end, 0, 0.35), 1.0));
        self.shaded(Rect::new(r.x, r.y, r.w, r.h - foot), 5.0, lit(top), lit(end));
        g.fill(Rect::new(r.x + 4.5, r.y + 0.3, r.w - 9.0, 1.0), if down { (0, 0.25) } else { (WHITE, 0.24) })
    }
    fn key(&mut self, hit: Hit, x: f32, y: f32, t: &str, name: &str, down: bool, can: bool) {
        let g = self.g;
        let r = Rect::new(x, y, 47.0, 32.0);
        let say = if down { format!("{name}, on") } else { name.to_string() };
        let on = can && self.item(hit, r, say);
        self.cap(r, if down { (0xA9CC74, 0x86AE55) } else { (0x3A3E3C, 0x2A2D2C) }, on, down);
        let c = match (down, can) {
            (true, _) => (0x1C2610, 1.0),
            (_, true) => (INK, 1.0),
            _ => (DIM, 0.4),
        };
        let (mx, my) = (r.x + r.w / 2.0, r.y + 14.5 + down as u8 as f32);
        match t {
            "<" => g.icon("M12.5 4L6.5 10l6 6", mx, my, 13.0, 3.0, c, false),
            ">" => g.icon("M7.5 4l6 6l-6 6", mx, my, 13.0, 3.0, c, false),
            _ => g.text(t, Rect::new(r.x, my - 10.0, r.w, 20.0), 13.0, 600, Align::Center, c),
        }
    }
    fn screen(&self, r: Rect) {
        let (g, live) = (self.g, self.live);
        let (cx, cy) = r.mid();
        match (live.radar, live.rock(self.now), live.photos.get(live.day)) {
            (true, Some(rock), _) => {
                // The Earth, the way of the Moon, and the rock that goes by.
                let (x, y) = (r.x + 66.0, r.y + 118.0);
                g.dot(x, y, 19.0, (0x4A7FB5, 1.0));
                let mut way = String::new();
                for i in 0..33 {
                    let at = |t: f32| {
                        let (s, c) = (t / 33.0 * TAU).sin_cos();
                        (66.0 + 42.0 * s, 118.0 - 42.0 * c)
                    };
                    let ((a, b), (c, d)) = (at(i as f32), at(i as f32 + 0.4));
                    way += &format!("M{a:.2} {b:.2}L{c:.2} {d:.2}")
                }
                self.shape(&way, r.x, r.y, 1.0, (DIM, 0.8), false);
                self.shape("M8 204L122 20", r.x, r.y, 1.0, (DIM, 0.5), false);
                g.dot(x + 29.7, y - 29.7, 4.5, (INK, 1.0));
                self.shape("M106 34l10-3l6 8l-5 9l-10-1z", r.x, r.y, 0.0, (GREEN, 1.0), true);
                let t = self.when(rock.at);
                self.dots(&t, r.x + 138.0, r.y + 34.0, if t.len() > 6 { 2.4 } else { 4.0 }, (INK, 1.0));
                let words = |t: &str, y: f32| {
                    let at = Rect::new(r.x + 138.0, r.y + y, r.w - 146.0, 21.0);
                    g.text(t, at, 14.5, 400, Align::Left, (INK, 1.0))
                };
                words(&rock.name, 73.0);
                words(&format!("{:.1} moons away", rock.moons), 94.0)
            }
            (false, _, Some((p, pic))) => {
                if let Some(b) = pic {
                    g.cover(b, r, r, 7.0)
                }
                let w = r.w - 30.0;
                let h = 19.0 * g.count(&p.title, w, 15.0).min(2) as f32;
                let foot = Rect::new(r.x, r.y + r.h - h - 38.0, r.w, h + 38.0);
                let shade = [(0.0, SPACE, 0.0), (0.6, SPACE, 0.82), (1.0, SPACE, 0.82)];
                if let Some(b) = g.linear((0.0, foot.y), (0.0, foot.y + foot.h), &shade) {
                    g.clip(foot, || g.pill_of(r, 7.0, &b))
                }
                g.lines(&p.title, Rect::new(r.x + 15.0, r.y + r.h - h - 12.0, w, h + 1.0), 15.0, 19.0, (INK, 1.0));
                let w = g.width(&p.day, 13.0, 400) + 14.0;
                let day = Rect::new(r.x + r.w - w - 9.0, r.y + 9.0, w, 18.0);
                g.pill(day, 4.0, (SPACE, 0.66));
                g.text(&p.day, day, 13.0, 400, Align::Center, (INK, 1.0))
            }
            _ => {
                g.middle(live.why(NASA), cx, cy - 20.0, r.w - 40.0, (14.5, 20.0), 2, (DIM, 1.0));
            }
        }
    }
    /// A shape in the units of the card.
    fn shape(&self, d: &str, x: f32, y: f32, width: f32, c: Rgba, fill: bool) {
        self.g.icon(d, x + 10.0, y + 10.0, 20.0, width, c, fill)
    }

    // ---- GitHub
    pub fn code(&mut self) -> Reel {
        let (g, live, h) = (self.g, self.live, CODE_H);
        for i in 0..14 {
            let s = i as f32 * 2.4;
            g.pill(Rect::new(6.0 - s, 15.0 - s, WIDE - 12.0 + 2.0 * s, h - 12.0 + 2.0 * s), 14.0 + s, (0, 0.052))
        }
        // Two corners are cut off.
        let body = g.path("M14 .5H362L379.5 18V132A13.500 13.500 0 0 1 366 145.500H18L.5 128V14A13.500 13.500 0 0 1 14 .5Z");
        let Some(body) = body else { return (LIST, 0.0) };
        let brush = |stops: &[(f32, u32, f32)], a, b| g.linear(a, b, stops);
        unsafe {
            g.dc.FillGeometry(&body, g.ink((PANEL, 1.0)), None);
            let hexes = brush(&[(0.0, WHITE, 0.0), (1.0, WHITE, 0.1)], (210.0, 0.0), (WIDE, 0.0));
            if let (Some(b), Some(p)) = (hexes, g.path(&hexes_of(h))) {
                g.clip(Rect::new(0.0, 18.0, WIDE - 1.0, h - 19.0), || g.dc.DrawGeometry(&p, &b, 1.0, g.pen()))
            }
            let rim = [(0.0, WHITE, 0.5), (0.34, WHITE, 0.15), (1.0, WHITE, 0.1)];
            if let Some(b) = brush(&rim, (WIDE - 60.0, 0.0), (60.0, h)) {
                g.dc.DrawGeometry(&body, &b, 1.0, g.pen())
            }
        }
        self.shape("M354 7L373 26M368 7h-6", 0.0, 0.0, 1.5, (GREEN, 1.0), false);
        self.shape("M7 0L24 17", 0.0, h - 24.0, 1.5, (GREEN, 1.0), false);
        self.shape("M24 36.500H150l5-5h201", 0.0, 0.0, 1.0, (WHITE, 0.16), false);
        g.dot(24.0, 36.5, 2.0, (GREEN, 1.0));
        let line = Rect::new(IN, 11.0, WIDE - 2.0 * IN, 20.0);
        g.text("GitHub", line, 15.0, 400, Align::Left, (INK, 1.0));
        let note = live.old(CODE).map_or("Booming this week".into(), |h| format!("{h} h old"));
        g.text(&note, Rect::new(line.x, line.y, line.w - 8.0, 20.0), 13.0, 400, Align::Right, (DIM, 1.0));
        if live.repos.is_empty() {
            let r = Rect::new(IN, LIST.y + 2.0, line.w, 24.0);
            g.text(live.why(CODE), r, 14.0, 400, Align::Left, (DIM, 1.0));
            return (LIST, 0.0);
        }
        let top = live.repos[0].stars.max(1);
        let (roll, over) = self.turned(CODE, live.repos.len() as f32 * REPO, LIST);
        g.clip(LIST, || {
            for (i, repo) in live.repos.iter().enumerate() {
                let r = Rect::new(LIST.x, LIST.y + i as f32 * REPO - roll, LIST.w, REPO - 0.5);
                let Some(seen) = within(r, LIST) else { continue };
                let stars = thousands(repo.stars);
                if self.item(Hit::Repo(i), seen, format!("{}: {}, {stars} new stars this week. Open it", repo.skill, repo.name)) {
                    let b = brush(&[(0.0, GREEN, 0.12), (1.0, WHITE, 0.05)], (r.x, 0.0), (r.x + r.w, 0.0));
                    if let Some(b) = b {
                        g.pill_of(r, 2.0, &b)
                    }
                }
                let my = r.y + r.h / 2.0;
                let c = if i == 0 { (GREEN, 0.9) } else { (WHITE, 0.35) };
                self.shape("M12 1.500l10 5.750v11.500l-10 5.750l-10-5.750V7.250z", 22.0, my - 13.0, 1.0, c, false);
                g.text(&(i + 1).to_string(), Rect::new(22.0, my - 10.0, 24.0, 20.0), 12.0, 400, Align::Center, (INK, 1.0));
                g.text(&repo.skill, Rect::new(58.0, r.y, 210.0, 18.0), 14.5, 400, Align::Left, (INK, 1.0));
                g.text(repo.short(), Rect::new(58.0, r.y + 17.0, 210.0, 14.5), 12.0, 400, Align::Left, (DIM, 1.0));
                let right = WIDE - IN;
                g.text(&format!("+{stars}"), Rect::new(right - 90.0, r.y, 90.0, 18.0), 14.0, 400, Align::Right, (INK, 1.0));
                let full = ((repo.stars as f32 / top as f32 * 9.0).round() as usize).max(1);
                for j in 0..9 {
                    let c = if j < full { (GREEN, 1.0) } else { (WHITE, 0.14) };
                    self.shape("M1.800 0h5l-1.800 5h-5z", right - 63.0 + j as f32 * 7.0, r.y + 22.0, 0.0, c, true)
                }
            }
        });
        self.thumb(LIST, WIDE - 8.0, 4.0, (roll, over), (GREEN, 0.55));
        (LIST, over)
    }

    // ---- The news
    pub fn press(&mut self, h: f32) -> Reel {
        let (g, live, w) = (self.g, self.live, PRESS_W);
        g.raised(Rect::new(0.0, 0.0, w, h), 16.0, self.light, 1.8);
        g.through_pill(Rect::new(1.0, 1.0, w - 2.0, h - 2.0), 15.0, || {
            g.at(0.9375, w - 30.0, h - 32.0, || self.mandala());
            g.at(SMALL, 0.0, 0.0, || self.garland())
        });
        let mut x = 17.0;
        for (i, name) in TABS.into_iter().enumerate() {
            let on = live.tab == i;
            let wide = g.width(name, 14.0, 400);
            let mark = if on { 20.0 } else { 0.0 };
            let r = Rect::new(x - 8.0, 21.0, wide + mark + 16.0, 26.0);
            let say = if on { format!("{name}, chosen") } else { format!("News: {name}") };
            let lit = self.item(Hit::Tab(i), r, say);
            if lit {
                g.pill(r, 9.0, (WHITE, 0.075))
            }
            if on {
                self.lotus(x, r.y + 7.5)
            }
            let c = if on || lit { INK } else { DIM };
            g.text(name, Rect::new(x + mark, r.y, wide + 4.0, 26.0), 14.0, 400, Align::Left, (c, 1.0));
            x += wide + mark + 16.0
        }
        let paper = live.old(PRESS).map_or("The Hindu".into(), |h| format!("The Hindu, {h} h"));
        g.text(&paper, Rect::new(w - 117.0, 25.0, 100.0, 18.0), 11.5, 400, Align::Right, (DIM, 1.0));
        let part = (w - 34.0) / 3.0;
        for (i, c) in [SAFFRON, INK, GREEN].into_iter().enumerate() {
            g.fill(Rect::new(17.0 + part * i as f32, self.snap(52.0), part, 1.0), (c, 0.5))
        }
        let list = Rect::new(6.0, PRESS_TOP, w - 10.0, h - PRESS_TOP - 5.0);
        let all = &live.press[live.tab];
        if all.is_empty() {
            let r = Rect::new(17.0, list.y + 6.0, w - 34.0, 22.0);
            g.text(live.why(PRESS), r, 12.5, 400, Align::Left, (DIM, 1.0));
            return (list, 0.0);
        }
        // Each story takes the lines it needs, up to three.
        let (line, words) = (16.5, 211.0);
        let rows: Vec<_> = all.iter().map(|s| line * g.count(&s.title, words, 12.5).min(3) as f32 + 11.0).collect();
        let (roll, over) = self.turned(PRESS, rows.iter().sum(), list);
        let mut y = list.y - roll;
        g.clip(list, || {
            for (i, (s, high)) in all.iter().zip(rows).enumerate() {
                let r = Rect::new(list.x, y, list.w, high);
                y += high;
                let Some(seen) = within(r, list) else { continue };
                let age = age(self.now - s.at);
                if self.item(Hit::Story(i), seen, format!("{}, {age} ago, The Hindu", s.title)) {
                    g.pill(r, 10.0, (WHITE, 0.075))
                }
                g.lines(&s.title, Rect::new(17.0, r.y + 5.0, words, high - 10.0), 12.5, line, (INK, 1.0));
                g.text(&age, Rect::new(w - 73.0, r.y + 5.0, 60.0, line), 11.0, 400, Align::Right, (DIM, 1.0))
            }
        });
        self.thumb(list, w - 6.0, 3.0, (roll, over), (WHITE, 0.26));
        (list, over)
    }
    /// Marigolds on a string, with a mango leaf at each knot, as they hang over doors.
    fn garland(&self) {
        let g = self.g;
        let step = WIDE / 14.0;
        for i in 0..14 {
            let x = i as f32 * step;
            self.shape("M0 5c3.400 3.500 3 8 0 12c-3-4-3.400-8.500 0-12z", x, 0.0, 0.0, (GREEN, 0.45), true);
            for k in 0..6 {
                let u = k as f32 / 6.0;
                let (r, a) = if k == 0 { (2.7, 0.9) } else { (2.1, if k % 2 == 1 { 0.55 } else { 0.9 }) };
                g.dot(x + u * step, 3.0 + 36.0 * u * (1.0 - u), r, (SAFFRON, a))
            }
        }
    }
    /// Rings of petals around where it stands.
    fn mandala(&self) {
        let g = self.g;
        let turned = |a: f32, f: &dyn Fn()| {
            let (s, c) = a.sin_cos();
            g.with(Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: 0.0, M32: 0.0 }, f)
        };
        for (n, d, a, shift) in [
            (8, "M0 -8C-8 -17 -6.400 -20 0 -26C6.400 -20 8 -17 0 -8Z", 0.26, 0.0),
            (16, "M0 -24C-7 -35 -5.600 -40 0 -46C5.600 -40 7 -35 0 -24Z", 0.19, 0.5),
            (24, "M0 -46C-7 -57 -5.600 -62 0 -68C5.600 -62 7 -57 0 -46Z", 0.14, 0.0),
        ] {
            for i in 0..n {
                turned((i as f32 + shift) / n as f32 * TAU, &|| self.shape(d, 0.0, 0.0, 1.0, (SAFFRON, a), false))
            }
        }
        g.ring(0.0, 0.0, 7.0, 1.0, (SAFFRON, 0.26));
        g.ring(0.0, 0.0, 70.0, 1.0, (SAFFRON, 0.14));
        for i in 0..48 {
            let (s, c) = (i as f32 / 48.0 * TAU).sin_cos();
            g.dot(74.0 * s, -74.0 * c, 1.1, (SAFFRON, 0.24))
        }
    }
    fn lotus(&self, x: f32, y: f32) {
        for d in [
            "M7.500 0C10 3 10 7 7.500 10.500C5 7 5 3 7.500 0Z",
            "M1 3.500C4 4 6 7 6.500 10.500C3 10 1 7 1 3.500Z",
            "M14 3.500C14 7 12 10 8.500 10.500C9 7 11 4 14 3.500Z",
        ] {
            self.shape(d, x, y, 0.0, (SAFFRON, 1.0), true)
        }
    }
}
/// The part of a row that can be seen in its list.
fn within(r: Rect, list: Rect) -> Option<Rect> {
    let (a, b) = (r.y.max(list.y), (r.y + r.h).min(list.y + list.h));
    (b - a > 1.0).then(|| Rect::new(r.x, a, r.w, b - a))
}
/// A light that runs along the top edge of the GitHub card, `r` on the screen. `t`: seconds.
pub fn gleam(g: &Gfx, r: Rect, t: f32) {
    // Three seconds along the edge, then three of rest.
    let part = (t / 6.0).fract() * 2.0;
    if part < 1.0 {
        let a = (part * 6.0).min((1.0 - part) * 6.0).min(1.0);
        let wide = r.w - 24.0;
        let at = part * part * (3.0 - 2.0 * part) * wide;
        for i in 0..10 {
            let x = at - i as f32 * 2.0;
            if x >= 0.0 {
                g.fill(Rect::new(r.x + 10.5 + x, r.y, 2.0, 1.2), (GREEN, a * (1.0 - i as f32 / 10.0)))
            }
        }
    }
}
/// Six-sided cells at the right of the GitHub card.
fn hexes_of(h: f32) -> String {
    let mut d = String::new();
    for r in 0..(h / 15.6) as i32 + 2 {
        for q in 0..9 {
            let x = 236.0 + q as f32 * 18.0 + (r % 2) as f32 * 9.0;
            d += &format!("M{x} {:.1}l7.8 4.5v9l-7.8 4.5l-7.8 -4.5v-9z", r as f32 * 15.6 - 13.0)
        }
    }
    d
}
/// Like 8.9k.
fn thousands(n: u32) -> String {
    match n {
        ..1000 => n.to_string(),
        ..100_000 => format!("{:.1}k", n as f32 / 1000.0),
        _ => format!("{}k", n / 1000),
    }
}
fn age(s: i64) -> String {
    match s.max(0) / 60 {
        m @ ..60 => format!("{} min", m.max(1)),
        m @ ..1440 => format!("{} h", m / 60),
        m => format!("{} d", m / 1440),
    }
}
/// Five dots wide and seven high. Only what a day and a time need.
fn letter(c: char) -> [u8; 7] {
    match c {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'W' => [17, 17, 17, 21, 21, 27, 17],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_fits() {
        let all = [true; 3];
        let p = |w, h, below, on| {
            let v = places((w, h), below, on);
            for (r, _) in v.iter().flatten() {
                assert!(r.x >= 0.0 && r.x + r.w <= w && r.y > 0.0 && r.y + r.h <= h - FOOT + 0.1, "{r:?}")
            }
            // They never lie on each other.
            let v2: Vec<_> = v.iter().flatten().map(|x| x.0).collect();
            for (i, a) in v2.iter().enumerate() {
                for b in &v2[i + 1..] {
                    assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, "{a:?} {b:?}")
                }
            }
            v.map(|x| x.map(|(r, k)| (r.x.round(), r.y.round(), r.w.round(), r.h.round(), k)))
        };
        // As in the drawing: 1536 x 864 with the weather and three games.
        let v = p(1536.0, 864.0, 417.25, all);
        assert_eq!(v[NASA], Some((538.0, 514.0, 460.0, 330.0, 1.0)));
        assert_eq!(v[CODE], Some((1227.0, 426.0, 285.0, 110.0, SMALL)));
        assert_eq!(v[PRESS], Some((1227.0, 545.0, 285.0, 299.0, 1.0)));
        // Lower: the news gets shorter, then GitHub goes. A narrow screen makes NASA smaller.
        let v = p(1280.0, 720.0, 417.25, all);
        assert_eq!((v[NASA].unwrap().4, v[PRESS].unwrap().3), (1.0, 155.0));
        let v = p(1024.0, 640.0, 417.25, all);
        assert!(v[CODE].is_none() && v[PRESS].is_some() && v[NASA].unwrap().4 < 1.0);
        assert_eq!(p(800.0, 500.0, 417.25, all), [None; 3]);
        // A card that is off leaves its place to the next one.
        let v = p(1536.0, 864.0, 417.25, [false, false, true]);
        assert_eq!((v[NASA], v[PRESS].unwrap().1), (None, 426.0));
        assert_eq!(p(1536.0, 864.0, 417.25, [false; 3]), [None; 3])
    }
    #[test]
    fn rows_in_a_list() {
        let list = Rect::new(0.0, 100.0, 50.0, 100.0);
        assert_eq!(within(Rect::new(0.0, 90.0, 50.0, 30.0), list), Some(Rect::new(0.0, 100.0, 50.0, 20.0)));
        assert_eq!(within(Rect::new(0.0, 190.0, 50.0, 30.0), list), Some(Rect::new(0.0, 190.0, 50.0, 10.0)));
        assert_eq!((within(Rect::new(0.0, 60.0, 50.0, 40.0), list), within(Rect::new(0.0, 200.0, 50.0, 9.0), list)), (None, None))
    }
    #[test]
    fn numbers_and_letters() {
        assert_eq!((thousands(999), thousands(22065), thousands(250_000)), ("999".into(), "22.1k".into(), "250k".into()));
        assert_eq!((age(-5), age(3599), age(7200), age(200_000)), ("1 min".into(), "59 min".into(), "2 h".into(), "2 d".into()));
        for c in "MON TUE WED THU FRI SAT SUN 0123456789:".chars().filter(|c| *c != ' ') {
            assert!(letter(c) != [0; 7], "{c}")
        }
    }
}
