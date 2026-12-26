//! What a second screen shows (Win+P). Every change goes back after ten seconds, unless you say that you see something.
use crate::{
    gfx::*,
    sheet::{Sheet, Want},
    start::Kit,
    ui::*,
};
use std::time::{Duration, Instant};
use windows::Win32::{Devices::Display::*, Foundation::ERROR_SUCCESS};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    This,
    Same,
    Longer,
    Other,
}
use Way::*;
pub const WAYS: [(Way, &str); 4] = [
    (This, "Only this one"),
    (Same, "The same on both"),
    (Longer, "Longer desktop"),
    (Other, "Only the other"),
];
const BY: [(Way, DISPLAYCONFIG_TOPOLOGY_ID, SET_DISPLAY_CONFIG_FLAGS); 4] = [
    (This, DISPLAYCONFIG_TOPOLOGY_INTERNAL, SDC_TOPOLOGY_INTERNAL),
    (Same, DISPLAYCONFIG_TOPOLOGY_CLONE, SDC_TOPOLOGY_CLONE),
    (Longer, DISPLAYCONFIG_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTEND),
    (
        Other,
        DISPLAYCONFIG_TOPOLOGY_EXTERNAL,
        SDC_TOPOLOGY_EXTERNAL,
    ),
];
fn ask(
    what: QUERY_DISPLAY_CONFIG_FLAGS,
    id: Option<*mut DISPLAYCONFIG_TOPOLOGY_ID>,
) -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    unsafe {
        let (mut p, mut m) = (0, 0);
        if GetDisplayConfigBufferSizes(what, &mut p, &mut m) != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); p as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize];
        let ok = QueryDisplayConfig(
            what,
            &mut p,
            paths.as_mut_ptr(),
            &mut m,
            modes.as_mut_ptr(),
            id,
        ) == ERROR_SUCCESS;
        paths.truncate(p as usize);
        ok.then_some(paths)
    }
}
pub fn now() -> Option<Way> {
    let mut id = DISPLAYCONFIG_TOPOLOGY_ID::default();
    ask(QDC_DATABASE_CURRENT, Some(&mut id))?;
    BY.iter().find(|b| b.1 == id).map(|b| b.0)
}
/// How many screens are plugged in, also those that are off.
pub fn there() -> usize {
    let mut v: Vec<(u32, i32, u32)> = ask(QDC_ALL_PATHS, None)
        .unwrap_or_default()
        .iter()
        .map(|p| &p.targetInfo)
        .filter(|t| t.targetAvailable.as_bool())
        .map(|t| (t.adapterId.LowPart, t.adapterId.HighPart, t.id))
        .collect();
    v.sort();
    v.dedup();
    v.len()
}
/// Slow, a second or two. True: it worked.
pub fn set(w: Way) -> bool {
    let f = BY.iter().find(|b| b.0 == w).unwrap().2;
    unsafe { SetDisplayConfig(None, None, SDC_APPLY | f) == ERROR_SUCCESS.0 as i32 }
}
/// Kept in a file: Quanta starts again when the screens change.
const FILE: &str = "screens.txt";
const WAIT: u64 = 10;
pub fn change(to: Way) {
    let Some(old) = now().filter(|o| *o != to) else {
        return;
    };
    // Changed twice within the ten seconds: you can still go back to the first one.
    let first = waits().filter(|w| w.1 > Instant::now());
    let old = first.map_or(old, |w| w.0);
    let i = WAYS.iter().position(|w| w.0 == old).unwrap();
    let until = secs() + WAIT + 3;
    if crate::bits::save(FILE, &format!("{i} {until}")).is_err() {
        return;
    }
    std::thread::spawn(move || {
        if !set(to) {
            keep()
        }
    });
}
fn secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
/// The way it was, and until when you can say that it is good.
pub fn waits() -> Option<(Way, Instant)> {
    let t = crate::bits::load(FILE)?;
    let (i, until) = t.trim().split_once(' ')?;
    let left = until
        .parse::<u64>()
        .ok()?
        .saturating_sub(secs())
        .min(WAIT + 3);
    Some((
        WAYS.get(i.parse::<usize>().ok()?)?.0,
        Instant::now() + Duration::from_secs(left),
    ))
}
pub fn keep() {
    let _ = crate::bits::save(FILE, "");
}
pub fn undo(old: Way) {
    keep();
    std::thread::spawn(move || set(old));
}
/// Four pictures of two screens.
pub fn picture(p: &mut Page, i: usize, act: Act, r: Rect, on: bool) {
    let g = p.g;
    let l = p.item(
        act,
        r,
        &format!("{}{}", WAYS[i].1, if on { ", now" } else { "" }),
        Kind::Button,
    );
    p.light(r, 12.0, l);
    let (x, y) = (r.x + r.w / 2.0, r.y + 28.0);
    let one = |x: f32, lit: bool, wide: f32| {
        let b = Rect::new(x - wide / 2.0, y - 11.0, wide, 22.0);
        if lit {
            g.pill(b, 4.0, (mix(SOFT, WHITE, l), 1.0))
        }
        g.frame(b, 4.0, 1.4, (mix(REST, WHITE, l), 1.0))
    };
    match WAYS[i].0 {
        This => (one(x - 17.0, true, 30.0), one(x + 17.0, false, 30.0)),
        Same | Longer => (one(x - 17.0, true, 30.0), one(x + 17.0, true, 30.0)),
        Other => (one(x - 17.0, false, 30.0), one(x + 17.0, true, 30.0)),
    };
    if WAYS[i].0 == Longer {
        g.fill(
            Rect::new(x - 4.0, y - 2.0, 8.0, 4.0),
            (mix(SOFT, WHITE, l), 1.0),
        )
    }
    if on {
        g.dot(x, r.y + 50.0, 2.5, (GREEN, 1.0))
    }
    g.middle(
        WAYS[i].1,
        x,
        r.y + 56.0,
        r.w - 8.0,
        (12.0, 15.0),
        2,
        (mix(SOFT, WHITE, l), 1.0),
    );
}
pub struct Screens {
    now: Option<Way>,
    count: usize,
    /// The question after a change.
    ask: Option<(Way, Instant)>,
}
impl Screens {
    pub fn new() -> Screens {
        Screens {
            now: now(),
            count: there(),
            ask: waits(),
        }
    }
}
impl Sheet for Screens {
    fn name(&self) -> String {
        "Second screen".into()
    }
    fn place(&self, w: f32, h: f32) -> Rect {
        let t = if self.ask.is_some() { 132.0 } else { 196.0 };
        Rect::new(((w - 440.0) / 2.0).round(), (h * 0.3).round(), 440.0, t)
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Do(0, 0))
    }
    fn wake(&self) -> Option<Instant> {
        self.ask
            .map(|_| Instant::now() + Duration::from_millis(500))
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        match *a {
            Act::Do(0, 0) if self.ask.is_some() => {
                keep();
                vec![Want::Close]
            }
            Act::Do(0, 1) if self.ask.is_some() => {
                undo(self.ask.unwrap().0);
                vec![Want::Close]
            }
            Act::Do(0, i) => {
                change(WAYS[i.min(3)].0);
                vec![Want::Close, Want::Ask]
            }
            Act::Do(..) => vec![Want::Close, Want::Cast],
            _ => vec![],
        }
    }
    fn paint(&mut self, p: &mut Page, r: Rect, _: &Kit) {
        let g = p.g;
        let head = |t: &str| {
            g.text(
                t,
                Rect::new(r.x + 22.0, r.y + 10.0, r.w - 44.0, 26.0),
                14.5,
                500,
                Align::Left,
                (INK, 1.0),
            )
        };
        let sub = |t: &str| {
            g.text(
                t,
                Rect::new(r.x + 22.0, r.y + 32.0, r.w - 44.0, 20.0),
                12.5,
                400,
                Align::Left,
                (DIM, 1.0),
            )
        };
        if let Some((_, until)) = self.ask {
            head("Do you see this?");
            let n = until.saturating_duration_since(Instant::now()).as_secs();
            sub(&format!(
                "Your screens go back by themselves in {n} seconds."
            ));
            p.button(
                Act::Do(0, 0),
                Rect::new(r.x + r.w - 118.0, r.y + 76.0, 96.0, 38.0),
                "Keep it",
                true,
            );
            p.button(
                Act::Do(0, 1),
                Rect::new(r.x + r.w - 216.0, r.y + 76.0, 90.0, 38.0),
                "Go back",
                false,
            );
            return;
        }
        head("Second screen");
        sub(if self.count > 1 {
            "It goes back by itself after 10 seconds if you see nothing."
        } else {
            "Only one screen is plugged in."
        });
        for (i, w) in WAYS.iter().enumerate() {
            let b = Rect::new(r.x + 16.0 + i as f32 * 102.0, r.y + 58.0, 102.0, 88.0);
            picture(p, i, Act::Do(0, i), b, self.now == Some(w.0))
        }
        p.button(
            Act::Do(1, 0),
            Rect::new(r.x + 16.0, r.y + 150.0, r.w - 32.0, 34.0),
            "TV or screen without a cable",
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_screens() {
        // Only reads. A computer without any screen has nothing to say.
        if super::there() > 0 {
            assert!(super::now().is_some())
        }
    }
}
