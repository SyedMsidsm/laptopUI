//! Quick settings, Settings and the first start card: what they show and where. What a press does is in desk.rs.
use crate::{bits::Text, gfx::*, setup::Settings, sys::Sys, ui::*, weather::City};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const SUN: &str = "M10 6.6a3.4 3.4 0 1 0 0 6.8a3.4 3.4 0 1 0 0-6.8zM10 2.6v1.6M10 15.8v1.6M2.6 10h1.6M15.8 10h1.6M4.8 4.8l1.1 1.1M14.1 14.1l1.1 1.1M4.8 15.2l1.1-1.1M14.1 5.9l1.1-1.1";
pub const WAVE: &str = "M2.9 8.3a10 10 0 0 1 14.2 0M5.7 11.3a6 6 0 0 1 8.6 0M10 14.9v.1";
pub const CABLE: &str = "M4.6 3.4h10.8a1.4 1.4 0 0 1 1.4 1.4v10.4a1.4 1.4 0 0 1-1.4 1.4H4.6a1.4 1.4 0 0 1-1.4-1.4V4.8a1.4 1.4 0 0 1 1.4-1.4zM6.2 13.4V9.4h1.9V7h3.8v2.4h1.9v4z";
const BLUE: &str = "M6 6.6l7.6 6.6L10 16.4V3.6l3.6 3.2L6 13.4";
const LOCK: &str = "M5.2 9.2h9.6v7H5.2zM7 9.2V6.8a3 3 0 0 1 6 0v2.4";
const BOX: &str = "M6.2 3h7.6A1.2 1.2 0 0 1 15 4.2v11.6a1.2 1.2 0 0 1-1.2 1.2H6.2A1.2 1.2 0 0 1 5 15.8V4.2A1.2 1.2 0 0 1 6.2 3zM10 8.8a2.7 2.7 0 1 0 0 5.4 2.7 2.7 0 0 0 0-5.4zM10 6v.1";
pub const PLANE: &str = "M10 2.6c.8 0 1.2.9 1.2 2v3.2l5.8 3.6V13l-5.8-1.7v3.3l1.7 1.3v1.3L10 16.5l-2.9.7v-1.3l1.7-1.3v-3.3L3 13v-1.6l5.8-3.6V4.6c0-1.1.4-2 1.2-2z";
const MOON: &str = "M16 11.6A6.6 6.6 0 1 1 8.4 4a5.2 5.2 0 0 0 7.6 7.6z";
const EARS: &str = "M4.2 12.6V10a5.8 5.8 0 0 1 11.6 0v2.6M4.2 11.8h1.2a1 1 0 0 1 1 1v2.4a1 1 0 0 1-1 1h-.2a1 1 0 0 1-1-1zM15.8 11.8h-1.2a1 1 0 0 0-1 1v2.4a1 1 0 0 0 1 1h.2a1 1 0 0 0 1-1z";
const MOUSE: &str =
    "M10 3.2a4.2 4.2 0 0 1 4.2 4.2v5.2a4.2 4.2 0 0 1-8.4 0V7.4A4.2 4.2 0 0 1 10 3.2zM10 6.2v2.2";
const PHONE: &str = "M7.6 3h4.8a1.8 1.8 0 0 1 1.8 1.8v10.4a1.8 1.8 0 0 1-1.8 1.8H7.6a1.8 1.8 0 0 1-1.8-1.8V4.8A1.8 1.8 0 0 1 7.6 3zM9.2 14.4h1.6";
const LAPTOP: &str = "M4.6 4.4h10.8v8.2H4.6zM2.6 15.6h14.8";
const SCREEN: &str = "M3 4h14v9H3zM7.6 16.4h4.8M10 13v3.4";
const PLUS: &str = "M10 4.2v11.6M4.2 10h11.6";
const BACK: &str = "M12.4 4.8L7.2 10l5.2 5.2";
pub const GEAR: &str = "M8.72 4.65L8.92 2.88L11.08 2.88L11.28 4.65L12.88 5.31L14.27 4.21L15.79 5.73L14.69 7.12L15.35 8.72L17.12 8.92L17.12 11.08L15.35 11.28L14.69 12.88L15.79 14.27L14.27 15.79L12.88 14.69L11.28 15.35L11.08 17.12L8.92 17.12L8.72 15.35L7.12 14.69L5.73 15.79L4.21 14.27L5.31 12.88L4.65 11.28L2.88 11.08L2.88 8.92L4.65 8.72L5.31 7.12L4.21 5.73L5.73 4.21L7.12 5.31z";
pub fn horn(v: u8) -> &'static str {
    match v {
        0 => "M3 7.9v4.2h2.8L9.6 15.3V4.7L5.8 7.9zM12.8 8l4 4M16.8 8l-4 4",
        1..=50 => "M3 7.9v4.2h2.8L9.6 15.3V4.7L5.8 7.9zM12.5 7.5a3.6 3.6 0 0 1 0 5",
        _ => {
            "M3 7.9v4.2h2.8L9.6 15.3V4.7L5.8 7.9zM12.5 7.5a3.6 3.6 0 0 1 0 5M14.9 5.2a6.8 6.8 0 0 1 0 9.6"
        }
    }
}
pub fn battery(g: &Gfx, x: f32, y: f32, size: f32, full: u8, c: Rgba) {
    g.icon("M4.4 6h8.8a2.4 2.4 0 0 1 2.4 2.4v3.2a2.4 2.4 0 0 1-2.4 2.4H4.4A2.4 2.4 0 0 1 2 11.6V8.4A2.4 2.4 0 0 1 4.4 6zM18 8.7v2.6", x, y, size, 1.5, c, false);
    let k = size / 20.0;
    g.pill(
        Rect::new(
            x + (4.1 - 10.0) * k,
            y - 1.9 * k,
            (9.4 * full as f32 / 100.0).max(1.0) * k,
            3.8 * k,
        ),
        0.9 * k,
        c,
    )
}

pub const OUT: u8 = 0;
pub const WIFI: u8 = 1;
pub const TOOTH: u8 = 2;
pub const MICS: u8 = 3;
pub const APPS: u8 = 4;
pub const SPOT: u8 = 5;
/// The small switches at the end, for Act::Do. The number is their place in `tiles`.
pub const TILE: u8 = 10;
const TALK: &str = "M10 2.8a2.6 2.6 0 0 1 2.6 2.6v4a2.6 2.6 0 0 1-5.2 0v-4A2.6 2.6 0 0 1 10 2.8zM4.8 9.4a5.2 5.2 0 0 0 10.4 0M10 14.6v2.6";
const MIXER: &str = "M5 3v14M10 3v14M15 3v14M3.2 12.4h3.6M8.2 6.8h3.6M13.2 10.8h3.6";
const SPOTS: &str = "M10 9.2v.1M6.9 12.2a4.2 4.2 0 1 1 6.2 0M4.5 14.6a7.6 7.6 0 1 1 11 0M10 12v5";
const LEAF: &str = "M4.4 15.6C3.6 8.6 8 4.2 16 4c.2 8-4.2 12.4-11.6 11.6zM4 16.4L11 9";
const LOUPE: &str =
    "M8.8 3.4a5.4 5.4 0 1 0 0 10.8a5.4 5.4 0 1 0 0-10.8zM12.8 12.8l4 4M6.6 8.8h4.4M8.8 6.6V11";
const LINES: &str = "M4.2 4.6h11.6a1.4 1.4 0 0 1 1.4 1.4v8a1.4 1.4 0 0 1-1.4 1.4H4.2a1.4 1.4 0 0 1-1.4-1.4V6a1.4 1.4 0 0 1 1.4-1.4zM5.8 9h3.4M11 9h3.2M5.8 12h5.4M13 12h1.2";
const SPEAK: &str =
    "M4 5.2h7M4 9.2h5M4 13.2h4M12 9.4a3.4 3.4 0 0 1 0 5.2M14.4 7.2a6.6 6.6 0 0 1 0 9.6";
const TWO: &str = "M2.8 5h9v7h-9zM8.4 14.8h9V8M5 14.8h4.6";
const TV: &str = "M3 5h14v9.4H3zM7.4 17h5.2M6.2 11.4a3 3 0 0 1 3 3M6.2 8.6a5.8 5.8 0 0 1 5.8 5.8";
pub const WIDE: f32 = 380.0;
/// The first start card.
pub const CARD: f32 = 520.0;
#[derive(Default, Clone, Copy, PartialEq)]
pub enum Side {
    #[default]
    Main,
    Settings,
    First,
}
/// The box where you type your city, and the cities it found.
#[derive(Default)]
pub struct Towns {
    text: Text,
    all: Vec<City>,
    at: usize,
    /// Which question is the last one.
    turn: u32,
    typed: bool,
    answer: Answer,
}
#[derive(Default, PartialEq)]
enum Answer {
    #[default]
    None,
    Found,
    Offline,
}
pub enum Typed {
    Nothing,
    Ask(u32, String),
    City(Option<City>),
}
impl Towns {
    fn new(c: Option<&City>) -> Towns {
        Towns {
            text: Text::new(c.map_or("", |c| &c.name), 60),
            ..Default::default()
        }
    }
    /// Back to the city you have.
    pub fn reset(&mut self, c: Option<&City>) -> bool {
        let was = self.typed;
        *self = Towns {
            turn: self.turn + 1,
            ..Towns::new(c)
        };
        was
    }
    pub fn all(&mut self) {
        self.text.key(VK_A, true);
    }
    pub fn char(&mut self, c: char) -> Typed {
        self.text.put(&c.to_string());
        self.changed()
    }
    fn changed(&mut self) -> Typed {
        self.typed = true;
        self.turn += 1;
        self.at = 0;
        self.answer = Answer::None;
        let t = self.text.s.trim();
        // The service answers from two letters on.
        if t.chars().count() < 2 {
            self.all.clear();
            return Typed::Nothing;
        }
        Typed::Ask(self.turn, t.into())
    }
    pub fn answer(&mut self, turn: u32, all: Option<Vec<City>>) {
        if turn == self.turn && self.typed {
            self.answer = if all.is_some() {
                Answer::Found
            } else {
                Answer::Offline
            };
            self.all = all.unwrap_or_default()
        }
    }
    pub fn pick(&self, i: usize) -> Typed {
        self.all
            .get(i)
            .map_or(Typed::Nothing, |c| Typed::City(Some(c.clone())))
    }
    /// None: this key is not for the box.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> Option<Typed> {
        let n = self.all.len();
        match k {
            VK_DOWN | VK_UP if n > 0 => {
                self.at = (self.at + if k == VK_DOWN { 1 } else { n - 1 }) % n;
                Some(Typed::Nothing)
            }
            VK_RETURN if n > 0 => Some(self.pick(self.at)),
            VK_RETURN if self.typed && self.text.s.trim().is_empty() => Some(Typed::City(None)),
            _ => {
                let old = self.text.s.clone();
                if !self.text.key(k, ctrl) {
                    return None;
                }
                Some(if self.text.s == old {
                    Typed::Nothing
                } else {
                    self.changed()
                })
            }
        }
    }
    pub fn blink(&self) -> std::time::Instant {
        self.text.blink()
    }
}
#[derive(Default)]
pub struct Quick {
    pub side: Side,
    pub towns: Towns,
    /// The first start card: start with Windows, once you press Start Quanta.
    pub auto: bool,
    pub list: Option<u8>,
    pub ask: Option<String>,
    pub pw: String,
    pub bad: String,
    pub sure: bool,
    pub scroll: f32,
    /// What plays now.
    pub song: Option<crate::playing::Song>,
}
pub struct Facts<'a> {
    pub sys: &'a Sys,
    pub vol: Option<u8>,
    pub battery: Option<(u8, bool, Option<u32>)>,
    pub night: bool,
    pub air: bool,
    pub set: &'a Settings,
    /// Quanta starts with Windows.
    pub auto: bool,
    /// Wallpaper Engine is running.
    pub wall: bool,
}
struct Row {
    icon: &'static str,
    name: String,
    note: &'static str,
    on: bool,
}

impl Quick {
    pub fn page(side: Side, set: &Settings) -> Quick {
        Quick {
            side,
            towns: Towns::new(set.city.as_ref()),
            auto: true,
            ..Default::default()
        }
    }
    /// The mouse goes into the box, or leaves it. True: it is in the box now.
    pub fn press(
        &mut self,
        g: &Gfx,
        hit: Option<&Item>,
        x: f32,
        was: bool,
        set: &Settings,
    ) -> bool {
        match hit {
            Some(i) if i.act == Act::City => {
                if was {
                    self.towns.text.press(g, inside(i.r), 13.5, 400, x)
                } else {
                    self.towns.all()
                }
                return true;
            }
            Some(i) if matches!(i.act, Act::Town(_)) => {}
            _ => {
                self.towns.reset(set.city.as_ref());
            }
        }
        false
    }
    fn on(l: u8, f: &Facts) -> bool {
        match l {
            OUT => true,
            WIFI => f.sys.wifi == Some(true),
            TOOTH => f.sys.blue == Some(true),
            SPOT => f.sys.spot.as_ref().is_some_and(|s| s.on),
            _ => true,
        }
    }
    fn lines(f: &Facts) -> Vec<u8> {
        let mut v = vec![];
        if !f.sys.outs.is_empty() {
            v.push(OUT)
        }
        if !f.sys.voices.is_empty() {
            v.push(APPS)
        }
        if !f.sys.mics.is_empty() {
            v.push(MICS)
        }
        if f.sys.wifi.is_some() {
            v.push(WIFI)
        }
        if f.sys.blue.is_some() {
            v.push(TOOTH)
        }
        if f.sys.spot.is_some() {
            v.push(SPOT)
        }
        v
    }
    fn rows(l: u8, f: &Facts) -> Vec<Row> {
        let s = f.sys;
        match l {
            APPS => s
                .voices
                .iter()
                .map(|v| Row {
                    icon: MIXER,
                    name: v.name.clone(),
                    note: "",
                    on: false,
                })
                .collect(),
            SPOT => s
                .spot
                .iter()
                .flat_map(|s| {
                    [
                        (WAVE, format!("Name: {}", s.name)),
                        (LOCK, format!("Password: {}", s.key)),
                    ]
                })
                .map(|(icon, name)| Row {
                    icon,
                    name,
                    note: "Copy",
                    on: false,
                })
                .collect(),
            OUT | MICS => (if l == OUT { &s.outs } else { &s.mics })
                .iter()
                .map(|o| Row {
                    icon: match o.kind {
                        _ if l == MICS => TALK,
                        1 => LAPTOP,
                        3 | 5 => EARS,
                        9 => SCREEN,
                        _ => BOX,
                    },
                    name: o.name.clone(),
                    note: if o.used { "In use" } else { "" },
                    on: o.used,
                })
                .collect(),
            WIFI if s.hidden => vec![Row {
                icon: WAVE,
                name: "Windows hides the list".into(),
                note: "Turn on Location",
                on: false,
            }],
            WIFI => s
                .nets
                .iter()
                .map(|n| Row {
                    icon: if n.lock { LOCK } else { WAVE },
                    name: n.name.clone(),
                    note: if n.used {
                        "Connected"
                    } else if s.joining.as_ref() == Some(&n.name) {
                        "Connecting"
                    } else if n.lock {
                        ""
                    } else {
                        "No password"
                    },
                    on: n.used,
                })
                .collect(),
            _ => s
                .devices
                .iter()
                .map(|d| Row {
                    icon: match d.kind {
                        4 => EARS,
                        5 => MOUSE,
                        2 => PHONE,
                        _ => BLUE,
                    },
                    name: d.name.clone(),
                    note: if d.on { "Connected" } else { "" },
                    on: d.on,
                })
                .collect(),
        }
    }
    fn note(l: u8, f: &Facts) -> String {
        let s = f.sys;
        match l {
            APPS => match s.voices.len() {
                1 => "1 app".into(),
                n => format!("{n} apps"),
            },
            OUT | MICS => (if l == OUT { &s.outs } else { &s.mics })
                .iter()
                .find(|o| o.used)
                .map_or("Nothing in use".into(), |o| o.name.clone()),
            _ if !Self::on(l, f) => "Off".into(),
            SPOT => match s.spot.as_ref().map_or(0, |s| s.guests) {
                0 => "On, nobody connected".into(),
                1 => "1 device connected".into(),
                n => format!("{n} devices connected"),
            },
            WIFI => match (&s.joining, &s.net) {
                (Some(j), _) => format!("Connecting to {j}"),
                (_, Some(n)) => n.clone(),
                _ => "Not connected".into(),
            },
            _ => {
                let v: Vec<_> = s
                    .devices
                    .iter()
                    .filter(|d| d.on)
                    .map(|d| d.name.as_str())
                    .collect();
                if v.is_empty() {
                    "Nothing connected".into()
                } else {
                    v.join(", ")
                }
            }
        }
    }
    fn open(&self, l: u8, f: &Facts) -> bool {
        self.list == Some(l) && Self::on(l, f)
    }
    fn list_height(&self, l: u8, f: &Facts) -> f32 {
        if !self.open(l, f) {
            return 0.0;
        }
        let ask = l == WIFI
            && self
                .ask
                .as_ref()
                .is_some_and(|a| f.sys.nets.iter().any(|n| n.name == *a));
        10.0 + 42.0 * (Self::rows(l, f).len() + (l == TOOTH) as usize) as f32
            + if ask { 104.0 } else { 0.0 }
    }
    fn head(&self, f: &Facts) -> f32 {
        let song = if self.song.is_some() { 38.0 } else { 0.0 };
        20.0 + song + 48.0 * (f.sys.bright.is_some() as u8 + f.vol.is_some() as u8) as f32
    }
    fn body(&self, f: &Facts) -> f32 {
        21.0 + 54.0 * Self::tiles(f).len().div_ceil(2) as f32
            + Self::lines(f)
                .iter()
                .map(|l| 60.0 + self.list_height(*l, f))
                .sum::<f32>()
    }
    pub fn height(&self, f: &Facts, most: f32) -> f32 {
        match self.side {
            Side::Main => (self.head(f) + self.body(f) + 57.0).min(most),
            Side::Settings => 64.0 + CITY + 7.0 * FLIP + self.wall(f) + self.end() + 10.0,
            Side::First => TITLE + CITY + 5.0 * FLIP + self.wall(f) + 98.0,
        }
    }
    fn wall(&self, f: &Facts) -> f32 {
        match (f.wall, self.side) {
            (false, _) => 0.0,
            (_, Side::First) => 71.0,
            _ => 91.0,
        }
    }
    fn end(&self) -> f32 {
        if self.sure { 141.0 } else { 67.0 }
    }
    pub fn scroll(&mut self, by: f32, f: &Facts, most: f32) {
        let over = (self.head(f) + self.body(f) + 57.0 - most).max(0.0);
        self.scroll = (self.scroll + by).clamp(0.0, over)
    }

    /// Draws into a panel whose top left corner is x, y.
    pub fn paint(&self, p: &mut Page, f: &Facts, r: Rect, typing: bool) {
        let g = p.g;
        let (x, y, h) = (r.x, r.y, r.h);
        match self.side {
            Side::Main => {}
            Side::Settings => return self.paint_settings(p, f, x, y, typing),
            Side::First => return self.paint_first(p, f, r, typing),
        }
        let mut at = y + 12.0;
        if let Some(b) = f.sys.bright {
            g.icon(SUN, x + 32.0, at + 24.0, 22.0, 1.5, (SOFT, 1.0), false);
            self.bar(p, Act::Bright, "Brightness", b, x, at);
            at += 48.0
        }
        if let Some(v) = f.vol {
            let c = p.round_button(
                Act::Mute,
                x + 12.0,
                at + 4.0,
                if v > 0 { "Mute" } else { "Sound on" },
            );
            g.icon(horn(v), x + 32.0, at + 24.0, 22.0, 1.5, (c, 1.0), false);
            self.bar(p, Act::Volume, "Volume", v, x, at);
            at += 48.0
        }
        if let Some(s) = &self.song {
            crate::desk::more::draw_song(p, s, Rect::new(x + 2.0, at, WIDE - 2.0, 40.0))
        }
        let top = y + self.head(f);
        let foot = y + h - 57.0;
        g.fill(Rect::new(x + 1.0, top, WIDE - 2.0, 1.0), (WHITE, 0.08));
        let r = Rect::new(x, top + 1.0, WIDE, foot - top - 1.0);
        p.clip = Some(r);
        unsafe {
            g.dc.PushAxisAlignedClip(
                &r.d2d(),
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            )
        }
        let mut at = top + 7.0 - self.scroll;
        for l in Self::lines(f) {
            self.line(p, f, l, x, at);
            at += 60.0;
            if self.open(l, f) {
                at = self.rows_at(p, f, l, x, at)
            }
        }
        for (i, (act, name, icon, on)) in Self::tiles(f).into_iter().enumerate() {
            let r = Rect::new(
                x + 12.0 + (i % 2) as f32 * 178.0,
                at + 6.0 + (i / 2) as f32 * 54.0,
                170.0,
                48.0,
            );
            // Two of them open something and have no light.
            let opens = matches!(act, Act::Do(TILE, 1 | 2));
            let l = p.item(
                act,
                r,
                name,
                if opens {
                    Kind::Button
                } else {
                    Kind::Switch(on)
                },
            );
            p.light(r, 12.0, if on { 1.0 } else { l });
            let c = if on { WHITE } else { SOFT };
            g.icon(icon, r.x + 20.5, r.y + 24.0, 21.0, 1.5, (c, 1.0), false);
            g.text(
                name,
                Rect::new(r.x + 41.0, r.y, 106.0, 48.0),
                13.5,
                400,
                Align::Left,
                (c, 1.0),
            );
            if opens {
                continue;
            }
            g.dot(
                r.x + 154.0,
                r.y + 24.0,
                4.0,
                (if on { GREEN } else { 0x5A6164 }, 1.0),
            );
        }
        unsafe { g.dc.PopAxisAlignedClip() };
        p.clip = None;
        g.fill(Rect::new(x + 1.0, foot, WIDE - 2.0, 1.0), (WHITE, 0.08));
        let words = match f.battery {
            Some((n, plug, left)) => {
                battery(g, x + 32.0, foot + 29.0, 22.0, n, (SOFT, 1.0));
                match (plug, left) {
                    (true, _) if n >= 99 => "Full, plugged in".into(),
                    (true, _) => format!("{n}%, charging"),
                    (_, Some(s)) => format!("{n}%, about {} left", length(s)),
                    _ => format!("{n}%"),
                }
            }
            None => "Plugged in".into(),
        };
        g.text(
            &words,
            Rect::new(
                x + if f.battery.is_some() { 55.0 } else { 21.0 },
                foot,
                250.0,
                57.0,
            ),
            13.5,
            400,
            Align::Left,
            (SOFT, 1.0),
        );
        let l = p.round_button(Act::Gear, x + WIDE - 52.0, foot + 9.0, "Settings");
        let (gx, gy) = (x + WIDE - 32.0, foot + 29.0);
        g.icon(GEAR, gx, gy, 23.0, 1.4, (l, 1.0), false);
        let lit = p.flow.at(
            "hub".into(),
            (p.hover == Some(Act::Gear)) as u8 as f32,
            120.0,
        );
        g.dot(gx, gy, 1.5, (mix(l, GREEN, lit), 1.0));
    }
    fn tiles(f: &Facts) -> Vec<(Act, &'static str, &'static str, bool)> {
        let h = f.sys.helpers;
        let mut v = vec![
            (Act::Air, "Airplane mode", PLANE, f.air),
            (Act::Night, "Night light", MOON, f.night),
        ];
        if let Some(on) = f.sys.saver {
            v.push((Act::Do(TILE, 0), "Battery saver", LEAF, on))
        }
        v.extend([
            (Act::Do(TILE, 1), "Second screen", TWO, false),
            (Act::Do(TILE, 2), "Show on a TV", TV, false),
            (Act::Do(TILE, 3), "Magnifier", LOUPE, h[0]),
            (Act::Do(TILE, 4), "Live captions", LINES, h[1]),
            (Act::Do(TILE, 5), "Read aloud", SPEAK, h[2]),
        ]);
        v
    }
    fn bar(&self, p: &mut Page, act: Act, name: &str, v: u8, x: f32, y: f32) {
        p.slider(
            act,
            Rect::new(x + 60.0, y + 4.0, 254.0, 40.0),
            name,
            v,
            GREEN,
        );
        p.g.text(
            &v.to_string(),
            Rect::new(x + 322.0, y, 38.0, 48.0),
            13.5,
            400,
            Align::Right,
            (DIM, 1.0),
        )
    }
    fn line(&self, p: &mut Page, f: &Facts, l: u8, x: f32, y: f32) {
        let (name, icon) = match l {
            OUT => ("Sound output", BOX),
            WIFI => ("Wi-Fi", WAVE),
            APPS => ("Volume of each app", MIXER),
            MICS => ("Microphone", TALK),
            SPOT => ("Hotspot", SPOTS),
            _ => ("Bluetooth", BLUE),
        };
        let switch = matches!(l, WIFI | TOOTH | SPOT);
        let (on, open, note, g) = (Self::on(l, f), self.open(l, f), Self::note(l, f), p.g);
        let r = Rect::new(x + 11.0, y + 4.0, if !switch { 349.0 } else { 297.0 }, 52.0);
        let lit = p.item(Act::List(l), r, &format!("{name}, {note}"), Kind::Button);
        p.light(r, 12.0, if open { 1.0 } else { lit });
        g.icon(
            icon,
            r.x + 21.0,
            r.y + 26.0,
            22.0,
            1.5,
            (if on { INK } else { REST }, 1.0),
            false,
        );
        let w = r.w - 44.0 - 36.0;
        g.text(
            name,
            Rect::new(r.x + 44.0, r.y + 7.5, w, 19.0),
            13.5,
            400,
            Align::Left,
            (INK, 1.0),
        );
        g.text(
            &note,
            Rect::new(r.x + 44.0, r.y + 26.5, w, 18.0),
            12.5,
            400,
            Align::Left,
            (DIM, 1.0),
        );
        let t = ease(
            [0.2, 0.0, 0.0, 1.0],
            p.flow.at(format!("turn{l}"), open as u8 as f32, 160.0),
        );
        let (s, c) = (t * std::f32::consts::PI).sin_cos();
        g.with(
            windows_numerics::Matrix3x2 {
                M11: c,
                M12: s,
                M21: -s,
                M22: c,
                M31: r.x + r.w - 18.0,
                M32: r.y + 26.0,
            },
            || {
                g.icon(
                    "M5.2 7.6L10 12.4l4.8-4.8",
                    0.0,
                    0.0,
                    16.0,
                    1.7,
                    (DIM, 1.0),
                    false,
                )
            },
        );
        if switch {
            p.switch(Act::Flip(l), x + 316.0, y + 17.0, name, on, GREEN)
        }
    }
    fn row(p: &mut Page, act: Act, r: &Row, x: f32, y: f32) {
        let b = Rect::new(x + 12.0, y, 348.0, 42.0);
        let l = p.item(
            act,
            b,
            &if r.note.is_empty() {
                r.name.clone()
            } else {
                format!("{}, {}", r.name, r.note)
            },
            Kind::Button,
        );
        let l = if r.on { 1.0 } else { l };
        p.light(b, 10.0, l);
        let c = (mix(SOFT, WHITE, l), 1.0);
        let note = if r.note.is_empty() {
            0.0
        } else {
            p.g.width(r.note, 12.5, 400) + 12.0
        };
        p.g.icon(r.icon, b.x + 21.5, y + 21.0, 19.0, 1.5, c, false);
        p.g.text(
            &r.name,
            Rect::new(b.x + 43.0, y, b.w - 55.0 - note, 42.0),
            13.5,
            400,
            Align::Left,
            c,
        );
        p.g.text(
            r.note,
            Rect::new(b.x, y, b.w - 12.0, 42.0),
            12.5,
            400,
            Align::Right,
            (DIM, 1.0),
        );
    }
    fn rows_at(&self, p: &mut Page, f: &Facts, l: u8, x: f32, y: f32) -> f32 {
        let (g, mut at) = (p.g, y + 2.0);
        if l == APPS {
            for (i, v) in f.sys.voices.iter().enumerate() {
                let b = Rect::new(x + 32.0, at, 112.0, 42.0);
                g.text(&v.name, b, 13.0, 400, Align::Left, (SOFT, 1.0));
                p.slider(
                    Act::Loud(i),
                    Rect::new(x + 154.0, at + 1.0, 160.0, 40.0),
                    &v.name,
                    v.v,
                    GREEN,
                );
                let n = Rect::new(x + 322.0, at, 38.0, 42.0);
                g.text(&v.v.to_string(), n, 13.0, 400, Align::Right, (DIM, 1.0));
                at += 42.0
            }
            return at + 8.0;
        }
        for (i, r) in Self::rows(l, f).iter().enumerate() {
            Self::row(p, Act::Pick(l, i), r, x, at);
            at += 42.0;
            if l == WIFI && self.ask.as_deref() == Some(r.name.as_str()) {
                let b = Rect::new(x + 24.0, at + 6.0, 324.0, 42.0);
                p.item(
                    Act::Key,
                    b,
                    &format!("Password for {}", r.name),
                    Kind::Field,
                );
                g.pill(b, 12.0, (0x1B1F20, 1.0));
                g.frame(b, 12.0, 1.0, (WHITE, 0.16));
                let dots = "•".repeat(self.pw.chars().count());
                let inside = Rect::new(b.x + 13.0, b.y, b.w - 26.0, 42.0);
                let w = g.width(&dots, 15.0, 400).min(inside.w);
                g.clip(inside, || {
                    if dots.is_empty() {
                        g.text(
                            "Wi-Fi password",
                            inside,
                            13.5,
                            400,
                            Align::Left,
                            (REST, 1.0),
                        )
                    } else {
                        g.text(
                            &dots,
                            Rect::new(inside.x + w - g.width(&dots, 15.0, 400), b.y, 2000.0, 42.0),
                            15.0,
                            400,
                            Align::Left,
                            (INK, 1.0),
                        )
                    }
                });
                g.fill(
                    Rect::new(inside.x + w + 0.5, b.y + 12.0, 1.0, 18.0),
                    (INK, 1.0),
                );
                g.words(
                    &self.bad,
                    x + 24.0,
                    at + 58.0,
                    152.0,
                    12.5,
                    400,
                    (SOFT, 1.0),
                );
                p.button(
                    Act::Cancel,
                    Rect::new(x + 180.0, at + 56.0, 74.0, 36.0),
                    "Cancel",
                    false,
                );
                p.button(
                    Act::Join,
                    Rect::new(x + 262.0, at + 56.0, 86.0, 36.0),
                    "Connect",
                    true,
                );
                at += 104.0;
            }
        }
        if l == TOOTH {
            Self::row(
                p,
                Act::AddDevice,
                &Row {
                    icon: PLUS,
                    name: "Add a device".into(),
                    note: "Windows settings",
                    on: false,
                },
                x,
                at,
            );
            at += 42.0
        }
        at + 8.0
    }
    fn paint_settings(&self, p: &mut Page, f: &Facts, x: f32, y: f32, typing: bool) {
        let g = p.g;
        let c = p.round_button(Act::Back, x + 12.0, y + 12.0, "Back to quick settings");
        g.icon(BACK, x + 32.0, y + 32.0, 20.0, 1.6, (c, 1.0), false);
        g.text(
            "Settings",
            Rect::new(x + 56.0, y, 260.0, 64.0),
            20.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        let (x, w, top) = (x + 24.0, WIDE - 48.0, y + 64.0);
        let at = self.paint_rest(p, f, x, w, top, typing);
        g.fill(Rect::new(x, at, w, 1.0), (WHITE, 0.08));
        if self.sure {
            g.words(
                "Turn off Quanta? Your Windows taskbar, keys and pointer come back. The clipboard stops saving until you start Quanta again.",
                x,
                at + 15.0,
                w,
                13.5,
                400,
                (INK, 1.0),
            );
            p.button(
                Act::Stay,
                Rect::new(x + w - 162.0, at + 90.0, 74.0, 36.0),
                "Cancel",
                false,
            );
            p.button(
                Act::TurnOff,
                Rect::new(x + w - 80.0, at + 90.0, 80.0, 36.0),
                "Turn off",
                true,
            );
        } else {
            g.text(
                "Quanta is on",
                Rect::new(x, at + 16.0, 220.0, 36.0),
                13.5,
                400,
                Align::Left,
                (INK, 1.0),
            );
            p.button(
                Act::AskOff,
                Rect::new(x + w - 80.0, at + 16.0, 80.0, 36.0),
                "Turn off",
                false,
            );
        }
        self.paint_towns(p, x, w, top)
    }
    fn paint_first(&self, p: &mut Page, f: &Facts, r: Rect, typing: bool) {
        let g = p.g;
        let (x, w) = (r.x + 40.0, r.w - 80.0);
        g.at(2.3, x, r.y + 40.0, || {
            g.icon("M12.02 17.43A7.7 7.7 0 1 1 17.43 12.02A3.85 3.85 0 0 0 16.2 11.36A5.33 5.33 0 1 0 11.36 16.2A3.85 3.85 0 0 0 12.02 17.43Z", 10.0, 10.0, 20.0, 0.0, (INK, 1.0), true);
            g.dot(15.03, 15.03, 2.67, (GREEN, 1.0))
        });
        g.text(
            "Welcome to Quanta",
            Rect::new(x, r.y + 104.0, w, 36.0),
            26.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        g.lines(
            "Your Windows taskbar hides while Quanta runs. Turn Quanta off and everything is back as it was.",
            Rect::new(x, r.y + 148.0, w - 20.0, 50.0),
            14.5,
            23.0,
            (SOFT, 1.0),
        );
        let top = r.y + TITLE;
        self.paint_rest(p, f, x, w, top, typing);
        p.button(
            Act::Begin,
            Rect::new(x, r.y + r.h - 80.0, w, 46.0),
            "Start Quanta",
            true,
        );
        self.paint_towns(p, x, w, top)
    }
    /// What Settings and the first start share. Gives where it ends.
    fn paint_rest(&self, p: &mut Page, f: &Facts, x: f32, w: f32, y: f32, typing: bool) -> f32 {
        let g = p.g;
        let line = |y: f32| g.fill(Rect::new(x, y, w, 1.0), (WHITE, 0.08));
        let words = |t: &str, y: f32, size: f32, c| {
            g.text(
                t,
                Rect::new(x, y, w, 20.0),
                size,
                400,
                Align::Left,
                (c, 1.0),
            )
        };
        let t = &self.towns;
        line(y);
        words("Your city, for the weather", y + 14.0, 13.5, INK);
        let b = Rect::new(x, y + 43.0, w, 42.0);
        let l = p.item(Act::City, b, "Your city, for the weather", Kind::Text);
        g.pill(b, 12.0, (0x1B1F20, 1.0));
        g.frame(
            b,
            12.0,
            1.0,
            (WHITE, if typing { 0.4 } else { 0.16 + 0.1 * l }),
        );
        if t.text.s.is_empty() {
            g.text(
                "Type your city",
                inside(b),
                13.5,
                400,
                Align::Left,
                (REST, 1.0),
            )
        }
        t.text.paint(g, inside(b), 13.5, 400, typing, GREEN);
        let none = f.set.city.is_none();
        let note = if t.typed && t.answer == Answer::Offline {
            "No answer from the internet. Try again in a moment."
        } else if t.typed && t.answer == Answer::Found && t.all.is_empty() {
            "No city with this name. Try the nearest big city."
        } else if t.typed && t.text.s.trim().is_empty() && !none {
            "Press Enter to show no weather."
        } else if self.side == Side::First && none && !t.typed {
            "You can leave this empty. Then the strip shows no weather."
        } else {
            "Weather from Open-Meteo. Only this place is sent."
        };
        words(note, y + 92.0, 12.5, DIM);
        let mut y = y + CITY;
        let first = self.side == Side::First;
        for (act, name, note, on) in [
            (
                Act::Auto,
                "Start with Windows",
                "Quanta opens by itself when you sign in.",
                if first { self.auto } else { f.auto },
            ),
            (
                Act::Whole,
                "Search the whole laptop",
                if f.set.whole {
                    "Start finds every file name on the laptop."
                } else {
                    "Off: Start finds only your own files."
                },
                f.set.whole,
            ),
            (
                Act::Do(CARDS, 0),
                "Notifications as Quanta cards",
                "Windows' own cards stay quiet meanwhile.",
                f.set.cards,
            ),
            (
                Act::Do(LOCKED, 0),
                "Lock page with stars",
                "Switch it off and your own picture comes back.",
                f.set.lock,
            ),
            (
                Act::Do(PAINTED, 0),
                "Green in Windows' own windows",
                "Switch it off and your old colour comes back.",
                f.set.green,
            ),
            (
                Act::Do(RECENT, 0),
                "Recent files in Start",
                "The last files you opened, under your pinned apps.",
                f.set.recent,
            ),
        ] {
            // The first card has only what you should choose at the start.
            if first && act == Act::Do(RECENT, 0) {
                continue;
            }
            line(y);
            words(name, y + 10.0, 13.5, INK);
            words(note, y + 31.0, 12.5, DIM);
            p.switch(act, x + w - 44.0, y + 18.0, name, on, GREEN);
            y += FLIP
        }
        if !first {
            line(y);
            words("Live cards", y + 10.0, 13.5, INK);
            words("On your desktop.", y + 31.0, 12.5, DIM);
            let mut right = x + w;
            for (i, name) in crate::live::NAMES.into_iter().enumerate().rev() {
                let (on, wide) = (f.set.live[i], g.width(name, 12.5, 400) + 32.0);
                right -= wide;
                let r = Rect::new(right, y + 16.0, wide, 30.0);
                right -= 6.0;
                let l = p.item(Act::Do(LIVE, i), r, &format!("{name} card"), Kind::Switch(on));
                g.pill(r, 10.0, (WHITE, if on { 0.13 } else { 0.03 } + 0.06 * l));
                g.frame(r, 10.0, 1.0, (WHITE, 0.12));
                g.dot(r.x + 12.0, r.y + 15.0, 2.6, if on { (GREEN, 1.0) } else { (WHITE, 0.25) });
                let c = if on { INK } else { DIM };
                g.text(name, Rect::new(r.x + 20.0, r.y, wide - 20.0, 30.0), 12.5, 400, Align::Left, (c, 1.0))
            }
            y += FLIP
        }
        if f.wall {
            line(y);
            g.icon(
                "M10 2.8a7.2 7.2 0 1 0 0 14.4a7.2 7.2 0 1 0 0-14.4zM10 6.2v4.6M10 13.6v.1",
                x + 10.0,
                y + 25.0,
                20.0,
                1.5,
                (SOFT, 1.0),
                false,
            );
            g.lines(
                "Wallpaper Engine is running. Please close it, so your laptop does not move two backgrounds.",
                Rect::new(x + 32.0, y + 15.0, w - 32.0, 62.0),
                13.5,
                20.0,
                (SOFT, 1.0),
            );
            y += self.wall(f)
        }
        y
    }
    /// The cities it found, above what stands below the box.
    fn paint_towns(&self, p: &mut Page, x: f32, w: f32, y: f32) {
        let (g, t) = (p.g, &self.towns);
        if t.all.is_empty() {
            return;
        }
        let r = Rect::new(x, y + 89.0, w, 10.0 + 42.0 * t.all.len() as f32);
        for i in 0..8 {
            let s = i as f32 * 2.2;
            g.pill(
                Rect::new(r.x - s, r.y - s + 6.0, r.w + 2.0 * s, r.h + 2.0 * s),
                13.0 + s,
                (0, 0.05),
            )
        }
        g.pill(r, 13.0, (0x262B2D, 1.0));
        g.frame(r, 13.0, 1.0, (WHITE, 0.12));
        // What lies under it cannot be used.
        p.items
            .retain(|i| i.r.y + i.r.h <= r.y || i.r.y >= r.y + r.h);
        for (i, c) in t.all.iter().enumerate() {
            let b = Rect::new(x + 5.0, r.y + 5.0 + i as f32 * 42.0, w - 10.0, 42.0);
            let l = p.item(
                Act::Town(i),
                b,
                &format!("{}, {}", c.name, c.land),
                Kind::Button,
            );
            p.light(b, 9.0, if i == t.at { 1.0 } else { l });
            let n = (g.width(&c.name, 13.5, 400) + 2.0).min(w * 0.6);
            g.text(
                &c.name,
                Rect::new(b.x + 10.0, b.y, n, 42.0),
                13.5,
                400,
                Align::Left,
                (INK, 1.0),
            );
            g.text(
                &c.land,
                Rect::new(b.x + 22.0 + n, b.y, b.w - 34.0 - n, 42.0),
                12.5,
                400,
                Align::Right,
                (DIM, 1.0),
            )
        }
    }
}
const TITLE: f32 = 216.0;
const CITY: f32 = 126.0;
const FLIP: f32 = 62.0;
/// Switches of their own for Act::Do.
pub const CARDS: u8 = 1;
pub const LOCKED: u8 = 2;
pub const PAINTED: u8 = 3;
pub const RECENT: u8 = 4;
pub const LIVE: u8 = 5;
fn inside(b: Rect) -> Rect {
    Rect::new(b.x + 13.0, b.y, b.w - 26.0, b.h)
}
fn length(s: u32) -> String {
    let m = (s + 30) / 60;
    if m < 60 {
        return format!("{} minutes", m.max(1));
    }
    let h = (m + 30) / 60;
    if h == 1 {
        "1 hour".into()
    } else {
        format!("{h} hours")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn heights() {
        let sys = Sys {
            bright: Some(50),
            wifi: Some(true),
            blue: Some(false),
            outs: vec![crate::sys::Out {
                id: "a".into(),
                name: "Speakers".into(),
                kind: 1,
                used: true,
            }],
            ..Default::default()
        };
        let f = Facts {
            sys: &sys,
            vol: Some(10),
            battery: None,
            night: false,
            air: false,
            set: &Settings::load(),
            auto: false,
            wall: false,
        };
        let mut q = Quick::default();
        assert_eq!(q.height(&f, 840.0), 590.0);
        q.list = Some(OUT);
        assert_eq!(q.height(&f, 840.0), 642.0);
        q.list = Some(TOOTH);
        assert_eq!(q.height(&f, 840.0), 590.0);
        assert_eq!(q.height(&f, 300.0), 300.0);
        q.scroll(999.0, &f, 300.0);
        assert_eq!(q.scroll, 290.0);
        assert_eq!(
            (length(200), length(3600), length(14000)),
            ("3 minutes".into(), "1 hour".into(), "4 hours".into())
        );
    }
    #[test]
    fn typing_a_city() {
        let c = |n: &str| City::new(n, "", 1.0, 2.0).unwrap();
        let mut t = Towns::new(Some(&c("London")));
        t.all();
        assert!(matches!(t.char('P'), Typed::Nothing));
        let Typed::Ask(n, w) = t.char('a') else {
            panic!()
        };
        assert_eq!(w, "Pa");
        t.answer(n - 1, Some(vec![c("Old")]));
        assert!(t.all.is_empty());
        t.answer(n, Some(vec![c("Paris"), c("Palermo")]));
        t.key(VK_DOWN, false);
        assert!(
            matches!(t.key(VK_RETURN, false), Some(Typed::City(Some(x))) if x.name == "Palermo")
        );
        t.all();
        t.key(VK_BACK, false);
        assert!(matches!(t.key(VK_RETURN, false), Some(Typed::City(None))));
        assert!(t.reset(None) && !t.reset(None) && t.key(VK_RETURN, false).is_none());
    }
}
