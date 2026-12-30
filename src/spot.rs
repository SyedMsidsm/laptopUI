//! The menu of the right mouse button on the stars. What a choice does is in desk.rs.
use crate::{
    bits::Text,
    gfx::*,
    setup::{self, New, SIZES, SORTS, Settings},
    ui::*,
};
use std::path::PathBuf;
use windows::Win32::{Foundation::RECT, UI::Input::KeyboardAndMouse::*};

pub enum Do {
    Size(u8),
    Sort(u8),
    Refresh,
    /// It is made: show it in Folders.
    Made(PathBuf),
    Back,
    Display,
    Personal,
    Settings,
}
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Main,
    View,
    Sort,
    New,
    /// Which kind you are giving a name.
    Name(usize),
}
pub struct Spot {
    side: Side,
    kinds: Vec<New>,
    place: PathBuf,
    text: Text,
    bad: &'static str,
    /// The screen you clicked on, and how big things are there.
    pub screen: RECT,
    pub scale: f32,
}
pub const WIDE: f32 = 236.0;
/// The first page is the tallest.
pub const TALL: f32 = 310.0;
const MORE: &str = "M7.6 4.8L12.8 10l-5.2 5.2";
const BACK: &str = "M12.4 4.8L7.2 10l5.2 5.2";
struct Row {
    name: String,
    more: bool,
    on: bool,
    /// A line above it.
    line: bool,
}
impl Spot {
    pub fn new(place: PathBuf, screen: RECT, scale: f32) -> Spot {
        Spot {
            side: Side::Main,
            kinds: setup::kinds(),
            place,
            text: Text::empty(120),
            bad: "",
            screen,
            scale,
        }
    }
    fn rows(&self, set: &Settings) -> Vec<Row> {
        let row = |name: &str, more, on, line| Row {
            name: name.into(),
            more,
            on,
            line,
        };
        let list = |all: &[&str], now: Option<u8>| {
            all.iter()
                .enumerate()
                .map(|(i, n)| row(n, false, now == Some(i as u8), i == 0))
                .collect::<Vec<_>>()
        };
        let (title, rest) = match self.side {
            Side::Main => {
                return vec![
                    row("View", true, false, false),
                    row("Sort by", true, false, false),
                    row("Refresh", false, false, false),
                    row("New", true, false, true),
                    row("Background", false, false, true),
                    row("Display settings", false, false, false),
                    row("Personalize", false, false, false),
                    row("Quanta settings", false, false, false),
                ];
            }
            Side::View => ("View", list(&SIZES, Some(set.size))),
            Side::Sort => ("Sort by", list(&SORTS, Some(set.sort))),
            Side::New => (
                "New",
                list(&self.kinds.iter().map(|k| k.name).collect::<Vec<_>>(), None),
            ),
            Side::Name(i) => (self.kinds[i].name, vec![]),
        };
        let mut v = vec![row(title, false, false, false)];
        v.extend(rest);
        v
    }
    pub fn height(&self, set: &Settings) -> f32 {
        let v = self.rows(set);
        12.0 + v.len() as f32 * 34.0
            + v.iter().filter(|r| r.line).count() as f32 * 13.0
            + if !self.naming() {
                0.0
            } else if self.bad.is_empty() {
                98.0
            } else {
                120.0
            }
    }
    pub fn naming(&self) -> bool {
        matches!(self.side, Side::Name(_))
    }
    pub fn blink(&self) -> Option<std::time::Instant> {
        self.naming().then(|| self.text.blink())
    }
    /// Where the keyboard starts on this page.
    pub fn first(&mut self) -> Act {
        match self.side {
            Side::Main => Act::Choice(0),
            Side::Name(_) => Act::Naming,
            _ => Act::Choice(1),
        }
    }
    pub fn more(&self, a: &Act) -> bool {
        self.side == Side::Main && matches!(a, Act::Choice(0 | 1 | 3))
    }
    /// True: there was a page to go back to.
    pub fn back(&mut self) -> bool {
        let to = if self.naming() { Side::New } else { Side::Main };
        std::mem::replace(&mut self.side, to) != Side::Main
    }
    pub fn char(&mut self, c: char) {
        if self.naming() {
            self.bad = "";
            self.text.put(&c.to_string())
        }
    }
    /// True when this key belonged to the name.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> bool {
        self.naming() && {
            let mine = self.text.key(k, ctrl);
            if mine {
                self.bad = ""
            }
            mine
        }
    }
    pub fn press(&mut self, g: &Gfx, hit: Option<&Item>, x: f32) {
        if let Some(i) = hit.filter(|i| i.act == Act::Naming) {
            self.text.press(g, inside(i.r), 13.5, 400, x)
        }
    }
    pub fn act(&mut self, a: &Act) -> Option<Do> {
        if let (Act::Make, Side::Name(i)) = (a, self.side) {
            match self.kinds[i].make(&self.place, &self.text.s) {
                Ok(p) => return Some(Do::Made(p)),
                Err(e) => self.bad = e,
            }
            return None;
        }
        let Act::Choice(i) = *a else { return None };
        match (self.side, i) {
            (Side::Main, 0) => self.side = Side::View,
            (Side::Main, 1) => self.side = Side::Sort,
            (Side::Main, 2) => return Some(Do::Refresh),
            (Side::Main, 3) => self.side = Side::New,
            (Side::Main, 4) => return Some(Do::Back),
            (Side::Main, 5) => return Some(Do::Display),
            (Side::Main, 6) => return Some(Do::Personal),
            (Side::Main, _) => return Some(Do::Settings),
            (_, 0) => {
                self.back();
            }
            (Side::View, i) => return Some(Do::Size(i as u8 - 1)),
            (Side::Sort, i) => return Some(Do::Sort(i as u8 - 1)),
            (Side::New, i) => {
                let k = self.kinds.get(i - 1)?;
                self.text = Text::new(&k.free(&self.place), 120);
                // The name is chosen, so typing writes over it.
                self.text.key(VK_A, true);
                self.bad = "";
                self.side = Side::Name(i - 1)
            }
            _ => {}
        }
        None
    }
    pub fn paint(&self, p: &mut Page, r: Rect, set: &Settings) {
        let g = p.g;
        let mut y = r.y + 6.0;
        let sub = self.side != Side::Main;
        for (i, w) in self.rows(set).into_iter().enumerate() {
            if w.line {
                g.fill(
                    Rect::new(r.x + 12.0, y + 6.0, r.w - 24.0, 1.0),
                    (WHITE, 0.12),
                );
                y += 13.0
            }
            let b = Rect::new(r.x + 6.0, y, r.w - 12.0, 34.0);
            let back = sub && i == 0;
            let say = match (back, w.on) {
                (true, _) => format!("Back, {}", w.name),
                (_, true) => format!("{}, chosen", w.name),
                _ => w.name.clone(),
            };
            let l = p.item(Act::Choice(i), b, &say, Kind::Button);
            p.light(b, 9.0, l * 1.3);
            let c = (mix(0xDDE1DF, WHITE, l), 1.0);
            let x = b.x + if back { 30.0 } else { 12.0 };
            if back {
                g.icon(BACK, b.x + 16.0, y + 17.0, 16.0, 1.7, (DIM, 1.0), false)
            }
            g.text(
                &w.name,
                Rect::new(x, y, b.w - 44.0, 34.0),
                13.5,
                if back { 500 } else { 400 },
                Align::Left,
                c,
            );
            let end = (b.x + b.w - 17.0, y + 17.0);
            if w.more {
                g.icon(MORE, end.0, end.1, 15.0, 1.7, (DIM, 1.0), false)
            }
            if w.on {
                g.dot(end.0, end.1, 4.0, (GREEN, 1.0))
            }
            y += 34.0
        }
        if !self.naming() {
            return;
        }
        let b = Rect::new(r.x + 12.0, y + 4.0, r.w - 24.0, 40.0);
        p.item(Act::Naming, b, "Name", Kind::Text);
        g.pill(b, 11.0, (0x1B1F20, 1.0));
        g.frame(b, 11.0, 1.0, (WHITE, 0.3));
        self.text.paint(g, inside(b), 13.5, 400, true, GREEN);
        y += 52.0;
        if !self.bad.is_empty() {
            g.text(
                self.bad,
                Rect::new(r.x + 14.0, y - 3.0, r.w - 24.0, 20.0),
                12.5,
                400,
                Align::Left,
                (SOFT, 1.0),
            );
            y += 22.0
        }
        p.button(
            Act::Make,
            Rect::new(r.x + r.w - 92.0, y, 80.0, 36.0),
            "Create",
            true,
        )
    }
}
fn inside(b: Rect) -> Rect {
    Rect::new(b.x + 11.0, b.y, b.w - 22.0, b.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pages() {
        let d = std::env::temp_dir().join(format!("quanta-spot-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let set = Settings::load();
        let mut s = Spot::new(d.clone(), RECT::default(), 1.0);
        assert_eq!(s.height(&set), TALL);
        assert!(!s.back());
        s.act(&Act::Choice(0));
        assert!(matches!(s.act(&Act::Choice(3)), Some(Do::Size(2))));
        assert!(s.back() && !s.back());
        s.act(&Act::Choice(3));
        assert!(s.height(&set) <= TALL);
        s.act(&Act::Choice(1));
        assert!(s.naming() && s.height(&set) <= TALL);
        for c in "Plans".chars() {
            s.char(c)
        }
        let Some(Do::Made(p)) = s.act(&Act::Make) else {
            panic!()
        };
        assert_eq!(p, d.join("Plans"));
        assert!(p.is_dir() && s.act(&Act::Make).is_none() && !s.bad.is_empty());
        std::fs::remove_dir_all(d).unwrap()
    }
}
