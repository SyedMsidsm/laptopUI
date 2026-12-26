//! Emoji and special letters (Win+.): search, your last ones, and all of them in groups. A choice is typed into the window you came from.
use crate::{
    bits::{self, Text},
    find::{self, Query},
    gfx::*,
    sheet::{Sheet, Want},
    start::Kit,
    ui::*,
};
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Lines of "sign<tab>name<tab>other words", after a line "#Group".
const ALL: &str = include_str!("emoji.txt");
const FILE: &str = "emoji.txt";
const COLS: usize = 9;
const CELL: f32 = 44.0;
const WIDE: f32 = CELL * COLS as f32 + 28.0;
const TOP: f32 = 60.0;
const SEEN: f32 = CELL * 6.0 + 30.0;
struct One {
    sign: &'static str,
    name: &'static str,
    low: String,
}
pub struct Emoji {
    text: Text,
    all: Vec<One>,
    /// Name, and where it begins.
    groups: Vec<(&'static str, usize)>,
    last: Vec<usize>,
    /// What stands in the list now: a heading, or signs.
    rows: Vec<Row>,
    scroll: f32,
}
#[derive(Debug, PartialEq)]
enum Row {
    Head(&'static str, u8),
    Signs(Vec<usize>),
}
impl Row {
    fn high(&self) -> f32 {
        if matches!(self, Row::Head(..)) {
            32.0
        } else {
            CELL
        }
    }
}
impl Emoji {
    pub fn new() -> Emoji {
        let (mut all, mut groups) = (vec![], vec![]);
        for l in ALL.lines() {
            if let Some(n) = l.strip_prefix('#') {
                groups.push((n, all.len()));
                continue;
            }
            let mut p = l.split('\t');
            let (Some(sign), Some(name)) = (p.next(), p.next()) else {
                continue;
            };
            let low = find::fold(&format!("{name} {}", p.next().unwrap_or("")));
            all.push(One { sign, name, low })
        }
        let old = bits::load(FILE).unwrap_or_default();
        let last = old
            .lines()
            .filter_map(|s| all.iter().position(|o| o.sign == s))
            .collect();
        let mut e = Emoji {
            text: Text::empty(40),
            all,
            groups,
            last,
            rows: vec![],
            scroll: 0.0,
        };
        e.look();
        e
    }
    fn look(&mut self) {
        self.scroll = 0.0;
        self.rows.clear();
        let mut put = |name, n, v: Vec<usize>| {
            if !v.is_empty() {
                self.rows.push(Row::Head(name, n));
                self.rows
                    .extend(v.chunks(COLS).map(|c| Row::Signs(c.into())))
            }
        };
        let q = Query::new(&self.text.s);
        if q.len() == 0 {
            put(
                "Last ones",
                0,
                self.last.iter().take(COLS * 2).copied().collect(),
            );
            for (i, (n, from)) in self.groups.iter().enumerate() {
                let to = self.groups.get(i + 1).map_or(self.all.len(), |g| g.1);
                put(n, i as u8 + 1, (*from..to).collect())
            }
            return;
        }
        let mut v: Vec<(i32, usize)> = self
            .all
            .iter()
            .enumerate()
            .map(|(i, o)| (-find::score(&o.low, &q), i))
            .filter(|x| x.0 < 0)
            .collect();
        v.sort();
        put("Found", 0, v.into_iter().map(|x| x.1).collect())
    }
    fn most(&self) -> f32 {
        (self.rows.iter().map(Row::high).sum::<f32>() + 8.0 - SEEN).max(0.0)
    }
    /// Row and column of a sign. The last ones stand in the list twice: `n` counts every place.
    fn places(&self) -> Vec<(usize, usize, usize)> {
        let mut v = vec![];
        for (r, w) in self.rows.iter().enumerate() {
            if let Row::Signs(s) = w {
                v.extend(s.iter().enumerate().map(|(c, i)| (r, c, *i)))
            }
        }
        v
    }
    fn take(&mut self, n: usize) -> Vec<Want> {
        let Some(&(_, _, i)) = self.places().get(n) else {
            return vec![];
        };
        self.last.retain(|x| *x != i);
        self.last.insert(0, i);
        self.last.truncate(COLS * 2);
        let l: Vec<&str> = self.last.iter().map(|i| self.all[*i].sign).collect();
        let _ = bits::save(FILE, &l.join("\n"));
        vec![Want::Type(self.all[i].sign.into())]
    }
    fn field(r: Rect) -> Rect {
        Rect::new(r.x + 56.0, r.y, r.w - 76.0, TOP)
    }
}
impl Sheet for Emoji {
    fn name(&self) -> String {
        "Emoji".into()
    }
    fn place(&self, w: f32, h: f32) -> Rect {
        let t = TOP + SEEN + 74.0;
        Rect::new(((w - WIDE) / 2.0).round(), ((h - t) / 2.0).round(), WIDE, t)
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Search)
    }
    fn wake(&self) -> Option<Instant> {
        Some(self.text.blink())
    }
    fn char(&mut self, c: char) {
        self.text.put(&c.to_string());
        self.look()
    }
    fn wheel(&mut self, n: f32) {
        self.scroll = (self.scroll + n).clamp(0.0, self.most())
    }
    fn back(&mut self) -> bool {
        let was = !self.text.s.is_empty();
        self.text = Text::empty(40);
        self.look();
        was
    }
    fn press(&mut self, g: &Gfx, hit: Option<&Item>, x: f32, _: f32) {
        if hit.is_some_and(|i| i.act == Act::Search) {
            self.text.press(g, hit.unwrap().r, 17.0, 300, x)
        }
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        match a {
            Act::Do(0, n) => self.take(*n),
            Act::Do(_, g) => {
                self.text = Text::empty(40);
                self.look();
                let at = self
                    .rows
                    .iter()
                    .position(|r| matches!(r, Row::Head(_, n) if *n as usize == *g));
                let y: f32 = self.rows[..at.unwrap_or(0)].iter().map(Row::high).sum();
                self.scroll = y.min(self.most());
                vec![]
            }
            _ => vec![],
        }
    }
    fn key(&mut self, k: VIRTUAL_KEY, extra: bool, at: Option<&Act>) -> Option<Vec<Want>> {
        let v = self.places();
        let now = match at {
            Some(Act::Do(0, n)) => Some(*n).filter(|n| *n < v.len()),
            _ => None,
        };
        let group = matches!(at, Some(Act::Do(1, _)));
        let to = match (k, now) {
            (VK_DOWN, None) if !group => 0,
            (VK_LEFT, Some(n)) => n.saturating_sub(1),
            (VK_RIGHT, Some(n)) => (n + 1).min(v.len() - 1),
            (VK_UP | VK_DOWN, Some(n)) => {
                let (r, c, _) = v[n];
                let other = |x: &(usize, usize, usize)| if k == VK_UP { x.0 < r } else { x.0 > r };
                let row = if k == VK_UP {
                    v.iter().rfind(|x| other(x))
                } else {
                    v.iter().find(|x| other(x))
                };
                let Some(row) = row.map(|x| x.0) else {
                    return Some(if k == VK_UP {
                        vec![Want::Focus(Act::Search)]
                    } else {
                        vec![]
                    });
                };
                v.iter().rposition(|x| x.0 == row && x.1 <= c).unwrap_or(n)
            }
            (VK_RETURN | VK_SPACE, Some(_)) | (VK_TAB, _) => return None,
            (VK_RETURN, None) if !group && !self.text.s.is_empty() => return Some(self.take(0)),
            (VK_RETURN | VK_SPACE, None) => return if group { None } else { Some(vec![]) },
            _ => {
                let old = self.text.s.clone();
                let mine = self.text.key(k, extra);
                if self.text.s != old {
                    self.look()
                }
                return mine.then(|| vec![Want::Focus(Act::Search)]);
            }
        };
        let (r, ..) = *v.get(to)?;
        let y: f32 = self.rows[..r].iter().map(Row::high).sum();
        // The first row shows its heading too.
        self.scroll = self
            .scroll
            .clamp((y + CELL + 8.0 - SEEN).max(0.0), (y - 32.0).max(0.0))
            .min(self.most());
        Some(vec![Want::Focus(Act::Do(0, to))])
    }
    fn paint(&mut self, p: &mut Page, r: Rect, _: &Kit) {
        let g = p.g;
        g.icon("M10 2.8a7.2 7.2 0 1 0 0 14.4a7.2 7.2 0 1 0 0-14.4zM7.4 8v.4M12.6 8v.4M6.8 12a4 4 0 0 0 6.4 0", r.x + 32.0, r.y + 30.0, 21.0, 1.5, (SOFT, 1.0), false);
        let f = Self::field(r);
        p.item(Act::Search, f, "Search emoji", Kind::Text);
        if self.text.s.is_empty() {
            g.text(
                "Search emoji and special letters",
                f,
                17.0,
                300,
                Align::Left,
                (0x8B9290, 1.0),
            )
        }
        self.text.paint(g, f, 17.0, 300, true, GREEN);
        let v = Rect::new(r.x, r.y + TOP, r.w, SEEN);
        let (mut y, mut n) = (v.y - self.scroll, 0);
        let mut said = "";
        p.clip = Some(v);
        g.clip(v, || {
            for w in &self.rows {
                let seen = y + w.high() > v.y && y < v.y + v.h;
                match w {
                    Row::Head(t, _) if seen => g.text(
                        t,
                        Rect::new(r.x + 22.0, y + 8.0, 300.0, 20.0),
                        13.0,
                        500,
                        Align::Left,
                        (REST, 1.0),
                    ),
                    Row::Signs(s) => {
                        for (c, i) in s.iter().enumerate().filter(|_| seen) {
                            let o = &self.all[*i];
                            let b = Rect::new(r.x + 14.0 + c as f32 * CELL, y, CELL, CELL);
                            let a = Act::Do(0, n + c);
                            if p.hover.as_ref() == Some(&a) {
                                said = o.name
                            }
                            let l = p.item(a, b, o.name, Kind::Button);
                            p.light(b, 12.0, l);
                            let wide = g.width(o.sign, 23.0, 400);
                            g.lines(
                                o.sign,
                                Rect::new(b.x + (CELL - wide) / 2.0, b.y + 5.0, 60.0, 34.0),
                                23.0,
                                32.0,
                                (INK, 1.0),
                            )
                        }
                        n += s.len()
                    }
                    _ => {}
                }
                y += w.high()
            }
        });
        p.clip = None;
        g.fade_ends(
            Rect::new(v.x + 1.0, v.y, v.w - 2.0, v.h),
            self.scroll > 2.0,
            self.scroll < self.most() - 2.0,
            PANEL,
        );
        if self.rows.is_empty() {
            g.text(
                "Nothing with this name. Try another English word.",
                Rect::new(r.x + 22.0, v.y + 10.0, r.w - 40.0, 24.0),
                13.5,
                400,
                Align::Left,
                (DIM, 1.0),
            )
        }
        let foot = v.y + v.h;
        g.fill(Rect::new(r.x + 1.0, foot, r.w - 2.0, 1.0), (WHITE, 0.08));
        g.text(
            said,
            Rect::new(r.x + 22.0, foot + 5.0, r.w - 40.0, 20.0),
            12.5,
            400,
            Align::Left,
            (DIM, 1.0),
        );
        let w = (r.w - 28.0) / self.groups.len() as f32;
        for (i, (name, from)) in self.groups.iter().enumerate() {
            let b = Rect::new(r.x + 14.0 + i as f32 * w, foot + 28.0, w, 38.0);
            let l = p.item(Act::Do(1, i + 1), b, name, Kind::Button);
            p.light(b, 10.0, l);
            let sign = self.all[*from].sign;
            let wide = g.width(sign, 17.0, 400);
            g.lines(
                sign,
                Rect::new(b.x + (w - wide) / 2.0, b.y + 6.0, 60.0, 28.0),
                17.0,
                24.0,
                (mix(DIM, WHITE, l), 1.0),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_and_move() {
        let mut e = Emoji::new();
        assert!(e.all.len() > 1000 && e.groups.len() == 9);
        for c in "birthday".chars() {
            e.char(c)
        }
        assert!(e.places().iter().any(|p| e.all[p.2].sign == "🎂"));
        let Some(w) = e.key(VK_DOWN, false, Some(&Act::Search)) else {
            panic!()
        };
        assert!(matches!(w[..], [Want::Focus(Act::Do(0, 0))]));
        assert!(e.back() && !e.back());
        // Down and up again in a long list, and never past its ends.
        let mut at = 0;
        for _ in 0..500 {
            if let Some([Want::Focus(Act::Do(0, n))]) =
                e.key(VK_DOWN, false, Some(&Act::Do(0, at))).as_deref()
            {
                at = *n
            }
        }
        assert!(at > 1300 && e.scroll == e.most());
        let up = e.key(VK_UP, false, Some(&Act::Do(0, 0)));
        assert!(matches!(up.as_deref(), Some([Want::Focus(Act::Search)])));
        for c in "zzzz".chars() {
            e.char(c)
        }
        assert!(e.rows.is_empty() && e.key(VK_RETURN, false, None).unwrap().is_empty())
    }
}
