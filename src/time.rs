//! Behind the time: what waits for you, do not disturb, focus time, and the month.
use crate::{
    desk::MONTHS,
    gfx::*,
    notify::{Ask, State},
    sheet::*,
    start::Kit,
    ui::*,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use windows::Win32::{Globalization::*, System::SystemInformation::*};

const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
const WIDE: f32 = 340.0;
const ROW: f32 = 66.0;
/// Everything but the list.
const REST_OF_IT: f32 = 455.0;
pub const MOON: &str = "M16 11.6A6.6 6.6 0 1 1 8.4 4a5.2 5.2 0 0 0 7.6 7.6z";

/// Days since 1 March of the year 0, so that February comes last.
fn day(y: i32, m: u32, d: u32) -> i32 {
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    y * 365 + y.div_euclid(4) - y.div_euclid(100)
        + y.div_euclid(400)
        + (m as i32 * 153 + 2) / 5
        + d as i32
        - 1
}
/// 0: Monday.
fn weekday(y: i32, m: u32, d: u32) -> u32 {
    (day(y, m, d) + 2).rem_euclid(7) as u32
}
fn long(y: i32, m: u32) -> u32 {
    let (a, b) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (day(a, b, 1) - day(y, m, 1)) as u32
}
/// The day your weeks begin with, 0: Monday.
fn begins() -> u32 {
    let mut b = [0u16; 4];
    unsafe {
        GetLocaleInfoEx(
            windows::core::PCWSTR::null(),
            LOCALE_IFIRSTDAYOFWEEK,
            Some(&mut b),
        )
    };
    (b[0] as u32).wrapping_sub('0' as u32).min(6)
}
/// How long ago, in few words.
fn ago(at: i64) -> String {
    let f = unsafe { GetSystemTimeAsFileTime() };
    let now = (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64;
    match (now - at) / 10_000_000 / 60 {
        ..1 => "now".into(),
        m @ 1..60 => format!("{m} min"),
        m @ 60..1440 => format!("{} h", m / 60),
        m => format!("{} d", m / 1440),
    }
}

pub struct Times {
    state: Arc<Mutex<State>>,
    /// Months away from this one.
    off: i32,
    scroll: f32,
    turn: Instant,
}
/// The lists for Act::Do: 1 remove, 2 open, 3 focus minutes, 4 the rest.
const DROP: u8 = 1;
const OPEN: u8 = 2;
const MINUTES: u8 = 3;
const REST_: u8 = 4;
impl Times {
    pub fn new(state: Arc<Mutex<State>>) -> Times {
        Times {
            state,
            off: 0,
            scroll: 0.0,
            turn: Instant::now(),
        }
    }
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// How high the list is, and how high it may be.
    fn list(&self, h: f32) -> (f32, f32) {
        let s = self.state();
        let all = if s.off {
            86.0
        } else {
            (s.list.len() as f32 * ROW).max(40.0)
        };
        (all, h - 24.0 - REST_OF_IT)
    }
    fn month(&self) -> (i32, u32) {
        let t = unsafe { GetLocalTime() };
        let n = t.wYear as i32 * 12 + t.wMonth as i32 - 1 + self.off;
        (n.div_euclid(12), n.rem_euclid(12) as u32 + 1)
    }
}
impl Sheet for Times {
    fn name(&self) -> String {
        "Time and notifications".into()
    }
    fn place(&self, _: f32, h: f32) -> Rect {
        let (all, most) = self.list(h);
        let t = REST_OF_IT + all.min(most.max(40.0));
        Rect::new(74.0, h - 12.0 - t, WIDE, t)
    }
    fn from(&self, r: &Rect) -> f32 {
        r.y + r.h - 30.0
    }
    fn wheel(&mut self, n: f32) {
        self.scroll += n
    }
    fn wake(&self) -> Option<Instant> {
        // The minutes that are left.
        Some(self.turn + Duration::from_secs(5))
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        let Act::Do(k, i) = *a else { return vec![] };
        match k {
            DROP => vec![Want::Mail(Ask::Remove(i as u32))],
            OPEN => {
                let n = self.state().list.iter().find(|n| n.id == i as u32).cloned();
                n.map_or(vec![], |n| {
                    let p = PathBuf::from(format!("shell:AppsFolder\\{}", n.key));
                    vec![Want::Mail(Ask::Remove(n.id)), Want::Open(p)]
                })
            }
            MINUTES => vec![Want::Mail(Ask::Focus(i as u64))],
            _ => match i {
                0 => {
                    let on = self.state().quiet == Some(true);
                    vec![Want::Mail(Ask::Quiet(!on))]
                }
                1 => vec![Want::Mail(Ask::Clear)],
                2 => vec![Want::Open("ms-settings:notifications".into())],
                3 => vec![Want::Open("ms-settings:dateandtime".into())],
                n => {
                    self.off = if n == 6 {
                        0
                    } else {
                        self.off + n as i32 * 2 - 9
                    };
                    vec![]
                }
            },
        }
    }
    fn paint(&mut self, p: &mut Page, r: Rect, kit: &Kit) {
        self.turn = Instant::now();
        let g = p.g;
        let s = self.state().clone();
        let (x, w) = (r.x + 20.0, r.w - 40.0);
        let line = |y: f32| g.fill(Rect::new(x, y, w, 1.0), (WHITE, 0.12));
        let left = |t: &str, y: f32, h: f32, size, weight, c| {
            g.text(
                t,
                Rect::new(x, y, w, h),
                size,
                weight,
                Align::Left,
                (c, 1.0),
            )
        };
        let mut y = r.y + 14.0;
        let set = Rect::new(x - 6.0, y - 3.0, 200.0, 28.0);
        let l = p.item(Act::Do(REST_, 3), set, &crate::desk::today(), Kind::Button);
        p.light(set, 9.0, l);
        left(&crate::desk::today(), y, 22.0, 15.0, 500, INK);
        y += 32.0;
        // Do not disturb, and focus time
        g.icon(MOON, x + 9.0, y + 13.0, 18.0, 1.5, (SOFT, 1.0), false);
        let row = Rect::new(x + 28.0, y, 180.0, 26.0);
        g.text("Do not disturb", row, 13.5, 400, Align::Left, (INK, 1.0));
        if let Some(q) = s.quiet {
            p.switch(
                Act::Do(REST_, 0),
                x + w - 44.0,
                y,
                "Do not disturb",
                q,
                GREEN,
            )
        }
        y += 38.0;
        g.ring(x + 9.0, y + 14.0, 7.0, 1.5, (SOFT, 1.0));
        g.icon(
            "M10 6.4v3.9l2.4 1.6",
            x + 9.0,
            y + 14.0,
            18.0,
            1.5,
            (SOFT, 1.0),
            false,
        );
        let row = Rect::new(x + 28.0, y, 180.0, 28.0);
        if let Some((part, min)) = s.left() {
            g.arc(x + 9.0, y + 14.0, 7.0, part, 1.8, (GREEN, 1.0));
            g.text(
                &format!("{min} min left"),
                row,
                13.5,
                400,
                Align::Left,
                (INK, 1.0),
            );
            p.button(
                Act::Do(MINUTES, 0),
                Rect::new(x + w - 62.0, y, 62.0, 28.0),
                "Stop",
                false,
            )
        } else {
            g.text("Focus time", row, 13.5, 400, Align::Left, (INK, 1.0));
            for (i, m) in [15, 25, 45].into_iter().enumerate() {
                let b = Rect::new(x + w - 134.0 + i as f32 * 46.0, y, 42.0, 28.0);
                let l = p.item(
                    Act::Do(MINUTES, m),
                    b,
                    &format!("Focus for {m} minutes"),
                    Kind::Button,
                );
                g.pill(b, 9.0, (mix(0x262B2D, 0x353B3D, l), 1.0));
                g.text(&m.to_string(), b, 13.0, 400, Align::Center, (INK, 1.0))
            }
        }
        y += 40.0;
        line(y);
        y += 10.0;
        // What waits
        left("Notifications", y, 24.0, 13.5, 500, INK);
        if !s.list.is_empty() {
            let b = Rect::new(x + w - 66.0, y, 72.0, 24.0);
            crate::tasks::word(p, Act::Do(REST_, 1), b, "Clear all", 0.0, 0.1)
        }
        y += 28.0;
        let area = Rect::new(r.x, y, r.w, r.y + r.h - 292.0 - y);
        self.scroll = self.scroll.min(s.list.len() as f32 * ROW - area.h).max(0.0);
        if s.off {
            left("They are switched off in Windows.", y, 22.0, 13.0, 400, DIM);
            let b = Rect::new(x, y + 32.0, 180.0, 32.0);
            p.button(Act::Do(REST_, 2), b, "Open Windows' page", false)
        } else if !s.may {
            left(
                "Windows does not let Quanta read them.",
                y,
                22.0,
                13.0,
                400,
                DIM,
            )
        } else if s.list.is_empty() {
            left("Nothing new", y, 22.0, 13.0, 400, DIM)
        } else {
            p.clip = Some(area);
            g.clip(area, || {
                for (i, n) in s.list.iter().enumerate() {
                    let b = Rect::new(
                        x - 8.0,
                        y + i as f32 * ROW - self.scroll,
                        w + 16.0,
                        ROW - 4.0,
                    );
                    if b.y + b.h < area.y || b.y > area.y + area.h {
                        continue;
                    }
                    card(
                        p,
                        kit,
                        b,
                        n,
                        Act::Do(OPEN, n.id as usize),
                        Act::Do(DROP, n.id as usize),
                    )
                }
            });
            p.clip = None
        }
        // The month
        y = r.y + r.h - 284.0;
        line(y);
        y += 10.0;
        let (year, month) = self.month();
        let t = unsafe { GetLocalTime() };
        let name = format!("{} {year}", MONTHS[month as usize - 1]);
        let b = Rect::new(x - 6.0, y, 160.0, 28.0);
        let l = p.item(
            Act::Do(REST_, 6),
            b,
            &format!("{name}, back to today"),
            Kind::Button,
        );
        p.light(b, 9.0, l * (self.off != 0) as u8 as f32);
        left(&name, y, 28.0, 14.0, 500, INK);
        for (n, name, d, at) in [
            (4, "Month before", "M12.2 5L7.2 10l5 5", 54.0),
            (5, "Next month", "M7.8 5l5 5-5 5", 22.0),
        ] {
            let b = Rect::new(x + w - at - 6.0, y, 28.0, 28.0);
            let l = p.item(Act::Do(REST_, n), b, name, Kind::Button);
            p.light(b, 9.0, l);
            let (a, c) = b.mid();
            g.icon(d, a, c, 17.0, 1.6, (mix(SOFT, WHITE, l), 1.0), false)
        }
        y += 34.0;
        let (cell, first) = (w / 7.0, begins());
        for i in 0..7 {
            let c = Rect::new(x + i as f32 * cell, y, cell, 20.0);
            let d = DAYS[(first as usize + i) % 7];
            g.text(d, c, 11.5, 400, Align::Center, (REST, 1.0))
        }
        y += 24.0;
        let lead = (weekday(year, month, 1) + 7 - first) % 7;
        for d in 1..=long(year, month) {
            let i = lead + d - 1;
            let c = Rect::new(
                x + (i % 7) as f32 * cell,
                y + (i / 7) as f32 * 33.0,
                cell,
                30.0,
            );
            let now = self.off == 0 && d == t.wDay as u32;
            let free = (first + i % 7) % 7 > 4;
            let ink = if now {
                WHITE
            } else if free {
                REST
            } else {
                SOFT
            };
            g.text(
                &d.to_string(),
                c,
                13.0,
                if now { 600 } else { 400 },
                Align::Center,
                (ink, 1.0),
            );
            if now {
                g.dot(c.x + cell / 2.0, c.y + 28.0, 2.6, (GREEN, 1.0))
            }
        }
    }
}
/// One notification: the app's picture, who and what, how long ago, and an X.
pub fn card(p: &mut Page, kit: &Kit, b: Rect, n: &crate::notify::New, open: Act, drop: Act) {
    let g = p.g;
    let says = format!("{}: {}. {}", n.app, n.title, n.text.replace('\n', " "));
    let l = p.item(open, b, &says, Kind::Button);
    p.light(b, 11.0, 0.5 + l);
    let i = Rect::new(b.x + 10.0, b.y + 10.0, 22.0, 22.0);
    if n.key.is_empty() {
        g.ring(i.x + 11.0, i.y + 11.0, 8.0, 2.4, (INK, 1.0));
        g.dot(i.x + 17.0, i.y + 17.0, 3.0, (GREEN, 1.0))
    } else if crate::start::own(&n.key) {
        let (x, y) = i.mid();
        crate::start::own_icon(g, &n.key, x, y, i.w, INK, GREEN)
    } else {
        // Quanta's own cards show a drive or a file.
        let file = n.id == 0 && n.key.contains(":\\");
        let from = if file {
            n.key.clone()
        } else {
            format!("shell:AppsFolder\\{}", n.key)
        };
        kit.shelf.draw(g, &from, &n.app, i, l)
    }
    let (x, w) = (b.x + 42.0, b.w - 42.0 - 34.0);
    let t = if n.at == 0 { String::new() } else { ago(n.at) };
    let tw = g.width(&t, 11.5, 400) + 6.0;
    let title = if n.title.is_empty() { &n.app } else { &n.title };
    g.text(
        title,
        Rect::new(x, b.y + 7.0, w - tw, 20.0),
        13.0,
        500,
        Align::Left,
        (INK, 1.0),
    );
    let at = Rect::new(x + w - tw, b.y + 7.0, tw, 20.0);
    g.text(&t, at, 11.5, 400, Align::Right, (REST, 1.0));
    g.clip(Rect::new(x, b.y + 27.0, w + 20.0, b.h - 30.0), || {
        g.lines(
            &n.text,
            Rect::new(x, b.y + 27.0, w + 20.0, 60.0),
            12.0,
            15.5,
            (DIM, 1.0),
        )
    });
    let c = Rect::new(b.x + b.w - 30.0, b.y + 4.0, 26.0, 26.0);
    let l = p.item(drop, c, &format!("Remove {title}"), Kind::Button);
    p.light(c, 8.0, l * 1.6);
    let (a, y) = c.mid();
    g.icon(
        "M5 5l10 10M15 5L5 15",
        a,
        y,
        13.0,
        1.8,
        (mix(REST, WHITE, l), 1.0),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn months() {
        assert_eq!(weekday(2026, 12, 26), 5);
        assert_eq!((weekday(2024, 2, 29), weekday(2027, 1, 1)), (3, 4));
        assert_eq!(
            (long(2024, 2), long(2026, 2), long(2100, 2), long(2026, 12)),
            (29, 28, 28, 31)
        );
    }
}
