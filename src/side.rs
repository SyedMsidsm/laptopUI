//! What stands on the right of the main screen: the clock with the weather, and the games you play most.
use crate::{desk, games::Games, gfx::*, sky, ui::*, weather};
use std::{
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

const WIDE: f32 = 380.0;
/// From the edge of a card to what is in it.
const IN: f32 = 24.0;
const GAP: f32 = 12.0;
const ROW: f32 = 48.0;
/// Room for the shadow around the cards.
const AIR: f32 = 48.0;
/// All sizes here are those of the drawing. On the screen the cards are this much smaller.
const SMALL: f32 = 0.75;
/// From the edges of the screen to the cards.
const EDGE: f32 = 24.0;
const MOON: &str = "M16.4 12.4A7 7 0 1 1 8 3.4a5.6 5.6 0 0 0 8.4 9z";

/// What the cards show.
pub struct Facts<'a> {
    pub now: Option<weather::Now>,
    /// You chose a city.
    pub city: bool,
    /// The minutes of focus time that are left, and which part of it.
    pub focus: Option<(f32, u64)>,
    pub games: &'a Games,
    pub hover: Option<Act>,
    /// The game that is starting.
    pub starts: Option<usize>,
}
#[derive(PartialEq)]
struct Key {
    minute: i64,
    now: Option<weather::Now>,
    city: bool,
    focus: Option<u64>,
    turn: u32,
    hover: Option<Act>,
    starts: Option<usize>,
}
#[derive(Default)]
pub struct Side {
    face: Option<(ID2D1Bitmap1, Rect, Key)>,
    /// New things to use, for the mouse and for screen readers.
    pub items: Option<Vec<Item>>,
}

/// Seconds since 1970, and how far your clock is ahead of the world's.
fn clocks() -> (i64, i64) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_secs() as i64);
    let (h, m, _) = sky::clock();
    let ours = (h as i64 * 60 + m as i64) * 60;
    // The nearest of the times that differ by whole days: no place is more than 14 hours ahead or 12 behind.
    let ahead = (ours - now / 60 * 60).rem_euclid(86400);
    (
        now,
        if ahead > 14 * 3600 {
            ahead - 86400
        } else {
            ahead
        },
    )
}
fn hour(at: i64, ahead: i64) -> String {
    let m = (at + ahead).rem_euclid(86400) / 60;
    format!("{:02}:{:02}", m / 60, m % 60)
}
/// A day since 1970, as three letters. The first one was a Thursday.
fn short(day: i64) -> &'static str {
    ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][day.rem_euclid(7) as usize]
}
/// A point of the way over the sky, from left to right.
fn arc(part: f32) -> (f32, f32) {
    (
        10.0 + 312.0 * part,
        78.0 - 66.0 * (std::f32::consts::PI * part).sin(),
    )
}

impl Side {
    /// Draws the cards into a picture, only when something changed.
    pub fn face(&mut self, g: &Rc<Gfx>, scale: f32, w: f32, f: &Facts) {
        let (now, ahead) = clocks();
        let key = Key {
            minute: (now + ahead) / 60,
            now: f.now,
            city: f.city,
            focus: f.focus.map(|x| x.1),
            turn: f.games.turn,
            hover: f.hover.clone(),
            starts: f.starts,
        };
        if self.face.as_ref().is_some_and(|x| x.2 == key) {
            return;
        }
        let way = f.now.and_then(|n| n.way(now));
        let today = (now + ahead).div_euclid(86400);
        let days: Vec<_> = f.now.map_or(vec![], |n| {
            let all = n.days.into_iter().flatten().filter(|d| d.day >= today);
            all.take(4).collect()
        });
        let arc_h = if way.is_some() { 124.0 } else { 0.0 };
        let days_h = if days.is_empty() { 0.0 } else { 109.0 };
        let hint = !f.city;
        let first = 128.0 + arc_h + days_h + if hint { 28.0 } else { 0.0 } + 18.0;
        let rows = f.games.list.len();
        let second = 52.0 + if rows > 0 { rows as f32 * ROW } else { 26.0 };
        let all = first + GAP + second;
        // On whole pixels, so that the letters stay sharp.
        let snap = |v: f32| (v * scale).round() / scale;
        let to = (
            snap(w - EDGE - (WIDE + AIR) * SMALL),
            snap(EDGE - AIR * SMALL),
        );
        let mut items = vec![];
        let (pw, ph) = (WIDE + 2.0 * AIR, all + 2.0 * AIR);
        let (pw, ph) = (pw * SMALL, ph * SMALL);
        let k = scale * SMALL;
        let size = ((pw * scale).ceil() as u32, (ph * scale).ceil() as u32);
        let light = sky::light();
        let b = g.keep(size.0, size.1, || {
            g.at(k, AIR * k, AIR * k, || {
                g.panel(Rect::new(0.0, 0.0, WIDE, first), 20.0, light);
                let right = WIDE - IN;
                g.text(
                    &hour(now, ahead),
                    Rect::new(IN - 4.0, 16.0, 260.0, 88.0),
                    80.0,
                    200,
                    Align::Left,
                    (INK, 1.0),
                );
                let line = Rect::new(IN, 106.0, WIDE - 2.0 * IN, 22.0);
                g.text(&desk::today(), line, 16.0, 400, Align::Left, (INK, 1.0));
                if let Some((part, min)) = f.focus {
                    let t = format!("Focus {min} min");
                    let x = right - g.width(&t, 15.0, 400) - 12.0;
                    g.ring(x, 117.0, 5.0, 1.8, (WHITE, 0.2));
                    g.arc(x, 117.0, 5.0, part, 1.8, (GREEN, 1.0));
                    g.text(&t, line, 15.0, 400, Align::Right, (SOFT, 1.0))
                }
                if let Some(n) = &f.now {
                    g.icon(n.icon(), right - 17.0, 47.0, 34.0, 1.1, (INK, 1.0), false);
                    g.text(
                        &format!("{}°", n.warm),
                        Rect::new(right - 80.0, 70.0, 80.0, 26.0),
                        20.0,
                        300,
                        Align::Right,
                        (INK, 1.0),
                    )
                }
                let mut y = 128.0;
                if hint {
                    let r = Rect::new(IN - 10.0, y + 4.0, WIDE - 2.0 * IN + 20.0, 30.0);
                    let on = f.hover == Some(Act::Gear);
                    if on {
                        g.pill(r, 10.0, (WHITE, 0.075))
                    }
                    let c = if on { WHITE } else { DIM };
                    let (t, r2) = (
                        "Choose your city to see the weather",
                        Rect::new(IN, r.y, r.w, r.h),
                    );
                    g.text(t, r2, 15.0, 400, Align::Left, (c, 1.0));
                    items.push((Act::Gear, r, t.to_string()));
                    y += 28.0
                }
                if let Some(way) = &way {
                    g.at(1.0, IN, y + 12.0, || {
                        g.fill(Rect::new(0.0, 77.5, 332.0, 1.0), (WHITE, 0.12));
                        for i in 0..37 {
                            let k = i as f32 / 36.0;
                            let (x, y) = arc(k);
                            g.dot(x, y, 1.0, (INK, if k < way.part { 0.85 } else { 0.26 }))
                        }
                        let (x, y) = arc(way.part);
                        g.dot(x, y, 14.0, (PANEL, 1.0));
                        if way.sun {
                            g.dot(x, y, 7.0, (GREEN, 1.0))
                        } else {
                            g.icon(MOON, x, y, 20.0, 1.0, (GREEN, 1.0), true)
                        }
                    });
                    let names = if way.sun {
                        ["Sunrise", "Sunset"]
                    } else {
                        ["Sunset", "Sunrise"]
                    };
                    let y = y + 104.0;
                    let (a, b) = (hour(way.from, ahead), hour(way.to, ahead));
                    let wide = |t: &str| g.width(t, 15.0, 400);
                    let put = |t: &str, x: f32, c: u32| {
                        g.text(
                            t,
                            Rect::new(x, y, 160.0, 20.0),
                            13.5,
                            400,
                            Align::Left,
                            (c, 1.0),
                        )
                    };
                    put(names[0], IN, DIM);
                    put(&a, IN + wide(names[0]) + 5.0, INK);
                    let x = right - wide(&b);
                    put(&b, x, INK);
                    put(names[1], x - wide(names[1]) - 5.0, DIM)
                }
                y += arc_h;
                if !days.is_empty() {
                    g.fill(Rect::new(IN, y + 16.0, WIDE - 2.0 * IN, 1.0), (WHITE, 0.08));
                    let one = (WIDE - 2.0 * IN) / 4.0;
                    for (i, d) in days.iter().enumerate() {
                        let x = IN + one * i as f32;
                        let name = if d.day == today {
                            "Today"
                        } else {
                            short(d.day)
                        };
                        let r = Rect::new(x, y + 31.0, one, 20.0);
                        g.text(name, r, 14.5, 400, Align::Center, (DIM, 1.0));
                        g.icon(
                            d.icon(),
                            x + one / 2.0,
                            y + 70.0,
                            24.0,
                            1.3,
                            (INK, 1.0),
                            false,
                        );
                        let (high, low) = (format!("{}°", d.high), format!("{}°", d.low));
                        let (a, b) = (g.width(&high, 15.0, 400), g.width(&low, 15.0, 400));
                        let x = x + (one - a - b - 5.0) / 2.0;
                        let r = |x, w| Rect::new(x, y + 89.0, w + 4.0, 20.0);
                        g.text(&high, r(x, a), 15.0, 400, Align::Left, (INK, 1.0));
                        g.text(&low, r(x + a + 5.0, b), 15.0, 400, Align::Left, (DIM, 1.0))
                    }
                }
                let y = first + GAP;
                g.panel(Rect::new(0.0, y, WIDE, second), 20.0, light);
                let line = Rect::new(IN, y + 14.0, WIDE - 2.0 * IN, 20.0);
                g.text("Games", line, 16.0, 400, Align::Left, (INK, 1.0));
                g.text("Hours played", line, 15.0, 400, Align::Right, (DIM, 1.0));
                if rows == 0 {
                    let r = Rect::new(IN, y + 42.0, line.w, 20.0);
                    let t = "No games yet. Play one and it shows up here.";
                    g.text(t, r, 15.0, 400, Align::Left, (DIM, 1.0))
                }
                for (i, (game, pic)) in f.games.list.iter().enumerate() {
                    let r = Rect::new(12.0, y + 40.0 + ROW * i as f32, WIDE - 24.0, ROW);
                    let on = f.hover == Some(Act::Play(i));
                    if on {
                        g.pill(r, 12.0, (WHITE, 0.075))
                    }
                    let mid = |x, w| Rect::new(x, r.y, w, ROW);
                    let place = (i + 1).to_string();
                    g.text(&place, mid(IN, 14.0), 15.0, 400, Align::Left, (DIM, 1.0));
                    let at = Rect::new(IN + 22.0, r.y + 11.0, 26.0, 26.0);
                    match pic {
                        Some(p) => g.through_pill(at, 6.0, || {
                            let (b, a) = if on { (&p.full, 1.0) } else { (&p.grey, 0.86) };
                            g.picture(b, at, a)
                        }),
                        None => {
                            g.pill(at, 6.0, (WHITE, 0.12));
                            let t: String = game.name.chars().take(1).collect();
                            g.text(&t.to_uppercase(), at, 13.0, 500, Align::Center, (SOFT, 1.0))
                        }
                    }
                    let end = match (f.starts == Some(i), on, game.here) {
                        (true, _, true) => "Starting".into(),
                        (true, _, false) => "Opening".into(),
                        (_, true, true) => "Play".into(),
                        (_, true, false) => "Open in Steam".into(),
                        _ => game.hours(),
                    };
                    let size = if on || f.starts == Some(i) {
                        13.5
                    } else {
                        15.0
                    };
                    let wide = g.width(&end, size, 400);
                    g.text(
                        &end,
                        mid(right - 120.0, 120.0),
                        size,
                        400,
                        Align::Right,
                        (INK, 1.0),
                    );
                    let x = IN + 60.0;
                    let name = mid(x, right - wide - 12.0 - x);
                    g.text(&game.name, name, 15.0, 400, Align::Left, (INK, 1.0));
                    let how = if game.here { "Play" } else { "Open in Steam:" };
                    let hours = match game.minutes {
                        ..60 => game.hours(),
                        _ => format!("{} hours", game.hours()),
                    };
                    items.push((
                        Act::Play(i),
                        r,
                        format!("{how} {}, {hours} played", game.name),
                    ))
                }
            })
        });
        let Some(b) = b else { return };
        let items = items.into_iter().map(|(act, r, name)| Item {
            act,
            r: Rect::new(
                to.0 + (AIR + r.x) * SMALL,
                to.1 + (AIR + r.y) * SMALL,
                r.w * SMALL,
                r.h * SMALL,
            ),
            name,
            kind: Kind::Button,
        });
        self.items = Some(items.collect());
        let to = Rect::new(to.0, to.1, size.0 as f32 / scale, size.1 as f32 / scale);
        self.face = Some((b, to, key))
    }
    pub fn draw(&self, g: &Gfx, a: f32) {
        if let Some((b, r, _)) = &self.face {
            g.picture(b, *r, a)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times() {
        // 28 December 2026 was a Monday, day 20815.
        assert_eq!(
            (short(20815), short(20816), short(0)),
            ("Mon", "Tue", "Thu")
        );
        assert_eq!(hour(1798440000, 0), "06:40");
        assert_eq!(hour(1798440000, 5 * 3600 + 1800), "12:10");
        assert_eq!(hour(1798440000, -7 * 3600), "23:40");
        let (now, ahead) = clocks();
        assert!(
            (-12 * 3600..=14 * 3600).contains(&ahead) && ahead % 900 == 0,
            "{ahead}"
        );
        let (h, m, _) = sky::clock();
        // The minute can change between the two.
        let both = [hour(now, ahead), hour(now + 60, ahead)];
        assert!(both.contains(&format!("{h:02}:{m:02}")));
        assert_eq!((arc(0.0).0, arc(1.0).0, arc(0.5).1), (10.0, 322.0, 12.0))
    }
}
