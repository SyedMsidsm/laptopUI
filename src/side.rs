//! What stands on the main screen: the clock with the weather, the games you play most, and the live cards.
use crate::{
    cards::{self, Paint, Reel, Thing},
    desk,
    games::Games,
    gfx::*,
    live::{CODE, Live, NASA, PRESS},
    sky,
    ui::*,
    weather,
};
use std::{
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

const WIDE: f32 = 380.0;
/// From the edge of a card to what is in it.
const IN: f32 = 24.0;
const GAP: f32 = 12.0;
const ROW: f32 = 88.0 / 3.0;
/// Room for the shadow around a card, on the screen.
const AIR: f32 = 36.0;
/// All sizes here are those of the drawing. On the screen the cards are this much smaller.
pub const SMALL: f32 = 0.75;
/// From the edges of the screen to the cards.
pub const EDGE: f32 = 24.0;
/// What stays free below the last card.
pub const FOOT: f32 = 20.0;
const MOON: &str = "M16.4 12.4A7 7 0 1 1 8 3.4a5.6 5.6 0 0 0 8.4 9z";

/// What the cards show.
pub struct Facts<'a> {
    pub now: Option<weather::Now>,
    /// You chose a city.
    pub city: bool,
    /// The minutes of focus time that are left, and which part of it.
    pub focus: Option<(f32, u64)>,
    pub games: &'a Games,
    pub live: &'a Live,
    /// Which of the live cards you want to see.
    pub cards: [bool; 3],
    pub hover: Option<Act>,
    /// The game that is starting.
    pub starts: Option<usize>,
}
/// What a picture was drawn from. Each card fills in only what it shows.
#[derive(PartialEq, Default)]
struct Key {
    at: (Rect, f32, f32),
    minute: i64,
    now: Option<weather::Now>,
    city: bool,
    focus: Option<u64>,
    turn: u32,
    hover: Option<Act>,
    starts: Option<usize>,
    /// How far its list is turned, in pixels.
    roll: i32,
}
/// A card as a picture with the shadow around it, where it stands, and what you can use on it.
struct Part {
    pic: ID2D1Bitmap1,
    r: Rect,
    key: Key,
    items: Vec<Item>,
    /// The list that the wheel turns.
    reel: Option<Reel>,
}
/// The clock and the games are one picture. The others follow in the order of the live cards.
#[derive(Default)]
pub struct Side {
    parts: [Option<Part>; 4],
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
pub fn hour(at: i64, ahead: i64) -> String {
    let m = (at + ahead).rem_euclid(86400) / 60;
    format!("{:02}:{:02}", m / 60, m % 60)
}
/// A day since 1970, as three letters. The first one was a Thursday.
pub fn short(day: i64) -> &'static str {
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
    /// Draws each card into a picture, only when something on it changed.
    pub fn face(&mut self, g: &Rc<Gfx>, scale: f32, (w, h): (f32, f32), f: &Facts) {
        let (now, ahead) = clocks();
        let minute = (now + ahead) / 60;
        let live = |i: usize| match f.hover {
            Some(Act::Live(h)) if h.card() == i => Some(h),
            _ => None,
        };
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
        let second = 136.0 / 3.0 + if rows > 0 { rows as f32 * ROW } else { 22.0 };
        let all = first + GAP + second;
        let light = sky::light();
        let mut new = false;

        let key = Key {
            minute,
            now: f.now,
            city: f.city,
            focus: f.focus.map(|x| x.1),
            turn: f.games.turn,
            hover: f.hover.clone().filter(|h| !matches!(h, Act::Live(_))),
            starts: f.starts,
            ..Default::default()
        };
        let at = (Rect::new(w - EDGE - WIDE * SMALL, EDGE, WIDE * SMALL, all * SMALL), SMALL);
        new |= self.part(0, g, scale, Some(at), key, |_, items| {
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
                let line = Rect::new(IN, y + 12.0, WIDE - 2.0 * IN, 18.0);
                g.text("Games", line, 15.0, 400, Align::Left, (INK, 1.0));
                g.text("Hours played", line, 14.0, 400, Align::Right, (DIM, 1.0));
                if rows == 0 {
                    let r = Rect::new(IN, y + 36.0, line.w, 20.0);
                    let t = "No games yet. Play one and it shows up here.";
                    g.text(t, r, 14.0, 400, Align::Left, (DIM, 1.0))
                }
                for (i, (game, pic)) in f.games.list.iter().enumerate() {
                    let r = Rect::new(12.0, y + 112.0 / 3.0 + ROW * i as f32, WIDE - 24.0, ROW);
                    let on = f.hover == Some(Act::Play(i));
                    if on {
                        g.pill(r, 9.0, (WHITE, 0.075))
                    }
                    let mid = |x, w| Rect::new(x, r.y, w, ROW);
                    let at = Rect::new(IN, r.y + 4.0, 64.0 / 3.0, 64.0 / 3.0);
                    match pic {
                        Some(p) => g.through_pill(at, 5.0, || {
                            let (b, a) = if on { (&p.full, 1.0) } else { (&p.grey, 0.86) };
                            g.picture(b, at, a)
                        }),
                        None => {
                            g.pill(at, 5.0, (WHITE, 0.12));
                            let t: String = game.name.chars().take(1).collect();
                            g.text(&t.to_uppercase(), at, 12.0, 500, Align::Center, (SOFT, 1.0))
                        }
                    }
                    let end = match (f.starts == Some(i), on, game.here) {
                        (true, _, true) => "Starting".into(),
                        (true, _, false) => "Opening".into(),
                        (_, true, true) => "Play".into(),
                        (_, true, false) => "Open in Steam".into(),
                        _ => game.hours(),
                    };
                    let size = if on || f.starts == Some(i) { 13.0 } else { 14.0 };
                    let wide = g.width(&end, size, 400);
                    g.text(&end, mid(right - 120.0, 120.0), size, 400, Align::Right, (INK, 1.0));
                    let x = IN + 31.0;
                    let name = mid(x, right - wide - 12.0 - x);
                    g.text(&game.name, name, 14.0, 400, Align::Left, (INK, 1.0));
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
                None
        });

        let places = cards::places((w, h), EDGE + all * SMALL, f.cards);
        for (i, at) in places.into_iter().enumerate() {
            let k = scale * at.map_or(1.0, |a| a.1);
            let hover = live(i);
            let key = Key {
                minute,
                turn: f.live.turn,
                hover: hover.map(Act::Live),
                roll: if i == NASA { 0 } else { (f.live.roll(i) * k).round() as i32 },
                ..Default::default()
            };
            new |= self.part(i + 1, g, scale, at, key, |k, items| {
                let mut p = Paint { g, k, light, live: f.live, hover, now, ahead, items };
                match i {
                    CODE => Some(p.code()),
                    PRESS => Some(p.press(at.map_or(0.0, |a| a.0.h))),
                    _ => {
                        p.nasa();
                        None
                    }
                }
            })
        }
        if new {
            let all = self.parts.iter().flatten();
            self.items = Some(all.flat_map(|p| p.items.clone()).collect())
        }
    }
    /// One card. `at`: where, and how many units of the screen one unit of its drawing is. True: it is new, or gone.
    fn part(
        &mut self,
        i: usize,
        g: &Gfx,
        scale: f32,
        at: Option<(Rect, f32)>,
        key: Key,
        draw: impl FnOnce(f32, &mut Vec<Thing>) -> Option<Reel>,
    ) -> bool {
        let Some((r, small)) = at else { return self.parts[i].take().is_some() };
        let key = Key { at: (r, small, scale), ..key };
        if self.parts[i].as_ref().is_some_and(|p| p.key == key) {
            return false;
        }
        // On whole pixels, so that the letters stay sharp.
        let snap = |v: f32| (v * scale).round() / scale;
        let air = snap(AIR);
        let to = (snap(r.x), snap(r.y));
        let size = |v: f32| ((v + 2.0 * air) * scale).ceil();
        let (pw, ph) = (size(r.w), size(r.h));
        let k = scale * small;
        let (mut items, mut reel) = (vec![], None);
        let pic = g.keep(pw as u32, ph as u32, || {
            g.at(k, air * scale, air * scale, || reel = draw(k, &mut items))
        });
        let Some(pic) = pic else { return false };
        let there = |r: Rect| Rect::new(to.0 + r.x * small, to.1 + r.y * small, r.w * small, r.h * small);
        let items = items.into_iter().map(|(act, r, name)| Item { act, r: there(r), name, kind: Kind::Button });
        self.parts[i] = Some(Part {
            pic,
            r: Rect::new(to.0 - air, to.1 - air, pw / scale, ph / scale),
            key,
            items: items.collect(),
            reel: reel.map(|(r, over)| (there(r), over)),
        });
        true
    }
    /// The card with a list under this point, and how much of the list does not fit.
    pub fn reel(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        [CODE, PRESS].into_iter().find_map(|i| {
            let p = self.parts[i + 1].as_ref()?;
            p.key.at.0.has(x, y).then(|| self.over(i)).flatten()
        })
    }
    /// The same for a card you know.
    pub fn over(&self, card: usize) -> Option<(usize, f32)> {
        Some((card, self.parts[card + 1].as_ref()?.reel?.1))
    }
    /// `t`: seconds for what moves on the cards. None: everything stands still.
    pub fn draw(&self, g: &Gfx, a: f32, t: Option<f32>) {
        for p in self.parts.iter().flatten() {
            g.picture(&p.pic, p.r, a)
        }
        if let (Some(t), Some(p)) = (t.filter(|_| a >= 1.0), &self.parts[CODE + 1]) {
            cards::gleam(g, p.key.at.0, t)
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
    /// By hand, with the real internet: the cards as pictures in the folder QUANTA_LOOK.
    #[test]
    #[ignore]
    fn looks_at_the_cards() {
        use crate::{live::Hit, pics};
        use std::time::{Duration, Instant};
        let to = std::path::PathBuf::from(std::env::var_os("QUANTA_LOOK").unwrap());
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let g = Gfx::new().unwrap();
        let (mut live, mut games) = (Live::new(0, 0), Games::new(0, 0));
        let shot = |name: &str, live: &Live, games: &Games, size: (f32, f32), now, hover: Option<Hit>, cards| {
            let mut s = Side::default();
            let hover = hover.map(Act::Live);
            let f = Facts { now, city: now.is_some(), focus: None, games, live, cards, hover, starts: None };
            let began = Instant::now();
            s.face(&g, 1.25, size, &f);
            let took = began.elapsed();
            assert!(s.items.is_some());
            s.items = None;
            s.face(&g, 1.25, size, &f);
            assert!(s.items.is_none(), "nothing changed, so nothing is drawn again");
            let b = g.keep((size.0 * 1.25) as u32, (size.1 * 1.25) as u32, || {
                g.at(1.25, 0.0, 0.0, || {
                    g.fill(Rect::new(0.0, 0.0, 1e4, 1e4), (SPACE, 1.0));
                    s.draw(&g, 1.0, Some(1.2))
                })
            });
            let (px, w, h) = g.pixels(&b.unwrap()).unwrap();
            let px = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            std::fs::write(to.join(format!("{name}.png")), pics::png(&pics::Img { w, h, px }).ok().unwrap()).unwrap();
            println!("{name} drawn in {took:?}, lists {:?} {:?}", s.over(CODE), s.over(PRESS));
            for i in s.parts.iter().flatten().flat_map(|p| &p.items) {
                assert!(i.r.x >= 0.0 && i.r.y >= 0.0 && i.r.x + i.r.w <= size.0 && i.r.y + i.r.h <= size.1);
                println!("{name} | {:?} | {}", i.act, i.name)
            }
        };
        let day = clocks().0.div_euclid(86400) * 86400;
        let list = |v: i64| (0..5).map(|i| (day + i * 86400 + v).to_string()).collect::<Vec<_>>().join(",");
        let t = format!(
            "{{\"utc_offset_seconds\":0,\"current\":{{\"temperature_2m\":9,\"weather_code\":1,\"is_day\":1}},\"daily\":{{\"time\":[{}],\"weather_code\":[3,61,0,2,1],\"temperature_2m_max\":[24,23,22,21,20],\"temperature_2m_min\":[9,8,7,6,5],\"sunrise\":[{}],\"sunset\":[{}]}}}}",
            list(0), list(4800), list(42000)
        );
        let sky = weather::read(&t);
        let all = [true; 3];
        shot("empty", &live, &games, (1536.0, 864.0), sky, None, all);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(30) {
            live.look(all);
            games.collect(&g);
            live.collect(&g);
            let seen = live.photos.first().is_some_and(|p| p.1.is_some());
            if seen && !live.repos.is_empty() && live.press.iter().all(|p| !p.is_empty()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50))
        }
        println!("all there after {:?}", began.elapsed());
        let big = (1536.0, 864.0);
        shot("full", &live, &games, big, sky, None, all);
        live.press(Hit::Tab(1));
        live.wheel(CODE, -2.0, 502.5);
        live.wheel(PRESS, -4.0, 700.0);
        live.glide(true);
        live.press(Hit::Rock);
        shot("down", &live, &games, big, sky, Some(Hit::Repo(5)), all);
        live.wheel(CODE, -99.0, 502.5);
        live.wheel(PRESS, -99.0, 9000.0);
        live.glide(true);
        shot("end", &live, &games, big, sky, Some(Hit::Page), all);
        live.press(Hit::Tab(2));
        live.press(Hit::Photo);
        shot("small", &live, &games, (1280.0, 720.0), sky, Some(Hit::Screen), all);
        shot("no-city", &live, &games, big, None, None, all);
        shot("news-only", &live, &games, big, sky, Some(Hit::Story(0)), [false, false, true])
    }
}
