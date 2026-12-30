//! What all the smaller panels share. Each one says where it stands, draws itself, and answers with what it wants done; desk.rs does that.
use crate::{apps::Apps, gfx::*, start::Kit, ui::*};
use std::{path::PathBuf, time::Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

pub enum Want {
    Close,
    /// Closes too, but another window comes to the front by itself.
    Gone,
    /// Opens something, and the panel goes.
    Open(PathBuf),
    /// A program, what it gets on its line, and its folder.
    Run(String, String, String),
    /// The keyboard goes there.
    Focus(Act),
    /// Typed into the window you came from.
    Type(String),
    /// The same as this key in keys.rs.
    Key(usize),
    /// Start, with its power menu.
    Power,
    /// The screens changed: do you see it?
    Ask,
    /// Windows' own list of screens without a cable.
    Cast,
    Mail(crate::notify::Ask),
    /// Another background. And: it follows the time of day, it stands still on battery.
    Scene(u8),
    Moves(bool, bool),
    // The menu of a logo
    Strip {
        key: String,
        name: String,
        open: String,
    },
    Shut(Vec<isize>),
    Kill(Vec<isize>),
    /// SC_MAXIMIZE and the like.
    Window(isize, u32),
}
pub trait Sheet {
    fn name(&self) -> String;
    /// Where it stands on a screen of this size.
    fn place(&self, w: f32, h: f32) -> Rect;
    fn paint(&mut self, p: &mut Page, r: Rect, kit: &Kit);
    fn act(&mut self, a: &Act) -> Vec<Want>;
    /// None: the key means what it means everywhere, Tab and arrows move, Enter chooses.
    fn key(&mut self, _k: VIRTUAL_KEY, _extra: bool, _at: Option<&Act>) -> Option<Vec<Want>> {
        None
    }
    fn char(&mut self, _c: char) {}
    fn press(&mut self, _g: &Gfx, _hit: Option<&Item>, _x: f32, _y: f32) {}
    fn wheel(&mut self, _n: f32) {}
    /// Esc. True: there was something to go back to.
    fn back(&mut self) -> bool {
        false
    }
    /// How far down the screen it grows from: the thing you clicked.
    fn from(&self, r: &Rect) -> f32 {
        r.y + r.h / 2.0
    }
    /// Where the keyboard starts.
    fn first(&self) -> Option<Act> {
        None
    }
    fn wake(&self) -> Option<Instant> {
        None
    }
    fn moving(&self) -> bool {
        false
    }
}

// ---- The menu of a logo, and of a window's picture
#[derive(Clone)]
enum Do {
    One(crate::jump::Entry),
    New(PathBuf),
    Strip,
    Shut,
    Ask,
    Kill,
    Back,
    Window(isize, u32),
    Key(usize),
    Power,
}
struct Row {
    name: String,
    act: Do,
    /// A line above it.
    line: bool,
    /// A file or an app: its picture stands before the name.
    pic: Option<String>,
}
pub struct Menu {
    title: String,
    rows: Vec<Row>,
    y: f32,
    x: f32,
    key: String,
    open: String,
    wins: Vec<isize>,
    /// The first page, while it asks whether to end the app.
    was: Option<Vec<Row>>,
    note: &'static str,
}
const WIDE: f32 = 264.0;
const HIGH: f32 = 34.0;
impl Menu {
    /// `y`: the middle of the logo.
    pub fn logo(apps: &Apps, key: &str, id: &str, new: PathBuf, y: f32) -> Option<Menu> {
        let a = apps.list.iter().find(|a| a.key == key)?;
        let own = crate::start::own(key);
        let row = |name: &str, act, line| Row {
            name: name.into(),
            act,
            line,
            pic: None,
        };
        let mut rows = vec![];
        let (tasks, files) = if own || id.is_empty() {
            Default::default()
        } else {
            crate::jump::list(id)
        };
        for (i, e) in tasks.into_iter().enumerate() {
            rows.push(Row {
                name: e.name.clone(),
                line: i == 0,
                pic: None,
                act: Do::One(e),
            })
        }
        for (i, e) in files.into_iter().enumerate() {
            let pic = Some(e.file.clone());
            rows.push(Row {
                name: e.name.clone(),
                line: i == 0,
                pic,
                act: Do::One(e),
            })
        }
        let mut first = true;
        let mut line = || std::mem::take(&mut first);
        if !own {
            let n = if a.wins.is_empty() {
                "Open"
            } else {
                "One more window"
            };
            rows.push(row(n, Do::New(new.clone()), line()))
        }
        let on = a.pin.is_some();
        // A program without a file of its own could not be opened from the strip later.
        if on || !key.starts_with("pid") && !key.contains("_crx_") {
            let n = if on {
                "Take off the strip"
            } else {
                "Keep on the strip"
            };
            rows.push(row(n, Do::Strip, line()))
        }
        let wins: Vec<_> = a.wins.iter().map(|h| h.0 as isize).collect();
        if !wins.is_empty() {
            let n = match wins.len() {
                1 => "Close the window".into(),
                n => format!("Close all {n} windows"),
            };
            rows.push(row(&n, Do::Shut, true));
            if !key.ends_with("\\explorer.exe") {
                rows.push(row("End task", Do::Ask, false))
            }
        }
        Some(Menu {
            title: a.name.clone(),
            rows,
            x: 74.0,
            y,
            key: key.into(),
            open: new.to_string_lossy().into_owned(),
            wins,
            was: None,
            note: "",
        })
    }
    /// What Windows shows with Win+X: its own links, in its own order. The ones Quanta has itself open here.
    pub fn expert(y: f32) -> Menu {
        use crate::keys::*;
        let dir = std::env::var_os("LOCALAPPDATA").unwrap_or_default();
        let dir = std::path::Path::new(&dir).join("Microsoft\\Windows\\WinX");
        let mut rows = vec![];
        for g in ["Group3", "Group2", "Group1"] {
            let mut all: Vec<PathBuf> = std::fs::read_dir(dir.join(g))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            all.retain(|p| p.extension().is_some_and(|e| e == "lnk"));
            all.sort();
            for (i, p) in all.iter().rev().enumerate() {
                let file = p.to_string_lossy().into_owned();
                let own = |n: &str| file.ends_with(&format!(" - {n}.lnk"));
                let act = match () {
                    _ if own("Run") => Do::Key(RUN),
                    _ if own("Search") => Do::Key(START),
                    _ if own("Task Manager") => Do::Key(TASKS),
                    _ => Do::One(crate::jump::Entry {
                        name: String::new(),
                        file: file.clone(),
                        args: String::new(),
                        place: String::new(),
                    }),
                };
                let mut name = crate::apps::shown_name(&file);
                // Two rows can have one name. This mark in the shortcut says "as administrator".
                if std::fs::read(p).is_ok_and(|b| b.get(21).is_some_and(|b| b & 0x20 != 0)) {
                    name += " (admin)"
                }
                rows.push(Row {
                    name,
                    act,
                    line: i == 0,
                    pic: None,
                })
            }
            if g == "Group2" {
                rows.push(Row {
                    name: "Shut down or sign out".into(),
                    act: Do::Power,
                    line: true,
                    pic: None,
                })
            }
        }
        Menu {
            title: "For experts".into(),
            rows,
            x: 74.0,
            y,
            key: String::new(),
            open: String::new(),
            wins: vec![],
            was: None,
            note: "",
        }
    }
    /// Beside the picture of a window. `big`, `small`: it is maximized, or put away.
    pub fn window(title: String, h: isize, big: bool, small: bool, x: f32, y: f32) -> Menu {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let row = |name: &str, what: u32, line| Row {
            name: name.into(),
            act: Do::Window(h, what),
            line,
            pic: None,
        };
        let mut rows = vec![];
        if big || small {
            rows.push(row("Normal size", SC_RESTORE, true))
        }
        if !big || small {
            rows.push(row("Fill the screen", SC_MAXIMIZE, rows.is_empty()))
        }
        if !small {
            rows.push(row("Put away", SC_MINIMIZE, false))
        }
        rows.push(row("Close", SC_CLOSE, true));
        Menu {
            title,
            rows,
            x,
            y,
            key: String::new(),
            open: String::new(),
            wins: vec![h],
            was: None,
            note: "",
        }
    }
    fn tall(&self) -> f32 {
        let lines = self.rows.iter().filter(|r| r.line).count() as f32;
        let note = if self.note.is_empty() { 0.0 } else { 44.0 };
        46.0 + self.rows.len() as f32 * HIGH + lines * 13.0 + note
    }
}
impl Sheet for Menu {
    fn name(&self) -> String {
        self.title.clone()
    }
    fn place(&self, w: f32, h: f32) -> Rect {
        let t = self.tall();
        let y = (self.y - t / 2.0).min(h - t - 12.0).max(12.0);
        Rect::new(self.x.min(w - WIDE - 12.0), y.round(), WIDE, t)
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Do(0, 0))
    }
    fn from(&self, _: &Rect) -> f32 {
        self.y
    }
    fn back(&mut self) -> bool {
        self.note = "";
        self.was.take().map(|r| self.rows = r).is_some()
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        let Act::Do(_, i) = *a else { return vec![] };
        let Some(d) = self.rows.get(i).map(|r| r.act.clone()) else {
            return vec![];
        };
        match d {
            Do::One(e) => vec![Want::Run(e.file, e.args, e.place)],
            Do::New(p) => vec![Want::Open(p)],
            Do::Key(k) => vec![Want::Close, Want::Key(k)],
            Do::Power => vec![Want::Close, Want::Power],
            Do::Strip => vec![Want::Strip {
                key: self.key.clone(),
                name: self.title.clone(),
                open: self.open.clone(),
            }],
            Do::Shut => vec![Want::Shut(self.wins.clone()), Want::Close],
            Do::Kill => vec![Want::Kill(self.wins.clone()), Want::Close],
            Do::Window(h, what) => vec![Want::Window(h, what), Want::Close],
            Do::Back => {
                self.back();
                vec![Want::Focus(Act::Do(0, 0))]
            }
            Do::Ask => {
                let row = |name: &str, act| Row {
                    name: name.into(),
                    act,
                    line: false,
                    pic: None,
                };
                let new = vec![row("End task", Do::Kill), row("Cancel", Do::Back)];
                self.was = Some(std::mem::replace(&mut self.rows, new));
                // All accounts of a browser are one program.
                self.note = if self.key.contains(".userdata.") {
                    "This ends the whole browser, with every account."
                } else {
                    "All its windows close at once. What you did not save is lost."
                };
                vec![Want::Focus(Act::Do(0, 1))]
            }
        }
    }
    fn paint(&mut self, p: &mut Page, r: Rect, kit: &Kit) {
        let g = p.g;
        let head = Rect::new(r.x + 18.0, r.y + 6.0, r.w - 34.0, 34.0);
        g.text(&self.title, head, 13.5, 500, Align::Left, (INK, 1.0));
        let mut y = r.y + 40.0;
        if !self.note.is_empty() {
            g.lines(
                self.note,
                Rect::new(r.x + 18.0, y, r.w - 34.0, 40.0),
                12.5,
                18.0,
                (SOFT, 1.0),
            );
            y += 44.0
        }
        for (i, w) in self.rows.iter().enumerate() {
            if w.line {
                g.fill(
                    Rect::new(r.x + 14.0, y + 6.0, r.w - 28.0, 1.0),
                    (WHITE, 0.12),
                );
                y += 13.0
            }
            let b = Rect::new(r.x + 6.0, y, r.w - 12.0, HIGH);
            let l = p.item(Act::Do(0, i), b, &w.name, Kind::Button);
            p.light(b, 9.0, l * 1.3);
            let mut x = b.x + 12.0;
            if let Some(f) = &w.pic {
                kit.shelf
                    .draw(g, f, &w.name, Rect::new(x - 1.0, y + 8.0, 18.0, 18.0), l);
                x += 25.0
            }
            g.text(
                &w.name,
                Rect::new(x, y, b.x + b.w - x - 10.0, HIGH),
                13.5,
                400,
                Align::Left,
                (mix(0xDDE1DF, WHITE, l), 1.0),
            );
            y += HIGH
        }
    }
}
