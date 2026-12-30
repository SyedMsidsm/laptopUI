//! Windows side by side (Win+Z): choose a place for this window, then a window for each place that is left.
use crate::{
    apps,
    gfx::*,
    sheet::{Sheet, Want},
    start::Kit,
    ui::*,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Left, top, width and height, as parts of the screen.
type Part = (f32, f32, f32, f32);
const T: f32 = 1.0 / 3.0;
const ALL: [&[Part]; 6] = [
    &[(0.0, 0.0, 0.5, 1.0), (0.5, 0.0, 0.5, 1.0)],
    &[(0.0, 0.0, 2.0 * T, 1.0), (2.0 * T, 0.0, T, 1.0)],
    &[(0.0, 0.0, T, 1.0), (T, 0.0, T, 1.0), (2.0 * T, 0.0, T, 1.0)],
    &[
        (0.0, 0.0, 0.5, 1.0),
        (0.5, 0.0, 0.5, 0.5),
        (0.5, 0.5, 0.5, 0.5),
    ],
    &[
        (0.0, 0.0, 0.5, 0.5),
        (0.5, 0.0, 0.5, 0.5),
        (0.0, 0.5, 0.5, 0.5),
        (0.5, 0.5, 0.5, 0.5),
    ],
    &[
        (0.0, 0.0, 0.25, 1.0),
        (0.25, 0.0, 0.5, 1.0),
        (0.75, 0.0, 0.25, 1.0),
    ],
];
fn at(r: &RECT, p: Part) -> RECT {
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let x = |v: f32| r.left + (w * v).round() as i32;
    let y = |v: f32| r.top + (h * v).round() as i32;
    RECT {
        left: x(p.0),
        top: y(p.1),
        right: x(p.0 + p.2),
        bottom: y(p.1 + p.3),
    }
}
/// Windows draws a see-through edge around each window, so its real size is a little bigger than what you see.
fn put(h: HWND, to: RECT) {
    unsafe {
        if IsIconic(h).as_bool() || IsZoomed(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return;
        }
        let s = apps::stands(h);
        let (l, t) = (to.left - (s.left - r.left), to.top - (s.top - r.top));
        let (w, b) = (
            to.right + (r.right - s.right) - l,
            to.bottom + (r.bottom - s.bottom) - t,
        );
        let _ = SetWindowPos(
            h,
            None,
            l,
            t,
            w,
            b,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}
/// This window on the left or the right half of its screen.
pub fn half(h: HWND, left: bool) {
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool() {
        put(h, at(&m.rcWork, ALL[0][!left as usize]))
    }
}
pub struct Snap {
    now: isize,
    title: String,
    work: RECT,
    /// The layout you chose, and which places are taken.
    chosen: Option<(usize, Vec<bool>)>,
    rest: Vec<(isize, String)>,
}
const WIDE: f32 = 456.0;
const MOST: usize = 8;
impl Snap {
    /// None: no window is in front.
    pub fn new(front: HWND) -> Option<Snap> {
        let all = apps::windows();
        let now = *all.iter().find(|h| **h == front)?;
        let mut m = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetMonitorInfoW(MonitorFromWindow(now, MONITOR_DEFAULTTONEAREST), &mut m) }
            .ok()
            .ok()?;
        let rest = all
            .iter()
            .filter(|h| **h != now)
            .map(|h| (h.0 as isize, apps::title(*h)))
            .collect();
        Some(Snap {
            now: now.0 as isize,
            title: apps::title(now),
            work: m.rcWork,
            chosen: None,
            rest,
        })
    }
    fn next(&self) -> Option<Part> {
        let (l, taken) = self.chosen.as_ref()?;
        Some(ALL[*l][taken.iter().position(|t| !t)?])
    }
    fn picture(
        p: &mut Page,
        l: usize,
        r: Rect,
        mut look: impl FnMut(&mut Page, usize, Rect) -> (u32, f32),
    ) {
        for (i, q) in ALL[l].iter().enumerate() {
            let b = Rect::new(
                r.x + r.w * q.0 + 2.0,
                r.y + r.h * q.1 + 2.0,
                r.w * q.2 - 4.0,
                r.h * q.3 - 4.0,
            );
            let c = look(p, i, b);
            p.g.pill(b, 6.0, c)
        }
    }
}
impl Sheet for Snap {
    fn name(&self) -> String {
        "Windows side by side".into()
    }
    fn place(&self, w: f32, h: f32) -> Rect {
        let t = match self.chosen {
            None => 236.0,
            Some(_) => 116.0 + self.rest.len().min(MOST) as f32 * 40.0,
        };
        Rect::new(((w - WIDE) / 2.0).round(), (h * 0.2).round(), WIDE, t)
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Do(0, 0))
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        match *a {
            Act::Do(l @ 0..6, i) if self.chosen.is_none() => {
                let Some(q) = ALL[l as usize].get(i) else {
                    return vec![];
                };
                put(HWND(self.now as *mut _), at(&self.work, *q));
                let mut taken = vec![false; ALL[l as usize].len()];
                taken[i] = true;
                self.chosen = Some((l as usize, taken))
            }
            Act::Do(10, i) if i < self.rest.len() => {
                let Some(q) = self.next() else {
                    return vec![Want::Close];
                };
                let h = HWND(self.rest.remove(i).0 as *mut _);
                put(h, at(&self.work, q));
                // It may lie behind others.
                unsafe {
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOP),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    );
                }
                let t = &mut self.chosen.as_mut().unwrap().1;
                let n = t.iter().position(|t| !t).unwrap();
                t[n] = true
            }
            _ => return vec![],
        }
        if self.next().is_none() || self.rest.is_empty() {
            return vec![Want::Close];
        }
        vec![Want::Focus(Act::Do(10, 0))]
    }
    fn key(&mut self, _: VIRTUAL_KEY, _: bool, _: Option<&Act>) -> Option<Vec<Want>> {
        None
    }
    fn paint(&mut self, p: &mut Page, r: Rect, kit: &Kit) {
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
        let Some((l, taken)) = &self.chosen else {
            head("Where should this window go?");
            g.text(
                &self.title,
                Rect::new(r.x + 22.0, r.y + 32.0, r.w - 44.0, 20.0),
                12.5,
                400,
                Align::Left,
                (DIM, 1.0),
            );
            for l in 0..ALL.len() {
                let b = Rect::new(
                    r.x + 20.0 + (l % 3) as f32 * 142.0,
                    r.y + 64.0 + (l / 3) as f32 * 82.0,
                    132.0,
                    72.0,
                );
                Self::picture(p, l, b, |p, i, b| {
                    let name = format!("Layout {}, place {} of {}", l + 1, i + 1, ALL[l].len());
                    let t = p.item(Act::Do(l as u8, i), b, &name, Kind::Button);
                    (mix(0x2A3032, WHITE, t), 1.0)
                })
            }
            return;
        };
        head("Which window goes in the next place?");
        g.text(
            "Esc leaves the others as they are.",
            Rect::new(r.x + 22.0, r.y + 32.0, 260.0, 20.0),
            12.5,
            400,
            Align::Left,
            (DIM, 1.0),
        );
        let next = taken.iter().position(|t| !t);
        Self::picture(
            p,
            *l,
            Rect::new(r.x + r.w - 122.0, r.y + 16.0, 102.0, 56.0),
            |_, i, _| {
                (
                    if Some(i) == next {
                        GREEN
                    } else if taken[i] {
                        0x8B9290
                    } else {
                        0x2A3032
                    },
                    1.0,
                )
            },
        );
        for (i, (h, t)) in self.rest.iter().take(MOST).enumerate() {
            let b = Rect::new(r.x + 10.0, r.y + 96.0 + i as f32 * 40.0, r.w - 20.0, 40.0);
            let l = p.item(Act::Do(10, i), b, t, Kind::Button);
            p.light(b, 11.0, l);
            let app = kit
                .strip
                .list
                .iter()
                .find(|a| a.wins.iter().any(|w| w.0 as isize == *h));
            if let Some(q) = app.and_then(|a| a.pics.as_ref()) {
                let pic = Rect::new(b.x + 12.0, b.y + 9.0, 22.0, 22.0);
                g.picture(&q.grey, pic, 1.0 - l);
                g.picture(&q.full, pic, l)
            }
            g.text(
                t,
                Rect::new(b.x + 46.0, b.y, b.w - 58.0, 40.0),
                13.5,
                400,
                Align::Left,
                (mix(SOFT, WHITE, l), 1.0),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layouts_fill_the_screen() {
        let r = RECT {
            left: 10,
            top: 0,
            right: 1931,
            bottom: 1080,
        };
        for l in ALL {
            let v: Vec<RECT> = l.iter().map(|p| at(&r, *p)).collect();
            let area: i64 = v
                .iter()
                .map(|r| (r.right - r.left) as i64 * (r.bottom - r.top) as i64)
                .sum();
            assert_eq!(area, 1921 * 1080);
            assert!(v.iter().any(|q| q.right == r.right) && v.iter().any(|q| q.bottom == r.bottom))
        }
    }
}
