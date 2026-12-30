//! The panel to choose what moves behind your desktop.
use crate::{
    gfx::*,
    scene::NAMES,
    sheet::{Sheet, Want},
    start::Kit,
    ui::*,
};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

pub const TILE: (f32, f32) = (170.0, 98.0);
const WIDE: f32 = 582.0;
const PICK: u8 = 0;
const SWITCH: u8 = 1;
pub struct Back {
    /// None: this laptop can't draw it.
    pics: Vec<Option<ID2D1Bitmap1>>,
    now: usize,
    follow: bool,
    rest: bool,
}
impl Back {
    pub fn new(pics: Vec<Option<ID2D1Bitmap1>>, now: u8, follow: bool, rest: bool) -> Back {
        Back { pics, now: now as usize, follow, rest }
    }
    fn can(&self, i: usize) -> bool {
        i == 0 || self.pics.get(i).is_some_and(Option::is_some)
    }
}
impl Sheet for Back {
    fn name(&self) -> String {
        "Background".into()
    }
    fn place(&self, w: f32, h: f32) -> Rect {
        let t = 472.0;
        Rect::new(((w - WIDE) / 2.0).round(), ((h - t) / 2.0).round().max(12.0), WIDE, t)
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Do(PICK, self.now))
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        match *a {
            Act::Do(PICK, i) if self.can(i) => {
                self.now = i;
                vec![Want::Scene(i as u8)]
            }
            Act::Do(SWITCH, i) => {
                if i == 0 { self.follow = !self.follow } else { self.rest = !self.rest }
                vec![Want::Moves(self.follow, self.rest)]
            }
            _ => vec![],
        }
    }
    fn paint(&mut self, p: &mut Page, r: Rect, _: &Kit) {
        let g = p.g;
        let x0 = r.x + 24.0;
        g.text("Background", Rect::new(x0, r.y + 14.0, 300.0, 34.0), 19.0, 300, Align::Left, (INK, 1.0));
        for (i, name) in NAMES.into_iter().enumerate() {
            let b = Rect::new(
                x0 + (i % 3) as f32 * (TILE.0 + 12.0),
                r.y + 62.0 + (i / 3) as f32 * (TILE.1 + 36.0),
                TILE.0,
                TILE.1,
            );
            let (on, can) = (self.now == i, self.can(i));
            let say = match (on, can) {
                (true, _) => format!("{name}, chosen"),
                (_, true) => name.to_string(),
                _ => format!("{name}, needs a graphics card"),
            };
            let l = p.item(Act::Do(PICK, i), b, &say, Kind::Button);
            g.pill(b, 14.0, (SPACE, 1.0));
            match self.pics.get(i).and_then(Option::as_ref) {
                Some(pic) => g.cover(pic, b, b, 14.0),
                // The stars, as they stand on the desktop.
                None if i == 0 => {
                    for (x, y, d) in [(0.12, 0.2, 1.0), (0.24, 0.32, 1.5), (0.45, 0.22, 1.0), (0.58, 0.58, 1.6), (0.88, 0.38, 1.5), (0.66, 0.14, 1.0), (0.18, 0.7, 1.0), (0.37, 0.82, 1.0), (0.78, 0.76, 1.2)] {
                        g.dot(b.x + b.w * x, b.y + b.h * y, d * 0.7, (WHITE, 0.75))
                    }
                }
                None => g.text("Needs a graphics card", b, 12.5, 400, Align::Center, (DIM, 1.0)),
            }
            if on {
                g.frame(Rect::new(b.x - 3.0, b.y - 3.0, b.w + 6.0, b.h + 6.0), 17.0, 2.0, (INK, 1.0))
            } else {
                g.frame(b, 14.0, 1.0, (WHITE, 0.14 + 0.4 * l))
            }
            let c = mix(DIM, WHITE, if on { 1.0 } else { l });
            g.text(name, Rect::new(b.x + 3.0, b.y + b.h + 6.0, 130.0, 22.0), 13.0, 400, Align::Left, (c, 1.0));
            if on {
                let w = g.width(name, 13.0, 400);
                g.dot(b.x + w + 13.0, b.y + b.h + 17.0, 3.2, (GREEN, 1.0))
            }
        }
        let mut y = r.y + 340.0;
        for (i, name, note, on) in [
            (0, "Follow the time of day", "The sun of First light rises at six, and more meteors fall at night.", self.follow),
            (1, "Stand still on battery", "The picture stays, but nothing moves until you plug in.", self.rest),
        ] {
            g.fill(Rect::new(x0, y, r.w - 48.0, 1.0), (WHITE, 0.1));
            g.text(name, Rect::new(x0, y + 9.0, 420.0, 22.0), 13.5, 500, Align::Left, (INK, 1.0));
            g.text(note, Rect::new(x0, y + 30.0, 470.0, 20.0), 12.5, 400, Align::Left, (DIM, 1.0));
            p.switch(Act::Do(SWITCH, i), r.x + r.w - 68.0, y + 17.0, name, on, GREEN);
            y += 60.0
        }
    }
}
