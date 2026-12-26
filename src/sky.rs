//! The space behind everything: stars that drift sideways, and the watch at the top left.
use crate::gfx::*;
use std::{fmt::Write, rc::Rc, time::Instant};
use windows::Win32::{
    Graphics::Direct2D::{Common::*, *},
    System::SystemInformation::GetLocalTime,
};
use windows_numerics::{Matrix3x2, Vector2};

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

/// The numbers and marks of the dial, as on the design page.
struct Dial {
    numerals: String,
    ticks: String,
    dots: String,
}
fn dial() -> Dial {
    let (outer, inner, thick, thin, serif, over, half, mid) = (
        246.0f32, 176.0f32, 11.6f32, 3.6f32, 3.6f32, 3.0f32, 18.0f32, 211.0f32,
    );
    let put = |hour: f32, x: f32, r: f32| {
        let (s, c) = (hour * std::f32::consts::PI / 6.0).sin_cos();
        format!("{:.2} {:.2}", x * c + r * s, x * s - r * c)
    };
    let mut numerals = String::new();
    for (hour, word) in [
        "XII", "I", "II", "III", "IIII", "V", "VI", "VII", "VIII", "IX", "X", "XI",
    ]
    .into_iter()
    .enumerate()
    {
        let adv = |g: char| {
            if g == 'I' {
                thick + 2.0 * over + 0.4
            } else {
                2.0 * half + 2.0 * over
            }
        };
        let mut poly = |pts: &[(f32, f32)]| {
            numerals.push('M');
            numerals += &pts
                .iter()
                .map(|&(x, r)| put(hour as f32, x * r / mid, r))
                .collect::<Vec<_>>()
                .join("L");
            numerals.push('Z')
        };
        let bar = |poly: &mut dyn FnMut(&[(f32, f32)]), a: f32, b: f32, r: f32| {
            poly(&[(a, r), (b, r), (b, r - serif), (a, r - serif)])
        };
        let mut x = -word.chars().map(adv).sum::<f32>() / 2.0;
        for g in word.chars() {
            let (m, h, w) = (x + adv(g) / 2.0, half, thick * 1.08);
            x += adv(g);
            if g == 'I' {
                poly(&[
                    (m - thick / 2.0, outer),
                    (m + thick / 2.0, outer),
                    (m + thick / 2.0, inner),
                    (m - thick / 2.0, inner),
                ]);
                bar(
                    &mut poly,
                    m - thick / 2.0 - over,
                    m + thick / 2.0 + over,
                    outer,
                );
                bar(
                    &mut poly,
                    m - thick / 2.0 - over,
                    m + thick / 2.0 + over,
                    inner + serif,
                );
                continue;
            }
            if g == 'V' {
                let s = 1.0 - (thin + w) / (2.0 * h);
                poly(&[
                    (m - h, outer),
                    (m - h + w, outer),
                    (m + (w - thin) / 2.0, outer - (outer - inner) * s),
                    (m + h - thin, outer),
                    (m + h, outer),
                    (m, inner),
                ]);
            } else {
                poly(&[
                    (m - h, outer),
                    (m - h + w, outer),
                    (m + h, inner),
                    (m + h - w, inner),
                ]);
                poly(&[
                    (m + h - thin, outer),
                    (m + h, outer),
                    (m - h + thin, inner),
                    (m - h, inner),
                ]);
                bar(
                    &mut poly,
                    m - h - over,
                    m - h + thin + over + 1.4,
                    inner + serif,
                );
                bar(&mut poly, m + h - w - over, m + h + over, inner + serif);
            }
            bar(&mut poly, m - h - over, m - h + w + over, outer);
            bar(&mut poly, m + h - thin - over - 1.4, m + h + over, outer);
        }
    }
    let (mut ticks, mut dots) = (String::new(), String::new());
    for i in 0..60 {
        let h = i as f32 / 5.0;
        let (w, a, b, s) = if i % 5 != 0 {
            (1.5, 263.0, 274.0, &mut ticks)
        } else {
            (4.4, 256.0, 275.0, &mut dots)
        };
        let _ = write!(
            s,
            "M{}L{}L{}L{}Z",
            put(h, -w, b),
            put(h, w, b),
            put(h, w, a),
            put(h, -w, a)
        );
    }
    Dial {
        numerals,
        ticks,
        dots,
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

pub struct Watch {
    dial: Dial,
    face: Option<(ID2D1Bitmap1, u16)>,
    began: Instant,
}
const GLOW: f32 = 420.0;
impl Watch {
    pub fn new() -> Watch {
        Watch {
            dial: dial(),
            face: None,
            began: Instant::now(),
        }
    }
    /// The still part, drawn once a minute. Units: the watch is 600 wide with its middle at 0, 0.
    fn face(&mut self, g: &Rc<Gfx>, px: f32) -> Option<ID2D1Bitmap1> {
        let t = unsafe { GetLocalTime() };
        if let Some((b, m)) = &self.face {
            if *m == t.wMinute {
                return Some(b.clone());
            }
        }
        let k = px / 600.0;
        let size = (2.0 * GLOW * k).ceil();
        let sun = light();
        let (s, c) = sun.to_radians().sin_cos();
        let b = g.keep(size as u32, size as u32, || {
            g.at(k, size / 2.0, size / 2.0, || unsafe {
                let (x, y) = (s * 44.0, -c * 44.0);
                if let Some(b) = g.radial(
                    x,
                    y,
                    372.0,
                    &[
                        (0.0, WHITE, 0.42),
                        (0.66, WHITE, 0.42),
                        (0.72, WHITE, 0.2),
                        (0.79, WHITE, 0.075),
                        (0.88, WHITE, 0.022),
                        (1.0, WHITE, 0.0),
                    ],
                ) {
                    g.dc.FillEllipse(&circle(x, y, 372.0), &b)
                }
                if let Some(b) = g.radial(
                    0.0,
                    0.0,
                    290.0,
                    &[
                        (0.0, PANEL, 1.0),
                        (0.62, 0x0A0B0C, 1.0),
                        (1.0, 0x060708, 1.0),
                    ],
                ) {
                    g.dc.FillEllipse(&circle(0.0, 0.0, 287.0), &b)
                }
                if let Some(b) = g.linear(
                    (s * 290.0, -c * 290.0),
                    (-s * 290.0, c * 290.0),
                    &[
                        (0.0, WHITE, 1.0),
                        (0.3, WHITE, 0.62),
                        (0.72, WHITE, 0.16),
                        (1.0, WHITE, 0.1),
                    ],
                ) {
                    g.dc.DrawEllipse(&circle(0.0, 0.0, 287.0), &b, 7.0, None)
                }
                for (d, c) in [
                    (&self.dial.ticks, SOFT),
                    (&self.dial.dots, GREEN),
                    (&self.dial.numerals, INK),
                ] {
                    if let Some(p) = g.path(d) {
                        g.dc.FillGeometry(&p, g.ink((c, 1.0)), None)
                    }
                }
                let day = Rect::new(-33.0, 55.0, 66.0, 43.0);
                g.pill(day, 6.0, (0x030404, 1.0));
                g.frame(Rect::new(-34.4, 53.6, 68.8, 45.8), 7.4, 2.8, (WHITE, 0.42));
                g.text(
                    &t.wDay.to_string(),
                    day,
                    32.0,
                    500,
                    Align::Center,
                    (INK, 1.0),
                );
            })
        })?;
        self.face = Some((b.clone(), t.wMinute));
        Some(b)
    }
    /// `x`, `y`: the top left corner; `d`: how wide, in design units.
    pub fn draw(&mut self, g: &Rc<Gfx>, face: &ID2D1Bitmap1, x: f32, y: f32, d: f32, still: bool) {
        let (cx, cy, k) = (x + d / 2.0, y + d / 2.0, d / 600.0);
        let r = GLOW * k;
        g.picture(face, Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), 1.0);
        let (h, m, s) = clock();
        let beat = if still {
            s.floor()
        } else {
            (s * 8.0).floor() / 8.0
        };
        let to = [
            ((h % 12) as f32 + m as f32 / 60.0) * 30.0,
            (m as f32 + s / 60.0) * 6.0,
            beat * 6.0,
        ];
        let p = if still {
            1.0
        } else {
            ((self.began.elapsed().as_secs_f32() - 0.25) / 1.3).clamp(0.0, 1.0)
        };
        let e = if p < 0.5 {
            4.0 * p * p * p
        } else {
            1.0 - (2.0 - 2.0 * p).powi(3) / 2.0
        };
        let at = |i: usize| {
            let from = [305.0, 60.0, 216.0][i];
            from + ((to[i] - from + 540.0).rem_euclid(360.0) - 180.0) * e
        };
        let turn = |a: f32, f: &dyn Fn()| {
            let (s, c) = a.to_radians().sin_cos();
            g.with(
                Matrix3x2 {
                    M11: c * k,
                    M12: s * k,
                    M21: -s * k,
                    M22: c * k,
                    M31: cx,
                    M32: cy,
                },
                f,
            )
        };
        let hand = |d: &str, y: f32, glow: f32, hole: f32, dot: f32| unsafe {
            if let Some(b) = g.radial(
                0.0,
                y,
                glow,
                &[(0.0, GREEN, 0.55), (0.4, GREEN, 0.18), (1.0, GREEN, 0.0)],
            ) {
                g.dc.FillEllipse(&circle(0.0, y, glow), &b)
            }
            if let Some(p) = g.path(d) {
                g.dc.DrawGeometry(&p, g.ink((SPACE, 1.0)), 6.0, None);
                g.dc.FillGeometry(&p, g.ink((INK, 1.0)), None)
            }
            g.dot(0.0, y, hole, (SPACE, 1.0));
            g.dot(0.0, y, dot, (GREEN, 1.0));
        };
        turn(at(0), &|| {
            hand(
                "M-6 0L-4.3 -106H4.3L6 0ZM-5 -141L0 -178L5 -141ZM-21 -122.5a21 21 0 1 0 42 0a21 21 0 1 0 -42 0Z",
                -124.5,
                40.0,
                13.6,
                10.4,
            )
        });
        turn(at(1), &|| {
            hand(
                "M-4.8 0L-3.3 -176H3.3L4.8 0ZM-4 -207L0 -252L4 -207ZM-17.5 -190.4a17.5 17.5 0 1 0 35 0a17.5 17.5 0 1 0 -35 0Z",
                -192.0,
                34.0,
                11.0,
                8.2,
            )
        });
        turn(0.0, &|| g.dot(0.0, 0.0, 15.0, (INK, 1.0)));
        turn(at(2), &|| {
            let line = |w: f32, a: f32| unsafe {
                g.dc.DrawLine(
                    Vector2 { X: 0.0, Y: 34.0 },
                    Vector2 { X: 0.0, Y: -254.0 },
                    g.ink((GREEN, a)),
                    w,
                    None,
                )
            };
            line(12.0, 0.13);
            line(4.4, 1.0);
            g.ring(0.0, 42.0, 8.0, 4.4, (GREEN, 1.0));
            g.dot(0.0, 0.0, 8.6, (GREEN, 1.0));
            g.dot(0.0, 0.0, 3.0, (SPACE, 1.0));
        });
    }
}

/// One screen full of stars. The main screen also carries the watch.
pub struct Sky {
    pub surface: Surface,
    stars: Option<Stars>,
    watch: Option<Watch>,
    began: Instant,
}
impl Sky {
    pub fn new(g: &Gfx, surface: Surface, main: bool) -> Sky {
        let (w, h) = surface.size();
        Sky {
            stars: Stars::sky(g, w, h),
            watch: main.then(Watch::new),
            surface,
            began: Instant::now(),
        }
    }
    pub fn draw(
        &mut self,
        g: &Rc<Gfx>,
        drift: f32,
        still: bool,
        focus: Option<f32>,
    ) -> windows::core::Result<()> {
        let (_, h) = self.surface.size();
        let d = (h * 0.24).max(150.0);
        let face = self
            .watch
            .as_mut()
            .and_then(|w| w.face(g, d * self.surface.scale));
        let a = if still {
            1.0
        } else {
            (self.began.elapsed().as_secs_f32() / 1.2).min(1.0)
        };
        let (stars, watch) = (&self.stars, &mut self.watch);
        self.surface.draw(false, |_| {
            g.fill(Rect::new(0.0, 0.0, 1e4, 1e4), (SPACE, 1.0));
            if let Some(s) = stars {
                s.draw(g, drift, a)
            }
            if let (Some(w), Some(f)) = (watch, face) {
                w.draw(g, &f, 104.0, 40.0, d, still);
                // Focus time runs out around the watch.
                if let Some(part) = focus {
                    let (x, y, r) = (104.0 + d / 2.0, 40.0 + d / 2.0, d / 2.0 + 7.0);
                    g.ring(x, y, r, 2.0, (WHITE, 0.14));
                    g.arc(x, y, r, part, 2.0, (GREEN, 1.0))
                }
            }
        })
    }
}
