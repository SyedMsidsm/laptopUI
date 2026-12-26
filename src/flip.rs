//! Alt+Tab: live pictures of all windows in the middle of the screen. Windows draws the pictures, we draw the rest.
use crate::{
    apps::{self, Pics},
    gfx::*,
    sky,
    spaces::{self, Space},
    start,
    ui::{self, *},
};
use std::rc::Rc;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::*,
        UI::WindowsAndMessaging::{WS_EX_NOACTIVATE, WS_EX_TOPMOST},
    },
    core::*,
};

struct Card {
    h: HWND,
    title: String,
    /// The program's key on the strip, for its logo.
    key: String,
    thumb: isize,
    /// How wide and how high the window is.
    size: (f32, f32),
    r: Rect,
}
/// One of your desktops, small, with its windows where they stand.
struct Room {
    space: Space,
    r: Rect,
    thumbs: Vec<isize>,
}
/// A window you carry to another desktop.
struct Carry {
    i: usize,
    from: (f32, f32),
    home: Rect,
    moves: bool,
    over: Option<usize>,
}
/// What Act::Do means here: go to a desktop, take it away, or make one.
pub const GO_TO: u8 = 30;
pub const AWAY: u8 = 31;
pub const MAKE: u8 = 32;
pub struct Flip {
    pub s: Surface,
    /// Your desktops, only with Win+Tab. Then it fills the screen.
    rooms: Vec<Room>,
    carry: Option<Carry>,
    whole: Rect,
    cards: Vec<Card>,
    pub at: usize,
    r: Rect,
    /// Where the mouse was when it opened. It chooses only after it moved.
    pub rest: (i32, i32),
    pub dirty: bool,
    pub shown: bool,
}
const PAD: f32 = 22.0;
const GAP: f32 = 12.0;
const HEAD: f32 = 34.0;
const ROOM: f32 = 36.0;
/// The row with the desktops: how wide each one is, and where the windows below it begin.
const DESK: f32 = 168.0;
const BELOW: f32 = 186.0;

/// How high the pictures are, and where each card goes. The biggest that fits, and never more than fit.
fn layout(sizes: &[(f32, f32)], most: (f32, f32)) -> (Vec<Rect>, (f32, f32)) {
    let wide =
        |t: f32, s: &(f32, f32)| (t * s.0 / s.1.max(1.0)).clamp(t * 0.7, t * 2.0).round() + 16.0;
    let mut high = 170.0;
    loop {
        let (mut rows, mut x) = (vec![vec![]], 0.0f32);
        for s in sizes {
            let w = wide(high, s);
            if x > 0.0 && x + GAP + w > most.0 - 2.0 * PAD {
                rows.push(vec![]);
                x = 0.0
            }
            x += if x > 0.0 { GAP } else { 0.0 } + w;
            rows.last_mut().unwrap().push(w)
        }
        let tall = high + HEAD + 8.0;
        let fits = ((most.1 - 2.0 * PAD + GAP) / (tall + GAP)) as usize;
        if rows.len() > fits && high > 62.0 {
            high -= 12.0;
            continue;
        }
        // shortcut: more windows than fit on the screen at the smallest size are left out, scroll when someone has more than about 60
        rows.truncate(fits.max(1));
        let long = |r: &Vec<f32>| r.iter().sum::<f32>() + GAP * (r.len().max(1) - 1) as f32;
        let w = rows.iter().map(long).fold(0.0, f32::max);
        let mut out = vec![];
        for (i, r) in rows.iter().enumerate() {
            let mut x = PAD + (w - long(r)) / 2.0;
            for c in r {
                out.push(Rect::new(x, PAD + i as f32 * (tall + GAP), *c, tall));
                x += c + GAP
            }
        }
        let n = rows.len() as f32;
        return (out, (w + 2.0 * PAD, n * (tall + GAP) - GAP + 2.0 * PAD));
    }
}
/// The card above or below, nearest to the middle of this one.
fn beside(all: &[Rect], at: usize, down: bool) -> usize {
    let (x, y) = all[at].mid();
    let far = |r: &Rect| {
        let (a, b) = r.mid();
        ((b - y).abs(), (a - x).abs())
    };
    (all.iter().enumerate())
        .filter(|(_, r)| {
            if down {
                r.y > all[at].y + 1.0
            } else {
                r.y < all[at].y - 1.0
            }
        })
        .min_by(|a, b| far(a.1).partial_cmp(&far(b.1)).unwrap())
        .map_or(at, |x| x.0)
}

/// Your desktops in a row at the top, each with small pictures of its windows.
fn rooms(to: HWND, screen: RECT, scale: f32, w: f32) -> Vec<Room> {
    let (mine, far) = (apps::windows(), apps::elsewhere());
    let where_ = spaces::of(&far);
    let all = spaces::list();
    // shortcut: with more than fit beside each other they get narrower, scroll them when someone has more than about 12
    let n = all.len() as f32;
    let wide = DESK.min((w - 160.0) / n - 14.0);
    let k = wide / (screen.right - screen.left) as f32;
    let high = (screen.bottom - screen.top) as f32 * k;
    let x = (w - (n * (wide + 14.0) + 46.0)) / 2.0;
    let make = |(i, space): (usize, Space)| {
        let r = Rect::new(x + i as f32 * (wide + 14.0), 28.0, wide, high + 28.0);
        let other = (far.iter().zip(&where_))
            .filter(|f| *f.1 == space.id)
            .map(|f| *f.0);
        let wins: Vec<HWND> = if space.here {
            mine.clone()
        } else {
            other.collect()
        };
        // Behind first, so that the one in front covers it.
        let pic = |h: &HWND| unsafe {
            if windows::Win32::UI::WindowsAndMessaging::IsIconic(*h).as_bool() {
                return None;
            }
            let s = apps::stands(*h);
            let t = DwmRegisterThumbnail(to, *h).ok()?;
            let px = |v: i32, from: i32, at: f32, most: f32| {
                ((at + ((v - from) as f32 * k).clamp(0.0, most)) * scale) as i32
            };
            let p = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
                rcDestination: RECT {
                    left: px(s.left, screen.left, r.x, wide),
                    top: px(s.top, screen.top, r.y, high),
                    right: px(s.right, screen.left, r.x, wide),
                    bottom: px(s.bottom, screen.top, r.y, high),
                },
                fVisible: TRUE,
                ..Default::default()
            };
            let _ = DwmUpdateThumbnailProperties(t, &p);
            Some(t)
        };
        Room {
            thumbs: wins.iter().rev().filter_map(pic).collect(),
            space,
            r,
        }
    };
    all.into_iter().enumerate().map(make).collect()
}
fn desks(p: &mut Page, rooms: &[Room], over: Option<usize>) {
    let g = p.g;
    for (i, d) in rooms.iter().enumerate() {
        let (r, high) = (d.r, d.r.h - 28.0);
        let says = format!(
            "{}{}",
            d.space.name,
            if d.space.here { ", you are here" } else { "" }
        );
        let l = p
            .item(Act::Do(GO_TO, i), r, &says, Kind::Button)
            .max((over == Some(i)) as u8 as f32);
        let b = Rect::new(r.x, r.y, r.w, high);
        g.pill(b, 6.0, (0x14181A, 1.0));
        let o = Rect::new(b.x - 3.0, b.y - 3.0, b.w + 6.0, b.h + 6.0);
        g.frame(
            o,
            9.0,
            if over == Some(i) { 2.0 } else { 1.0 },
            (WHITE, 0.16 + 0.7 * l),
        );
        let t = Rect::new(r.x + 12.0, r.y + high + 7.0, r.w - 36.0, 20.0);
        let w = g.width(&d.space.name, 12.5, 400).min(t.w);
        let x = r.x + (r.w - w) / 2.0;
        g.text(
            &d.space.name,
            Rect::new(x, t.y, w + 2.0, 20.0),
            12.5,
            400,
            Align::Left,
            (mix(SOFT, WHITE, l), 1.0),
        );
        if d.space.here {
            g.dot(x - 10.0, t.y + 10.5, 3.0, (GREEN, 1.0))
        }
        if rooms.len() > 1 {
            let c = Rect::new(r.x + r.w - 24.0, r.y + high + 5.0, 24.0, 24.0);
            let act = Act::Do(AWAY, i);
            let l = p.item(act, c, &format!("Remove {}", d.space.name), Kind::Button);
            p.light(c, 8.0, l * 1.6);
            let (a, y) = c.mid();
            g.icon(
                "M5 5l10 10M15 5L5 15",
                a,
                y,
                12.0,
                1.9,
                (mix(REST, WHITE, l), 1.0),
                false,
            )
        }
    }
    let last = rooms.last().unwrap().r;
    let b = Rect::new(
        last.x + last.w + 16.0,
        last.y + (last.h - 28.0) / 2.0 - 22.0,
        44.0,
        44.0,
    );
    let l = p.item(Act::Do(MAKE, 0), b, "New desktop", Kind::Button);
    g.pill(b, 22.0, (WHITE, 0.07 + 0.1 * l));
    let (x, y) = b.mid();
    g.icon(
        "M10 4v12M4 10h12",
        x,
        y,
        18.0,
        1.6,
        (mix(SOFT, WHITE, l), 1.0),
        false,
    )
}

impl Flip {
    /// `key`: which program on the strip a window belongs to.
    pub fn new(
        g: &Rc<Gfx>,
        wins: Vec<HWND>,
        key: impl Fn(HWND) -> String,
        screen: RECT,
        scale: f32,
        rest: (i32, i32),
        view: bool,
    ) -> Result<Flip> {
        let (w, h) = (
            (screen.right - screen.left) as f32 / scale,
            (screen.bottom - screen.top) as f32 / scale,
        );
        let sizes: Vec<_> = wins.iter().map(|h| apps::extent(*h)).collect();
        let most = if view { h - BELOW - 24.0 } else { h * 0.86 };
        let (places, (bw, bh)) = layout(&sizes, (w * 0.86, most));
        let (sw, sh) = if view {
            (w, h)
        } else {
            (bw + 2.0 * ROOM, bh + 2.0 * ROOM)
        };
        let (x, y) = (((w - sw) / 2.0).round(), ((h - sh) / 2.0).round());
        // Where the cards begin on the surface.
        let (ox, oy) = if view {
            ((w - bw) / 2.0, BELOW + ((most - bh) / 2.0).max(0.0))
        } else {
            (ROOM, ROOM)
        };
        let px = |v: f32| (v * scale).round() as i32;
        let at = RECT {
            left: screen.left + px(x),
            top: screen.top + px(y),
            right: screen.left + px(x + sw),
            bottom: screen.top + px(y + sh),
        };
        let s = Surface::new(
            g,
            w!("QuantaFlip"),
            Some(ui::proc),
            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("Open windows"),
            at,
            scale,
        )?;
        ui::never_focus(s.hwnd);
        let cards = (wins.into_iter().zip(sizes).zip(places))
            .map(|((h, size), r)| Card {
                h,
                title: apps::title(h),
                key: key(h),
                thumb: unsafe { DwmRegisterThumbnail(s.hwnd, h) }.unwrap_or(0),
                size,
                r: Rect::new(r.x + ox, r.y + oy, r.w, r.h),
            })
            .collect();
        let rooms = if view {
            rooms(s.hwnd, screen, scale, w)
        } else {
            vec![]
        };
        let mut f = Flip {
            s,
            cards,
            at: 0,
            r: Rect::new(ox, oy, bw, bh),
            rooms,
            carry: None,
            whole: Rect::new(0.0, 0.0, sw, sh),
            rest,
            dirty: true,
            shown: false,
        };
        for c in &f.cards {
            f.picture(c)
        }
        f.dirty = true;
        Ok(f)
    }
    pub fn window(&self) -> Option<HWND> {
        self.cards.get(self.at).map(|c| c.h)
    }
    pub fn view(&self) -> bool {
        !self.rooms.is_empty()
    }
    /// Another desktop came, went, or is the one you see.
    pub fn stale(&self) -> bool {
        self.view()
            && !spaces::list()
                .iter()
                .eq(self.rooms.iter().map(|r| &r.space))
    }
    pub fn space(&self, i: usize) -> Option<GUID> {
        self.rooms.get(i).map(|r| r.space.id)
    }
    // ---- A window you carry to another desktop
    pub fn grab(&mut self, h: isize, x: f32, y: f32) {
        if self.rooms.len() < 2 {
            return;
        }
        if let Some(i) = self.cards.iter().position(|c| c.h.0 as isize == h) {
            let home = self.cards[i].r;
            self.carry = Some(Carry {
                i,
                from: (x, y),
                home,
                moves: false,
                over: None,
            })
        }
    }
    /// True: it moves with your mouse.
    pub fn drag(&mut self, x: f32, y: f32) -> bool {
        let Some(c) = &mut self.carry else {
            return false;
        };
        if !c.moves && (x - c.from.0).abs() + (y - c.from.1).abs() < 9.0 {
            return false;
        }
        c.moves = true;
        let inside = |r: &Room| x >= r.r.x && x < r.r.x + r.r.w && y >= r.r.y && y < r.r.y + r.r.h;
        c.over = self.rooms.iter().position(inside);
        let i = c.i;
        self.cards[i].r = Rect::new(x - 80.0, y - 24.0, 160.0, HEAD + 90.0);
        self.picture(&self.cards[i]);
        self.dirty = true;
        true
    }
    /// You let go. Over a desktop: that window goes there. Outer None: nothing was carried.
    pub fn drop(&mut self) -> Option<Option<(isize, GUID)>> {
        let c = self.carry.take().filter(|c| c.moves)?;
        let h = self.cards[c.i].h.0 as isize;
        self.cards[c.i].r = c.home;
        self.picture(&self.cards[c.i]);
        self.dirty = true;
        let to = c
            .over
            .and_then(|i| self.rooms.get(i))
            .filter(|r| !r.space.here);
        Some(to.map(|r| (h, r.space.id)))
    }
    pub fn windows(&self) -> impl Iterator<Item = HWND> {
        self.cards.iter().map(|c| c.h)
    }
    pub fn step(&mut self, by: i32) {
        let n = self.cards.len() as i32;
        if n > 0 {
            self.at = (self.at as i32 + by).rem_euclid(n) as usize
        }
        self.dirty = true
    }
    pub fn up_down(&mut self, down: bool) {
        let all: Vec<_> = self.cards.iter().map(|c| c.r).collect();
        if !all.is_empty() {
            self.at = beside(&all, self.at, down)
        }
        self.dirty = true
    }
    pub fn choose(&mut self, h: isize) {
        if let Some(i) = self.cards.iter().position(|c| c.h.0 as isize == h) {
            self.dirty |= i != self.at;
            self.at = i
        }
    }
    fn picture(&self, c: &Card) {
        if c.thumb == 0 {
            return;
        }
        let k = self.s.scale;
        let b = Rect::new(c.r.x + 8.0, c.r.y + HEAD, c.r.w - 16.0, c.r.h - HEAD - 8.0);
        let f = (b.w / c.size.0.max(1.0)).min(b.h / c.size.1.max(1.0));
        let (w, h) = (c.size.0 * f, c.size.1 * f);
        let (x, y) = (b.x + (b.w - w) / 2.0, b.y + (b.h - h) / 2.0);
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
            rcDestination: RECT {
                left: (x * k) as i32,
                top: (y * k) as i32,
                right: ((x + w) * k) as i32,
                bottom: ((y + h) * k) as i32,
            },
            fVisible: TRUE,
            ..Default::default()
        };
        let _ = unsafe { DwmUpdateThumbnailProperties(c.thumb, &p) };
    }
    pub fn draw<'a>(
        &mut self,
        flow: &mut Flow,
        hover: Option<Act>,
        down: Option<Act>,
        logo: impl Fn(&str) -> Option<&'a Pics>,
    ) -> Result<()> {
        let glows = std::mem::replace(&mut flow.moving, false);
        let (r, at, cards, rooms, whole) = (self.r, self.at, &self.cards, &self.rooms, self.whole);
        let over = self.carry.as_ref().and_then(|c| c.over);
        let mut items = vec![];
        self.s.draw(false, |g| {
            let mut p = Page {
                g,
                flow,
                hover,
                down,
                items: vec![],
                clip: None,
            };
            if rooms.is_empty() {
                g.panel(r, 22.0, sky::light())
            } else {
                g.fill(whole, (SPACE, 0.88));
                desks(&mut p, rooms, over);
                if cards.is_empty() {
                    let t = Rect::new(0.0, BELOW, whole.w, whole.h - BELOW);
                    g.text("No windows here", t, 15.0, 400, Align::Center, (DIM, 1.0))
                }
            }
            for (i, c) in cards.iter().enumerate() {
                let (on, r) = (i == at, c.r);
                let id = c.h.0 as isize;
                let l = p.item(Act::Window(id), r, &c.title, Kind::Button);
                g.pill(r, 14.0, (WHITE, if on { 0.1 } else { 0.03 + 0.04 * l }));
                if on {
                    g.frame(r, 14.0, 2.0, (WHITE, 1.0));
                    g.pill(
                        Rect::new(r.x + 8.0, r.y + 10.0, 4.0, 16.0),
                        2.0,
                        (GREEN, 1.0),
                    )
                }
                let b = Rect::new(r.x + 18.0, r.y + 9.0, 18.0, 18.0);
                if start::own(&c.key) {
                    start::own_icon(g, &c.key, b.x + 9.0, b.y + 9.0, 18.0, INK, GREEN)
                } else if let Some(x) = logo(&c.key) {
                    g.picture(if on { &x.full } else { &x.grey }, b, 1.0)
                }
                // Some programs forget their picture while they are put away. Then you see their logo.
                let m = Rect::new(
                    r.x + r.w / 2.0 - 20.0,
                    r.y + (r.h + HEAD) / 2.0 - 24.0,
                    40.0,
                    40.0,
                );
                g.pill(
                    Rect::new(r.x + 8.0, r.y + HEAD, r.w - 16.0, r.h - HEAD - 8.0),
                    6.0,
                    (WHITE, 0.03),
                );
                if start::own(&c.key) {
                    start::own_icon(g, &c.key, m.x + 20.0, m.y + 20.0, 40.0, INK, GREEN)
                } else if let Some(x) = logo(&c.key) {
                    g.picture(&x.grey, m, 0.9)
                }
                let x = Rect::new(r.x + r.w - 31.0, r.y + 4.0, 27.0, 27.0);
                g.text(
                    &c.title,
                    Rect::new(b.x + 26.0, r.y + 2.0, x.x - b.x - 30.0, 32.0),
                    12.5,
                    if on { 500 } else { 400 },
                    Align::Left,
                    (if on { WHITE } else { SOFT }, 1.0),
                );
                let act = Act::CloseIt(id);
                let k = p.pressed(&act);
                let l = p.item(act, x, &format!("Close {}", c.title), Kind::Button);
                p.light(x, 9.0, l * 1.6);
                let (cx, cy) = x.mid();
                g.icon(
                    "M5 5l10 10M15 5L5 15",
                    cx,
                    cy,
                    14.0 * k,
                    1.8,
                    (mix(REST, WHITE, l), 1.0),
                    false,
                )
            }
            items = p.items
        })?;
        self.dirty = std::mem::replace(&mut flow.moving, glows);
        let focus = self.window().map(|h| Act::Window(h.0 as isize));
        let was = ui::view(self.s.hwnd.0 as isize).and_then(|v| v.focus);
        let new = focus.clone().filter(|_| was != focus);
        ui::show(
            self.s.hwnd,
            View {
                name: "Open windows".into(),
                items,
                scale: self.s.scale,
                focus,
            },
        );
        if !self.shown {
            self.shown = true;
            let mut r = RECT::default();
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetWindowRect(self.s.hwnd, &mut r)
            };
            self.s.show(r.left, r.top)
        }
        if let Some(a) = new {
            crate::access::focused(self.s.hwnd, &a)
        }
        Ok(())
    }
}
impl Drop for Flip {
    fn drop(&mut self) {
        let mine = self.rooms.iter().flat_map(|r| &r.thumbs);
        for t in self.cards.iter().map(|c| &c.thumb).chain(mine) {
            let _ = unsafe { DwmUnregisterThumbnail(*t) };
        }
        ui::forget(self.s.hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cards_fit() {
        let most = (1320.0, 740.0);
        for n in [1, 2, 7, 20, 45] {
            let (all, (w, h)) = layout(&vec![(1920.0, 1080.0); n], most);
            assert_eq!(all.len(), n);
            assert!(w <= most.0 && h <= most.1, "{n}: {w} {h}");
            for (i, a) in all.iter().enumerate() {
                assert!(a.x >= PAD && a.x + a.w <= w - PAD + 1.0 && a.y + a.h <= h);
                assert!(all[..i].iter().all(|b| b.y != a.y || b.x + b.w < a.x))
            }
        }
        // A very high and a very wide window keep a card you can read.
        let (all, _) = layout(&[(100.0, 2000.0), (4000.0, 100.0)], most);
        assert!(all[0].w > 120.0 && all[1].w < 380.0);
        let (all, _) = layout(&vec![(1600.0, 900.0); 7], most);
        let below = beside(&all, 0, true);
        assert!(
            all[below].y > all[0].y && beside(&all, 6, true) == 6 && beside(&all, 0, false) == 0
        );
    }
}
