//! The space behind everything: stars that drift sideways, and the cards on the right of the main screen.
use crate::{
    gfx::*,
    scene::Scene,
    side::{Facts, Side},
};
use std::{rc::Rc, time::Instant};
use windows::Win32::{
    Graphics::Direct2D::{Common::*, *},
    System::SystemInformation::GetLocalTime,
};

struct Star {
    x: f32,
    y: f32,
    d: f32,
    a: f32,
    v: f32,
    tone: u32,
}
/// The same small random row as on the design page, so the stars stand where they were drawn.
struct Row(i64);
impl Row {
    fn next(&mut self) -> f32 {
        self.0 = self.0 * 16807 % 2147483647;
        (self.0 as f64 / 2147483647.0) as f32
    }
}

pub struct Stars {
    all: Vec<Star>,
    w: f32,
    h: f32,
    atlas: ID2D1Bitmap1,
    batch: ID2D1SpriteBatch,
    from: Vec<D2D_RECT_U>,
}
impl Stars {
    fn new(g: &Gfx, all: Vec<Star>, w: f32, h: f32) -> Option<Stars> {
        let atlas = g.keep(96, 32, || {
            for (i, c) in [0xFFFFFF, 0xD6E4FF, 0xFFE8D0].into_iter().enumerate() {
                let x = i as f32 * 32.0 + 16.0;
                if let Some(b) = g.radial(
                    x,
                    16.0,
                    16.0,
                    &[
                        (0.0, c, 1.0),
                        (0.22, c, 0.85),
                        (0.45, c, 0.22),
                        (1.0, c, 0.0),
                    ],
                ) {
                    unsafe { g.dc.FillEllipse(&circle(x, 16.0, 16.0), &b) }
                }
            }
        })?;
        let from: Vec<_> = all
            .iter()
            .map(|s| D2D_RECT_U {
                left: s.tone * 32,
                top: 0,
                right: s.tone * 32 + 32,
                bottom: 32,
            })
            .collect();
        let batch = unsafe { g.dc.CreateSpriteBatch().ok()? };
        let (to, ink) = (
            vec![D2D_RECT_F::default(); all.len()],
            vec![color(WHITE, 0.0); all.len()],
        );
        let n = all.len() as u32;
        unsafe {
            batch
                .AddSprites(
                    n,
                    to.as_ptr(),
                    Some(from.as_ptr()),
                    Some(ink.as_ptr()),
                    None,
                    16,
                    16,
                    16,
                    0,
                )
                .ok()?
        };
        Some(Stars {
            all,
            w,
            h,
            atlas,
            batch,
            from,
        })
    }
    pub fn sky(g: &Gfx, w: f32, h: f32) -> Option<Stars> {
        let mut r = Row(20261224);
        let n = (w * h / 1750.0).round() as usize;
        let all = (0..n)
            .map(|_| {
                let x = r.next();
                let band = r.next() < 0.5;
                let spread = (r.next() + r.next() + r.next() - 1.5) / 1.5;
                let y = if band {
                    0.52 + 0.17 * (x * 6.2832 + 0.6).sin() + spread * 0.24
                } else {
                    r.next()
                };
                let m = r.next().powi(7);
                let tone = r.next();
                Star {
                    x,
                    y,
                    d: 2.4 + r.next() * 1.4 + m * 6.5,
                    a: (0.24 + r.next() * 0.44 + m * 0.5).min(1.0),
                    v: 2.2 + r.next() * 2.0 + m * 5.0,
                    tone: if tone < 0.7 {
                        0
                    } else if tone < 0.88 {
                        1
                    } else {
                        2
                    },
                }
            })
            .collect();
        Self::new(g, all, w, h)
    }
    pub fn strip(g: &Gfx, w: f32, h: f32) -> Option<Stars> {
        let mut r = Row(24122026);
        let all = (0..((h / 46.0).round() as usize).max(8))
            .map(|_| Star {
                x: r.next(),
                y: r.next(),
                d: 2.3 + r.next() * 1.2,
                a: 0.16 + r.next() * 0.2,
                v: 2.0 + r.next() * 2.0,
                tone: 0,
            })
            .collect();
        Self::new(g, all, w, h)
    }
    pub fn draw(&self, g: &Gfx, drift: f32, a: f32) {
        unsafe {
            let span = self.w + 16.0;
            let to: Vec<_> = self
                .all
                .iter()
                .map(|s| {
                    let x = (s.x * span - drift * s.v).rem_euclid(span) - 8.0;
                    let y = s.y * self.h;
                    D2D_RECT_F {
                        left: x - s.d / 2.0,
                        top: y - s.d / 2.0,
                        right: x + s.d / 2.0,
                        bottom: y + s.d / 2.0,
                    }
                })
                .collect();
            let ink: Vec<_> = self.all.iter().map(|s| color(WHITE, s.a * a)).collect();
            let _ = self.batch.SetSprites(
                0,
                to.len() as u32,
                Some(to.as_ptr()),
                Some(self.from.as_ptr()),
                Some(ink.as_ptr()),
                None,
                16,
                16,
                16,
                0,
            );
            g.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            g.dc.DrawSpriteBatch(
                &self.batch,
                0,
                to.len() as u32,
                &self.atlas,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                D2D1_SPRITE_OPTIONS_NONE,
            );
            g.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }
}

pub fn clock() -> (u16, u16, f32) {
    let t = unsafe { GetLocalTime() };
    (
        t.wHour,
        t.wMinute,
        t.wSecond as f32 + t.wMilliseconds as f32 / 1000.0,
    )
}
/// Where the light comes from, in degrees: from above at noon, from the right in the evening.
pub fn light() -> f32 {
    let (h, m, _) = clock();
    (h as f32 + m as f32 / 60.0) / 24.0 * 360.0 + 180.0
}

/// One screen full of stars. The main screen also carries the clock and the games.
pub struct Sky {
    pub surface: Surface,
    stars: Option<Stars>,
    /// What moves here instead of the stars.
    back: Option<Scene>,
    pub side: Option<Side>,
    began: Instant,
}
impl Sky {
    pub fn new(g: &Gfx, surface: Surface, main: bool) -> Sky {
        let (w, h) = surface.size();
        Sky {
            stars: Stars::sky(g, w, h),
            back: None,
            side: main.then(Side::default),
            surface,
            began: Instant::now(),
        }
    }
    /// Another background, 0 for the stars.
    pub fn choose(&mut self, g: &Gfx, n: u8) {
        if self.back.as_ref().map_or(0, |b| b.kind) != n {
            self.back = Scene::new(g, n, self.surface.w as u32, self.surface.h as u32);
            self.began = Instant::now()
        }
    }
    /// `moved`: the background goes on. `hour`: the time of day it shows.
    pub fn draw(
        &mut self,
        g: &Rc<Gfx>,
        drift: f32,
        still: bool,
        facts: Option<&Facts>,
        moved: bool,
        hour: Option<f32>,
    ) -> windows::core::Result<()> {
        let (w, h) = self.surface.size();
        if let Some(b) = self.back.as_ref().filter(|_| moved) {
            b.draw(drift, hour)
        }
        if let (Some(s), Some(f)) = (&mut self.side, facts) {
            s.face(g, self.surface.scale, (w, h), f)
        }
        let a = if still {
            1.0
        } else {
            (self.began.elapsed().as_secs_f32() / 1.2).min(1.0)
        };
        // The hours go by, but the number stays small enough to be exact.
        let t = (!still).then(|| (self.began.elapsed().as_millis() % 3_600_000) as f32 / 1000.0);
        let (stars, side, back) = (&self.stars, &self.side, &self.back);
        self.surface.draw(false, |_| {
            g.fill(Rect::new(0.0, 0.0, 1e4, 1e4), (SPACE, 1.0));
            if let Some(b) = back {
                g.behind(&b.pic, Rect::new(0.0, 0.0, w, h), a)
            } else if let Some(s) = stars {
                s.draw(g, drift, a)
            }
            if let Some(s) = side {
                s.draw(g, a, t)
            }
        })
    }
}
