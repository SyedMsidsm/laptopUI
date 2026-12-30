//! Pictures and films of the screen (Win+Shift+S or Print). The screen stands still, and you drag an area, click a window, or take everything.
use crate::{apps, gfx::*, pics::Img, ui::*};
use std::{path::PathBuf, rc::Rc, sync::mpsc::Receiver};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::ID2D1Bitmap, Gdi::*},
        System::Com::CoTaskMemFree,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

const ALL: Act = Act::Do(0, 0);
const PHOTO: Act = Act::Do(0, 1);
const VIDEO: Act = Act::Do(0, 2);
const SOUND: Act = Act::Do(0, 3);
const MIC: Act = Act::Do(0, 4);
/// Smaller than this it was a click.
const CLICK: i32 = 5;
fn wide(r: &RECT) -> i32 {
    r.right - r.left
}
fn high(r: &RECT) -> i32 {
    r.bottom - r.top
}
fn cut(a: &RECT, b: &RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}
/// The screen as it is now, 4 bytes for each dot, blue first.
fn copy(r: &RECT) -> Option<Vec<u8>> {
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide(r),
                biHeight: -high(r),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = std::ptr::null_mut();
        let made = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut px, None, 0);
        let out = made.ok().and_then(|b| {
            let was = SelectObject(dc, b.into());
            let ok = BitBlt(
                dc,
                0,
                0,
                wide(r),
                high(r),
                Some(screen),
                r.left,
                r.top,
                SRCCOPY | CAPTUREBLT,
            )
            .is_ok();
            let _ = GdiFlush();
            let mut v = std::slice::from_raw_parts(
                px as *const u8,
                wide(r) as usize * high(r) as usize * 4,
            )
            .to_vec();
            v.chunks_exact_mut(4).for_each(|c| c[3] = 255);
            SelectObject(dc, was);
            let _ = DeleteObject(b.into());
            ok.then_some(v)
        });
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        out
    }
}
struct Screen {
    s: Surface,
    r: RECT,
    px: Vec<u8>,
    pic: ID2D1Bitmap,
}
pub struct Shot {
    all: Vec<Screen>,
    /// The windows, the front one first.
    wins: Vec<RECT>,
    /// Which screen the mouse is on, and where, in dots of the whole desktop.
    on: usize,
    at: (i32, i32),
    from: Option<(i32, i32)>,
    hover: Option<Act>,
    pub dirty: bool,
    /// One film at a time.
    can: bool,
    /// You want a film, and what it hears.
    pub video: bool,
    pub sound: bool,
    pub mic: bool,
}
impl Shot {
    pub fn new(
        g: &Rc<Gfx>,
        screens: &[(RECT, u32)],
        at: (i32, i32),
        can: bool,
        (sound, mic): (bool, bool),
    ) -> Result<Shot> {
        let wins = apps::windows()
            .into_iter()
            .filter(|h| !unsafe { IsIconic(*h) }.as_bool())
            .map(apps::stands)
            .collect();
        // First all pictures, so that none shows the dark of another.
        let px: Vec<_> = screens.iter().map(|s| copy(&s.0)).collect();
        let mut all = vec![];
        for ((r, dpi), px) in screens.iter().zip(px) {
            let px = px.ok_or_else(Error::from_thread)?;
            let pic = g
                .bitmap(&px, wide(r) as u32, high(r) as u32)
                .ok_or_else(Error::empty)?;
            let s = Surface::new(
                g,
                w!("QuantaShot"),
                Some(proc),
                WS_EX_TOPMOST,
                w!("Screenshot"),
                *r,
                *dpi as f32 / 96.0,
            )?;
            all.push(Screen { s, r: *r, px, pic })
        }
        let mut s = Shot {
            all,
            wins,
            on: 0,
            at,
            from: None,
            hover: None,
            dirty: true,
            can,
            video: false,
            sound,
            mic,
        };
        s.on = s
            .all
            .iter()
            .position(|a| unsafe { PtInRect(&a.r, POINT { x: at.0, y: at.1 }) }.as_bool())
            .unwrap_or(0);
        Ok(s)
    }
    pub fn window(&self) -> HWND {
        self.all[self.on].s.hwnd
    }
    pub fn mine(&self, h: isize) -> bool {
        self.all.iter().any(|a| a.s.hwnd.0 as isize == h)
    }
    fn go(&mut self, h: isize, x: f32, y: f32) {
        let Some(i) = self.all.iter().position(|a| a.s.hwnd.0 as isize == h) else {
            return;
        };
        // While you drag you stay on the screen where you began.
        if self.from.is_none() {
            self.on = i
        }
        let (r, k) = (self.all[i].r, self.all[i].s.scale);
        let on = self.all[self.on].r;
        self.at = (
            (r.left + (x * k).round() as i32).clamp(on.left, on.right),
            (r.top + (y * k).round() as i32).clamp(on.top, on.bottom),
        );
        self.hover = hit(h, x, y).map(|i| i.act).filter(|_| self.from.is_none());
        self.dirty = true
    }
    pub fn mouse(&mut self, h: isize, x: f32, y: f32) {
        self.go(h, x, y)
    }
    pub fn down(&mut self, h: isize, x: f32, y: f32) {
        self.go(h, x, y);
        self.from = self.hover.is_none().then_some(self.at)
    }
    /// Let go: what you chose, if it is something.
    pub fn up(&mut self, h: isize, x: f32, y: f32) -> Option<RECT> {
        self.go(h, x, y);
        let r = self.area();
        if self.from.take().is_none()
            && let Some(i) = hit(h, x, y)
        {
            return self.act(&i.act);
        }
        r
    }
    /// A button. "Everything" gives the whole screen.
    pub fn act(&mut self, a: &Act) -> Option<RECT> {
        match *a {
            ALL => return Some(self.whole()),
            PHOTO => self.video = false,
            VIDEO => self.video = self.can,
            SOUND => self.sound = !self.sound,
            MIC => self.mic = !self.mic,
            _ => {}
        }
        self.dirty = true;
        None
    }
    /// Not a picture: a film, when there can be one.
    pub fn film(&mut self) {
        self.act(&VIDEO);
    }
    /// Tab.
    pub fn other(&mut self) {
        self.act(if self.video { &PHOTO } else { &VIDEO });
    }
    pub fn whole(&self) -> RECT {
        self.all[self.on].r
    }
    /// The area you drag, or the window under the mouse. None: only the stars.
    fn area(&self) -> Option<RECT> {
        if self.hover.is_some() {
            return None;
        }
        if let Some((x, y)) = self.from {
            let r = RECT {
                left: x.min(self.at.0),
                top: y.min(self.at.1),
                right: x.max(self.at.0),
                bottom: y.max(self.at.1),
            };
            if wide(&r) >= CLICK || high(&r) >= CLICK {
                return Some(r).filter(|r| wide(r) > 0 && high(r) > 0);
            }
        }
        let p = POINT {
            x: self.at.0,
            y: self.at.1,
        };
        let w = self
            .wins
            .iter()
            .find(|r| unsafe { PtInRect(*r, p) }.as_bool())?;
        Some(cut(w, &self.whole()))
    }
    pub fn picture(&self, r: &RECT) -> Img {
        let s = &self.all[self.on];
        crop(&s.px, &s.r, &cut(r, &s.r))
    }
    pub fn draw(&mut self, flow: &mut Flow) -> Result<()> {
        if !std::mem::take(&mut self.dirty) {
            return Ok(());
        }
        let area = self.area();
        let drag = self.from.is_some();
        for (i, a) in self.all.iter().enumerate() {
            let (k, mut items) = (a.s.scale, vec![]);
            let (w, h) = a.s.size();
            let to = |r: &RECT| {
                Rect::new(
                    (r.left - a.r.left) as f32 / k,
                    (r.top - a.r.top) as f32 / k,
                    wide(r) as f32 / k,
                    high(r) as f32 / k,
                )
            };
            a.s.draw(false, |g| {
                g.picture(&a.pic, Rect::new(0.0, 0.0, w, h), 1.0);
                let b = area
                    .as_ref()
                    .filter(|_| i == self.on)
                    .map(to)
                    .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
                let dark = (0x050607, 0.55);
                g.fill(Rect::new(0.0, 0.0, w, b.y), dark);
                g.fill(Rect::new(0.0, b.y + b.h, w, h - b.y - b.h), dark);
                g.fill(Rect::new(0.0, b.y, b.x, b.h), dark);
                g.fill(Rect::new(b.x + b.w, b.y, w - b.x - b.w, b.h), dark);
                if i != self.on {
                    return;
                }
                if let Some(r) = &area {
                    g.frame(b, 2.0, 1.5, (WHITE, 1.0));
                    let t = format!("{} × {}", wide(r), high(r));
                    let tw = g.width(&t, 12.5, 500) + 20.0;
                    let y = if b.y + b.h + 34.0 < h {
                        b.y + b.h + 8.0
                    } else {
                        b.y + b.h - 34.0
                    };
                    let c = Rect::new((b.x + b.w - tw).clamp(4.0, w - tw - 4.0), y, tw, 26.0);
                    g.pill(c, 9.0, (PANEL, 0.96));
                    g.text(&t, c, 12.5, 500, Align::Center, (INK, 1.0))
                }
                if drag {
                    return;
                }
                let mut p = Page {
                    g,
                    flow,
                    hover: self.hover.clone(),
                    down: None,
                    items: vec![],
                    clip: None,
                };
                let t = "Drag an area, or click a window. Esc stops.";
                let tw = g.width(t, 13.5, 400);
                // Two switches with their names, and the two ways.
                let more = if self.video { 292.0 } else { 0.0 };
                let ways = if self.can { 146.0 } else { 0.0 };
                let all = ways + tw + more + 146.0;
                let c = Rect::new(((w - all) / 2.0).round(), 24.0, all, 50.0);
                g.panel(c, 16.0, 0.0);
                if self.can {
                    let both = Rect::new(c.x + 8.0, c.y + 8.0, 138.0, 34.0);
                    g.pill(both, 11.0, (WHITE, 0.06));
                    for (i, (act, name)) in
                        [(PHOTO, "Photo"), (VIDEO, "Video")].into_iter().enumerate()
                    {
                        let on = self.video == (act == VIDEO);
                        let r = Rect::new(both.x + 3.0 + 66.0 * i as f32, both.y + 3.0, 66.0, 28.0);
                        let l = p.item(act, r, name, Kind::Switch(on));
                        g.pill(r, 9.0, (WHITE, if on { 0.16 } else { 0.06 * l }));
                        let ink = if on { WHITE } else { mix(SOFT, WHITE, l) };
                        g.text(
                            name,
                            r,
                            13.5,
                            if on { 500 } else { 400 },
                            Align::Center,
                            (ink, 1.0),
                        )
                    }
                }
                if self.video {
                    let x = c.x + ways + tw + 34.0;
                    for (act, name, on, x, wide) in [
                        (SOUND, "Laptop sound", self.sound, x, 94.0),
                        (MIC, "Microphone", self.mic, x + 160.0, 84.0),
                    ] {
                        g.text(
                            name,
                            Rect::new(x, c.y, wide, 50.0),
                            13.5,
                            400,
                            Align::Left,
                            (INK, 1.0),
                        );
                        p.switch(act, x + wide, c.y + 12.0, name, on, GREEN)
                    }
                }
                g.text(
                    t,
                    Rect::new(c.x + ways + 20.0, c.y, tw + 10.0, 50.0),
                    13.5,
                    400,
                    Align::Left,
                    (SOFT, 1.0),
                );
                p.button(
                    ALL,
                    Rect::new(c.x + c.w - 110.0, c.y + 8.0, 102.0, 34.0),
                    "Everything",
                    true,
                );
                items = p.items
            })?;
            show(
                a.s.hwnd,
                View {
                    name: "Screenshot".into(),
                    items,
                    scale: k,
                    focus: Some(ALL),
                },
            );
            if !unsafe { IsWindowVisible(a.s.hwnd) }.as_bool() {
                a.s.show(a.r.left, a.r.top)
            }
        }
        self.dirty = flow.moving;
        Ok(())
    }
}
impl Drop for Shot {
    fn drop(&mut self) {
        self.all.iter().for_each(|a| forget(a.s.hwnd))
    }
}
/// A part of the screen's picture, red first.
fn crop(px: &[u8], all: &RECT, r: &RECT) -> Img {
    let (w, h) = (wide(r).max(0) as usize, high(r).max(0) as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let from =
            ((r.top - all.top) as usize + y) * wide(all) as usize + (r.left - all.left) as usize;
        out.extend(
            px[from * 4..(from + w) * 4]
                .chunks_exact(4)
                .flat_map(|c| [c[2], c[1], c[0], 255]),
        )
    }
    Img {
        w: w as u32,
        h: h as u32,
        px: out,
    }
}
/// One of your own folders, made when it is not there.
pub fn folder(id: &GUID) -> Option<PathBuf> {
    // My tests must not leave pictures in your folder.
    if let Some(p) = std::env::var_os("QUANTA_MINE") {
        return Some(p.into());
    }
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(PathBuf::from)
    }
}
/// A name that is still free in this folder.
pub fn free(d: &std::path::Path, name: &str, end: &str) -> Option<PathBuf> {
    std::fs::create_dir_all(d).ok()?;
    (1..100)
        .map(|n| {
            d.join(if n == 1 {
                format!("{name}.{end}")
            } else {
                format!("{name} ({n}).{end}")
            })
        })
        .find(|f| !f.exists())
}
/// Into the clipboard and into your Screenshots folder. Gives the file, and whether the clipboard took it.
pub fn save(i: Img, name: String, tell: isize, message: u32) -> Receiver<(Option<PathBuf>, bool)> {
    let (to, from) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use windows::Win32::System::Com::*;
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let r = match crate::pics::png(&i) {
            Ok(b) => {
                let file = folder(&FOLDERID_Screenshots).and_then(|d| {
                    let f = free(&d, &name, "png")?;
                    std::fs::write(&f, &b).ok()?;
                    Some(f)
                });
                (file, crate::clips::picture(b))
            }
            Err(_) => (None, false),
        };
        let _ = to.send(r);
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
    });
    from
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crops() {
        // Three by two dots, on a screen left of the first one.
        let all = RECT {
            left: -3,
            top: 10,
            right: 0,
            bottom: 12,
        };
        let px: Vec<u8> = (0..6u8).flat_map(|n| [n, 10 + n, 20 + n, 255]).collect();
        let i = crop(
            &px,
            &all,
            &RECT {
                left: -2,
                top: 11,
                right: 0,
                bottom: 12,
            },
        );
        assert_eq!((i.w, i.h), (2, 1));
        assert_eq!(i.px, [24, 14, 4, 255, 25, 15, 5, 255])
    }
}
