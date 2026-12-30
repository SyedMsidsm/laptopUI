//! The converter: a ring that opens around the file in your hand. You move to a format and let go.
//! It has a window of its own, so it can go on working while you open something else.
use crate::{
    bits::Shelf,
    convert::{self, Sort, To},
    desk::take_front,
    gfx::*,
    tasks,
    ui::{self, *},
    watch,
};
use std::{
    collections::BTreeSet,
    f32::consts::TAU,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    rc::Rc,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::ID2D1Bitmap,
            Gdi::{CreateRectRgn, SetWindowRgn},
        },
        System::{
            Com::*,
            Ole::*,
            SystemInformation,
            SystemServices::MODIFIERKEYS_FLAGS,
            Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW},
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};
use windows_numerics::Matrix3x2;

const EDGE: f32 = 44.0;
const TILE: (f32, f32) = (104.0, 124.0);
const LEAF: f32 = 122.0;
const RING: &str = "M18.46 -96.25A98 98 0 1 1 -18.46 -96.25A18.5 18.5 0 0 0 -18.08 -91.10A87 87 0 1 0 18.08 -91.10A18.5 18.5 0 0 0 18.46 -96.25Z";
pub const MARK: &str = "M12.02 17.43A7.7 7.7 0 1 1 17.43 12.02A3.85 3.85 0 0 0 16.2 11.36A5.33 5.33 0 1 0 11.36 16.2A3.85 3.85 0 0 0 12.02 17.43Z";
const BOOK: &str = "M10 5.4C8.3 4 5.9 3.6 3 3.8v11.4c2.9-.2 5.3.2 7 1.6 1.7-1.4 4.1-1.8 7-1.6V3.8c-2.9-.2-5.3.2-7 1.6zM10 5.4v11.4";
const CROSS: &str = "M5.5 5.5l9 9M14.5 5.5l-9 9";
const GREY: u32 = 0x5D6462;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Empty,
    Pick,
    Dial,
    One,
    Split,
    Busy,
    Done,
    Fail,
}
/// How the ring came: a file from another program, a file from Folders, or a click.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Drag,
    Hand,
    Click,
}
/// What the desktop has to do.
pub enum Out {
    /// This was not for the ring.
    Not,
    Mine,
    Close,
    Open(PathBuf),
    Show(PathBuf),
}

// ---- Shaking
/// Three turns, each after a real stroke, inside 0.9 seconds.
pub struct Shake {
    end: Option<i32>,
    dir: i32,
    turns: Vec<Instant>,
    /// Held still over the stars: since when, and where.
    calm: Option<(Instant, i32, i32)>,
    /// The ring was just closed by carrying the file away. The stars open it again only after you left them.
    pub tired: bool,
    pub next: Instant,
    /// The button went up. The file itself arrives a moment later.
    pub up: Option<Instant>,
}
impl Shake {
    pub fn new() -> Shake {
        Shake {
            end: None,
            dir: 0,
            turns: vec![],
            calm: None,
            tired: false,
            next: Instant::now(),
            up: None,
        }
    }
    pub fn feed(&mut self, t: Instant, x: i32, stroke: i32) -> bool {
        let end = *self.end.get_or_insert(x);
        let d = x - end;
        if self.dir == 0 {
            if d.abs() >= stroke {
                self.dir = d.signum();
                self.end = Some(x)
            }
            return false;
        }
        if d * self.dir > 0 {
            self.end = Some(x)
        } else if d.abs() >= stroke {
            self.dir = -self.dir;
            self.end = Some(x);
            self.turns.push(t)
        }
        self.turns
            .retain(|a| t.duration_since(*a) < Duration::from_millis(900));
        self.turns.len() >= 3
    }
    /// True when the file is held over the stars, not only carried across them.
    pub fn stars(&mut self, over: bool, x: i32, y: i32) -> bool {
        if !over {
            self.calm = None;
            self.tired = false;
            return false;
        }
        if self.tired {
            return false;
        }
        match self.calm {
            Some((t, a, b)) if (x - a).abs() + (y - b).abs() < 40 => t.elapsed().as_millis() > 150,
            _ => {
                self.calm = Some((Instant::now(), x, y));
                false
            }
        }
    }
    pub fn calm_down(&mut self) {
        self.turns.clear();
        self.tired = true
    }
}

// ---- Movement
/// Some numbers on their way to others.
struct Glide<const N: usize> {
    a: [f32; N],
    b: [f32; N],
    t: Instant,
    ms: f32,
}
impl<const N: usize> Glide<N> {
    fn new(b: [f32; N], ms: f32) -> Self {
        Glide {
            a: b,
            b,
            t: Instant::now(),
            ms,
        }
    }
    fn now(&self) -> [f32; N] {
        let p = ease(
            [0.2, 0.0, 0.0, 1.0],
            self.t.elapsed().as_secs_f32() * 1000.0 / self.ms,
        );
        std::array::from_fn(|i| self.a[i] + (self.b[i] - self.a[i]) * p)
    }
    fn to(&mut self, b: [f32; N], still: bool) {
        if self.b != b {
            self.a = if still { b } else { self.now() };
            self.b = b;
            self.t = Instant::now()
        }
    }
    fn moving(&self) -> bool {
        self.a != self.b && self.t.elapsed().as_secs_f32() * 1000.0 < self.ms
    }
}

// ---- The helper program
struct Hand {
    to: ChildStdin,
    news: Receiver<String>,
    /// Where it may leave something unfinished if it breaks.
    dirs: Arc<Mutex<Vec<PathBuf>>>,
}
impl Hand {
    fn new(tell: isize) -> std::io::Result<Hand> {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(std::env::current_exe()?)
            .args(["convert", &std::process::id().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // No window, and it steps back when other programs need the laptop.
            .creation_flags((CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS).0)
            .spawn()?;
        let (to, from) = (c.stdin.take().unwrap(), c.stdout.take().unwrap());
        let (tx, news) = channel();
        let dirs: Arc<Mutex<Vec<PathBuf>>> = Default::default();
        let mine = dirs.clone();
        std::thread::spawn(move || {
            let ring = || {
                let _ = unsafe {
                    PostMessageW(Some(HWND(tell as *mut _)), ui::NEWS, WPARAM(0), LPARAM(0))
                };
            };
            for l in BufReader::new(from).lines().map_while(|l| l.ok()) {
                // Nobody listens after a cancel, but it still has to clean up.
                if tx.send(l).is_ok() {
                    ring()
                }
            }
            let _ = c.wait();
            for d in mine.lock().unwrap().iter() {
                let _ = std::fs::remove_file(convert::unfinished(d, c.id()));
            }
            let _ = std::fs::remove_dir_all(convert::bench(c.id()));
            drop(tx);
            ring()
        });
        Ok(Hand { to, news, dirs })
    }
    fn ask(&mut self, l: &str) {
        // If it is gone, the empty news say so.
        let _ = self.to.write_all(format!("{l}\n").as_bytes());
    }
}

struct File {
    id: u32,
    path: PathBuf,
    name: String,
    size: u64,
    pages: u32,
    pic: Option<ID2D1Bitmap>,
}
impl File {
    fn stem(&self) -> String {
        self.path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into()
    }
    fn sort(&self) -> Sort {
        convert::sort(&self.path).unwrap_or(Sort::Text)
    }
}
pub fn weigh(b: u64) -> String {
    match b as f64 {
        b if b < 1000.0 * 1024.0 => format!("{} KB", (b / 1024.0).round().max(1.0)),
        b if b < 1073741824.0 => format!("{:.1} MB", b / 1048576.0),
        b => format!("{:.1} GB", b / 1073741824.0),
    }
}
/// Its word on the ring, the ending of the new file, and what to expect.
fn face(t: To) -> (&'static str, &'static str, &'static str) {
    match t {
        To::Pdf => ("PDF", "pdf", "Looks the same everywhere"),
        To::One => ("One PDF", "pdf", "All in one file"),
        To::Word => ("Word", "docx", "Text and simple layout"),
        To::Text => ("Text", "txt", "Only the words"),
        To::Md => ("Markdown", "md", "Words and headings"),
        To::Epub => ("EPUB", "epub", "For e-book readers"),
        To::Pics => ("Pictures", "png", "One for each page"),
        To::Split => ("Split", "pdf", "Into smaller PDFs"),
        To::Png => ("PNG", "png", "Keeps every detail"),
        To::Jpg => ("JPG", "jpg", "Small, good for photos"),
        To::Webp => ("WEBP", "webp", "Very small, for websites"),
        To::Svg => ("SVG", "svg", "For logos, not for photos"),
        To::Small => ("Compress", "", "Same picture, smaller file"),
        To::Csv => ("CSV", "csv", "Only the values"),
        To::Mp4 => ("MP4", "mp4", "Plays everywhere"),
        To::Mp3 => ("MP3", "mp3", "Small, plays everywhere"),
        To::M4a => ("M4A", "m4a", "A bit smaller than MP3"),
        To::Wav => ("WAV", "wav", "Keeps every tone, very big file"),
        To::Flac => ("FLAC", "flac", "Keeps every tone, big file"),
        To::Keep => ("Keep here", "", "A copy on your desktop"),
    }
}
fn kind(s: Sort, many: bool) -> &'static str {
    match (s, many) {
        (Sort::Pdf, false) => "PDF",
        (Sort::Pdf, _) => "PDFs",
        (Sort::Word, false) => "Word file",
        (Sort::Word, _) => "Word files",
        (Sort::Point, false) => "PowerPoint file",
        (Sort::Point, _) => "PowerPoint files",
        (Sort::Excel, false) => "Excel file",
        (Sort::Excel, _) => "Excel files",
        (Sort::Text, false) => "text file",
        (Sort::Text, _) => "text files",
        (Sort::Pic, false) => "picture",
        (Sort::Pic, _) => "pictures",
        (Sort::Svg, false) => "SVG picture",
        (Sort::Svg, _) => "SVG pictures",
        (Sort::Video, false) => "video",
        (Sort::Video, _) => "videos",
        (Sort::Sound, false) => "sound file",
        (Sort::Sound, _) => "sound files",
    }
}
/// A tile in your hand.
struct Drag {
    id: u32,
    from: (f32, f32),
    grip: (f32, f32),
    at: (f32, f32),
    live: bool,
    land: Option<Instant>,
}
struct Made {
    path: PathBuf,
    title: String,
    more: String,
}

pub struct Ring {
    s: Surface,
    scale: f32,
    still: bool,
    tell: isize,
    /// The middle of the ring, and the part of the screen it may use, both counted from the window's corner.
    c: (f32, f32),
    room: Rect,
    origin: (i32, i32),
    began: Option<Instant>,
    pub closing: Option<Instant>,
    pub dirty: bool,
    step: Step,
    step_at: Instant,
    by: By,
    files: Vec<File>,
    /// Still in your hand. They only count while you hold them over the ring.
    held: Vec<File>,
    left: usize,
    /// Everything you brought, also what the converter cannot read.
    given: Vec<PathBuf>,
    /// You chose "Keep here" for these.
    pub kept: Option<Vec<PathBuf>>,
    count: u32,
    ways: Vec<To>,
    on: Option<usize>,
    way: Option<To>,
    from: Option<(f32, f32)>,
    awake: bool,
    q: u8,
    turning: bool,
    /// How big the first picture gets at a place of the dial.
    small: Option<u64>,
    cuts: BTreeSet<u32>,
    leaves: Vec<Option<ID2D1Bitmap>>,
    scroll: f32,
    drag: Option<Drag>,
    /// Where you hold the small card while you move it away, and where the window was before.
    grip: Option<(f32, f32)>,
    home: (i32, i32),
    /// You wanted to convert something else while it works.
    asked: bool,
    now: (u32, u32),
    part: Glide<1>,
    shape: Glide<5>,
    turn: Glide<1>,
    flow: Flow,
    made: Option<Made>,
    fail: (String, String),
    hand: Option<Hand>,
    chooser: Option<Receiver<Vec<PathBuf>>>,
    hover: Option<Act>,
    down: Option<Act>,
    focus: Option<Act>,
    keys: bool,
    over: bool,
    hang: bool,
    leave: Option<Instant>,
    /// Nobody watches a long video being made. Then the card only leaves after you are back.
    away: bool,
    lost: Option<Instant>,
    cut: Option<[i32; 4]>,
}
impl Drop for Ring {
    fn drop(&mut self) {
        let _ = unsafe { RevokeDragDrop(self.s.hwnd) };
        ui::forget(self.s.hwnd)
    }
}
impl Ring {
    /// `edge`: how much of the screen the strip takes. `at`: where the mouse is.
    pub fn new(
        g: &Rc<Gfx>,
        tell: isize,
        still: bool,
        screen: RECT,
        scale: f32,
        edge: f32,
        at: (i32, i32),
        by: By,
        files: &[PathBuf],
    ) -> Result<Ring> {
        let (w, h) = (
            (screen.right - screen.left) as f32 / scale,
            (screen.bottom - screen.top) as f32 / scale,
        );
        let keep = |v: f32, a: f32, b: f32| v.min(b).max(a);
        let c = (
            keep((at.0 - screen.left) as f32 / scale, edge + 216.0, w - 216.0),
            keep((at.1 - screen.top) as f32 / scale, 216.0, h - 216.0),
        );
        let room = Rect::new(edge + 12.0, 12.0, w - edge - 24.0, h - 24.0);
        // The window is as big as all its shapes together, so it never has to move.
        let all = [
            Rect::new(c.0 - 204.0, c.1 - 204.0, 408.0, 408.0),
            inside(c, 500.0, 92.0, room),
            inside(c, 480.0, room.h.min(560.0), room),
        ];
        let px = |v: f32, most: i32| ((v * scale) as i32).clamp(0, most);
        let (sw, sh) = (screen.right - screen.left, screen.bottom - screen.top);
        let low = |f: fn(&Rect) -> f32| all.iter().map(f).fold(f32::MAX, f32::min) - EDGE;
        let high = |f: fn(&Rect) -> f32| all.iter().map(f).fold(f32::MIN, f32::max) + EDGE;
        let (l, t) = (px(low(|r| r.x), sw), px(low(|r| r.y), sh));
        let (r, b) = (px(high(|r| r.x + r.w), sw), px(high(|r| r.y + r.h), sh));
        let s = Surface::new(
            g,
            w!("QuantaRing"),
            Some(ui::proc),
            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("Converter"),
            RECT {
                left: screen.left + l,
                top: screen.top + t,
                right: screen.left + r,
                bottom: screen.top + b,
            },
            scale,
        )?;
        // It must not take the keyboard from the program you are dragging from.
        ui::never_focus(s.hwnd);
        let (x, y) = (l as f32 / scale, t as f32 / scale);
        let c = (c.0 - x, c.1 - y);
        TAKES.set(true);
        let d: IDropTarget = Door.into();
        unsafe { RegisterDragDrop(s.hwnd, &d)? };
        s.draw(false, |_| {})?;
        ui::show(
            s.hwnd,
            View {
                name: "Converter".into(),
                scale,
                ..Default::default()
            },
        );
        let mut q = Ring {
            s,
            scale,
            still,
            tell,
            c,
            room: Rect::new(room.x - x, room.y - y, room.w, room.h),
            origin: (screen.left + l, screen.top + t),
            began: None,
            closing: None,
            dirty: true,
            step: Step::Empty,
            step_at: Instant::now(),
            by,
            files: vec![],
            held: vec![],
            left: 0,
            given: vec![],
            kept: None,
            count: 0,
            ways: vec![],
            on: None,
            way: None,
            from: None,
            awake: false,
            q: 64,
            turning: false,
            small: None,
            cuts: Default::default(),
            leaves: vec![],
            scroll: 0.0,
            drag: None,
            grip: None,
            home: (screen.left + l, screen.top + t),
            asked: false,
            now: (1, 1),
            part: Glide::new([0.0], 200.0),
            shape: Glide::new([0.0; 5], 240.0),
            turn: Glide::new([45.0], 210.0),
            flow: Flow::new(still),
            made: None,
            fail: Default::default(),
            hand: None,
            chooser: None,
            hover: None,
            down: None,
            focus: None,
            keys: false,
            over: false,
            hang: false,
            leave: None,
            away: false,
            lost: None,
            cut: None,
        };
        match by {
            By::Drag => {}
            By::Hand => q.hold(files),
            By::Click => {
                if !files.is_empty() {
                    q.take(files)
                }
                q.began = Some(Instant::now())
            }
        }
        let (a, _) = q.want();
        q.shape = Glide::new([a.x, a.y, a.w, a.h, a.h / 2.0], 240.0);
        q.s.show(screen.left + l, screen.top + t);
        match by {
            By::Drag => {}
            By::Hand => {
                unsafe { SetCapture(q.s.hwnd) };
            }
            By::Click => q.front(),
        }
        Ok(q)
    }
    pub fn hwnd(&self) -> HWND {
        self.s.hwnd
    }
    fn is_front(&self) -> bool {
        unsafe { GetForegroundWindow() == self.s.hwnd }
    }
    /// Now it wants the keyboard.
    fn front(&mut self) {
        self.lost = None;
        if !self.is_front() {
            ui::may_focus(self.s.hwnd);
            take_front(self.s.hwnd);
        }
        crate::keys::PANEL.store(true, std::sync::atomic::Ordering::SeqCst)
    }
    /// It waits for the drag to say whether it holds a file.
    pub fn waiting(&self) -> bool {
        self.began.is_none()
    }
    /// While it works, other files have to wait, or a long video would be lost. The card comes to you and says so.
    pub fn busy(&mut self, at: (i32, i32)) -> bool {
        if self.step != Step::Busy || self.closing.is_some() {
            return false;
        }
        let (k, r, h) = (self.scale, self.want().0, self.home);
        let c = ((at.0 - h.0) as f32 / k, (at.1 - h.1) as f32 / k);
        let to = inside(c, r.w, r.h, self.room);
        self.put((
            h.0 + ((to.x - r.x) * k) as i32,
            h.1 + ((to.y - r.y) * k) as i32,
        ));
        self.asked = true;
        self.dirty = true;
        true
    }
    /// A click somewhere else does not close it: it works, or you are putting pages in order.
    pub fn stays(&self) -> bool {
        matches!(self.step, Step::Busy | Step::One | Step::Split) || self.chooser.is_some()
    }

    // ---- Files
    fn read(&mut self, all: &[PathBuf]) -> (Vec<File>, usize) {
        let mut v = vec![];
        let good = |p: &PathBuf| convert::sort(p).is_some() && p.is_file();
        // With nothing for the converter, they can still be kept.
        let any = self.by != By::Click && !all.iter().any(good);
        for p in all {
            let Some(m) = p.metadata().ok().filter(|_| any || good(p)) else {
                continue;
            };
            self.count += 1;
            v.push(File {
                id: self.count,
                path: p.clone(),
                name: p.file_name().unwrap_or_default().to_string_lossy().into(),
                size: m.len(),
                pages: 0,
                pic: None,
            })
        }
        let left = all.len() - v.len();
        (v, left)
    }
    fn all(&self) -> impl Iterator<Item = &File> {
        self.files.iter().chain(&self.held)
    }
    fn weight(&self) -> u64 {
        self.all().map(|f| f.size).sum()
    }
    /// The files changed: what can they become now?
    fn sorted(&mut self) {
        let all: Vec<PathBuf> = self.all().map(|f| f.path.clone()).collect();
        let known = all
            .iter()
            .all(|p| convert::sort(p).is_some() && p.is_file());
        self.ways = if known {
            convert::choices(&all)
        } else {
            vec![]
        };
        let desk = crate::folders::desktops();
        let there = |p: &PathBuf| p.parent().is_some_and(|d| desk.iter().any(|k| k == d));
        if self.by != By::Click && !self.given.is_empty() && !self.given.iter().all(there) {
            self.ways.push(To::Keep)
        }
        self.on = None
    }
    fn go(&mut self, s: Step) {
        self.away = self.step == Step::Busy && self.step_at.elapsed().as_secs() >= 5;
        if self.step != s {
            self.step = s;
            self.step_at = Instant::now();
            self.focus = match s {
                Step::Dial => Some(Act::Knob),
                Step::One | Step::Split => Some(Act::Back),
                _ => None,
            }
        }
        self.leave =
            matches!(s, Step::Done | Step::Fail).then(|| Instant::now() + Duration::from_secs(6));
        TAKES.set(matches!(s, Step::Empty | Step::Pick | Step::One));
        self.dirty = true
    }
    /// Files in your hand come over the ring.
    fn hold(&mut self, all: &[PathBuf]) {
        let (v, left) = self.read(all);
        self.given = self
            .files
            .iter()
            .map(|f| f.path.clone())
            .chain(all.iter().cloned())
            .collect();
        self.held = v;
        self.left = left;
        self.sorted();
        if self.began.is_none() {
            self.began = Some(Instant::now())
        }
        if self.step == Step::Empty && !self.held.is_empty() {
            self.go(Step::Pick)
        }
        self.dirty = true
    }
    /// They are here to stay.
    fn take(&mut self, all: &[PathBuf]) {
        self.held.clear();
        self.given = self
            .files
            .iter()
            .map(|f| f.path.clone())
            .chain(all.iter().cloned())
            .collect();
        let (v, left) = self.read(all);
        self.left = left;
        if v.is_empty() && self.files.is_empty() {
            let p = all.first().cloned().unwrap_or_default();
            let gone = convert::sort(&p).is_some() && !p.exists();
            let e = convert::ext(&p);
            return self.failed(
                match () {
                    _ if gone => "The file is not there any more".into(),
                    _ if p.is_dir() => "The converter needs files, not folders".into(),
                    _ if e.is_empty() => "The converter can't read this".into(),
                    _ => format!("The converter can't read .{e} files"),
                },
                "It knows PDF, Office, text, pictures, video and sound.".into(),
            );
        }
        // Each file only once: the same one again would be the same page twice.
        let new: Vec<File> = v
            .into_iter()
            .filter(|f| !self.files.iter().any(|o| o.path == f.path))
            .collect();
        let mut l = String::from("about");
        for f in new
            .iter()
            .filter(|f| convert::sort(&f.path).is_some() && f.path.is_file())
        {
            l += &format!("\t{}", f.path.display())
        }
        self.files.extend(new);
        if l != "about" {
            self.ask(&l)
        }
        self.sorted();
        if self.step != Step::One {
            self.go(Step::Pick)
        }
        self.dirty = true
    }
    fn ask(&mut self, l: &str) {
        if self.hand.is_none() {
            self.hand = Hand::new(self.tell).ok()
        }
        match &mut self.hand {
            Some(h) => h.ask(l),
            None => self.failed("The converter did not start".into(), "Try it again.".into()),
        }
    }
    fn failed(&mut self, title: String, more: String) {
        self.fail = (title, more);
        self.hand = None;
        self.go(Step::Fail)
    }

    // ---- Choosing
    /// Which choice lies in that direction from the middle.
    /// Near an edge the ring opens beside the mouse, so nothing counts before the mouse has moved.
    fn aim(&mut self, x: f32, y: f32) -> Option<usize> {
        let f = *self.from.get_or_insert((x, y));
        if !self.awake && (x - f.0).hypot(y - f.1) < 14.0 {
            return None;
        }
        self.awake = true;
        way_at(x - self.c.0, y - self.c.1, self.ways.len())
    }
    fn point(&mut self, on: Option<usize>) {
        if on != self.on {
            self.on = on;
            self.dirty = true
        }
    }
    fn choose(&mut self, t: To) {
        // The file went away while you held it. The ring already says so.
        if self.files.is_empty() {
            return;
        }
        self.way = Some(t);
        self.on = None;
        self.held.clear();
        match t {
            To::Keep => self.kept = Some(self.given.clone()),
            To::Small => {
                self.small = None;
                self.go(Step::Dial);
                self.measure()
            }
            To::One | To::Split => {
                self.cuts.clear();
                self.scroll = 0.0;
                self.go(if t == To::One { Step::One } else { Step::Split });
                if t == To::Split {
                    let l = format!("pages\t{}", self.files[0].path.display());
                    self.ask(&l)
                }
            }
            _ => self.run(t),
        }
    }
    /// You said what it should become. When that can't be, the ring asks as always.
    pub fn turn_into(&mut self, k: &str) {
        let k = k.to_lowercase();
        let k = match k.trim().trim_start_matches('.') {
            "word" | "doc" | "document" => "docx",
            "jpeg" | "picture" | "photo" => "jpg",
            "text" => "txt",
            "sound" | "audio" => "mp3",
            "video" => "mp4",
            "smaller" => "small",
            k => k,
        };
        if let Some(t) = self.ways.iter().copied().find(|t| t.key() == k) {
            self.choose(t)
        }
    }
    fn measure(&mut self) {
        let l = format!("size\t{}\t{}", self.q, self.files[0].path.display());
        self.ask(&l)
    }
    fn run(&mut self, t: To) {
        self.way = Some(t);
        let cuts: Vec<String> = self.cuts.iter().map(|c| c.to_string()).collect();
        let mut l = format!("run\t{}\t{}\t{}", t.key(), self.q, cuts.join(","));
        for f in &self.files {
            l += &format!("\t{}", f.path.display())
        }
        self.now = (1, self.files.len() as u32);
        self.asked = false;
        self.part = Glide::new([0.0], 200.0);
        self.go(Step::Busy);
        let dirs = self
            .files
            .iter()
            .filter_map(|f| f.path.parent().map(Path::to_path_buf));
        let dirs: BTreeSet<PathBuf> = dirs.collect();
        self.ask(&l);
        if let Some(h) = &self.hand {
            *h.dirs.lock().unwrap() = dirs.into_iter().collect()
        }
    }
    /// One step back. False: there is none.
    fn back(&mut self) -> bool {
        if !matches!(self.step, Step::Dial | Step::One | Step::Split | Step::Busy) {
            return false;
        }
        if self.step == Step::Busy {
            // Without its input the helper stops and throws away what is not finished.
            self.hand = None;
            self.put(self.home)
        }
        self.awake = false;
        self.from = None;
        self.drag = None;
        self.way = None;
        self.sorted();
        self.go(Step::Pick);
        true
    }
    fn put(&mut self, at: (i32, i32)) {
        self.origin = at;
        self.s.show(at.0, at.1)
    }
    fn browse(&mut self) {
        if self.chooser.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let (owner, tell) = (self.s.hwnd.0 as isize, self.tell);
        std::thread::spawn(move || {
            let f = watch::pick(owner, true).unwrap_or_default();
            let _ = tx.send(f.lines().map(PathBuf::from).collect());
            let _ =
                unsafe { PostMessageW(Some(HWND(tell as *mut _)), ui::NEWS, WPARAM(0), LPARAM(0)) };
        });
        self.chooser = Some(rx)
    }
    /// What it will be: the name, the ending that gives the picture (a folder ends with \), and what to expect.
    fn result(&self, t: To, n: usize) -> (String, String, &'static str) {
        let (word, end, hint) = face(t);
        let Some(f) = self.all().next() else {
            return (String::new(), String::new(), hint);
        };
        let (stem, sort) = (f.stem(), f.sort());
        // A smaller video is always an MP4.
        let e = if sort == Sort::Video {
            "mp4".into()
        } else {
            convert::ext(&f.path)
        };
        let hint = match (t, sort) {
            (To::Pics, Sort::Point) => "One for each slide",
            (To::Mp3, Sort::Video) => "Only the sound",
            (To::Small, Sort::Video) => "Same video, smaller",
            (To::Small, Sort::Pdf) => "Same pages, smaller file",
            _ => hint,
        };
        let folder = || "\\".to_string();
        match t {
            To::Keep if self.given.len() > 1 => {
                (format!("{} items", self.given.len()), folder(), hint)
            }
            To::Keep => (f.name.clone(), e, hint),
            To::One => (format!("{stem} (merged).pdf"), end.into(), hint),
            To::Split if !self.cuts.is_empty() => (format!("{stem} (split)"), folder(), hint),
            To::Split => (f.name.clone(), end.into(), hint),
            To::Pics => match n {
                1 if f.pages == 1 => (format!("{stem}.png"), end.into(), hint),
                1 => (format!("{stem} (pictures)"), folder(), hint),
                _ => (format!("{n} folders of pictures"), folder(), hint),
            },
            To::Small if n > 1 => (format!("{n} smaller {}", kind(sort, true)), e, hint),
            // Other kinds become a JPG or a PNG, whatever is smaller.
            To::Small if !matches!(&e[..], "png" | "jpg" | "jpeg" | "webp" | "mp4" | "pdf") => {
                (format!("{stem} (small)"), e, hint)
            }
            To::Small => (format!("{stem} (small).{e}"), e, hint),
            _ if n > 1 => (format!("{n} {word} files"), end.into(), hint),
            _ => (format!("{stem}.{end}"), end.into(), hint),
        }
    }

    // ---- News from the helper and the chooser
    pub fn news(&mut self, g: &Gfx) {
        if let Some(r) = self.chooser.as_ref().map(|c| c.try_recv()) {
            if r != Err(TryRecvError::Empty) {
                self.chooser = None;
                // When that window ended in a bad way, ours could still be waiting for it.
                let _ = unsafe { EnableWindow(self.s.hwnd, true) };
                self.front();
                if let Some(f) = r.ok().filter(|f| !f.is_empty()) {
                    self.take(&f)
                }
            }
        }
        while let Some(r) = self.hand.as_ref().map(|h| h.news.try_recv()) {
            match r {
                Ok(l) => self.heard(g, &l),
                Err(TryRecvError::Empty) => return,
                Err(_) => {
                    self.hand = None;
                    if matches!(self.step, Step::Busy | Step::Dial | Step::Split) {
                        self.failed(
                            "The converter stopped by itself".into(),
                            "Your file is unchanged. Try it again.".into(),
                        )
                    }
                }
            }
        }
    }
    fn heard(&mut self, g: &Gfx, l: &str) {
        let a: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| a.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        let pic = |i: usize| bitmap(g, n(i) as u32, n(i + 1) as u32, a.get(i + 2)?);
        self.dirty = true;
        match a[0] {
            "about" => {
                let p = a.get(2).map(PathBuf::from);
                for f in self
                    .files
                    .iter_mut()
                    .filter(|f| Some(&f.path) == p.as_ref())
                {
                    f.pages = n(1) as u32
                }
            }
            "look" => {
                let p = a.get(4).map(PathBuf::from);
                for f in self
                    .files
                    .iter_mut()
                    .filter(|f| Some(&f.path) == p.as_ref())
                {
                    f.pic = pic(1)
                }
            }
            "page" => {
                let i = n(1) as usize;
                // Only pages there can be, whatever the helper says.
                if i < 400 {
                    if self.leaves.len() <= i {
                        self.leaves.resize(i + 1, None)
                    }
                    self.leaves[i] = pic(2)
                }
            }
            "size" => self.small = Some(n(2) as u64),
            "step" if self.step == Step::Busy => {
                self.part.to([(n(1) as f32).clamp(0.0, 1.0)], self.still);
                self.now = (n(2) as u32, n(3) as u32)
            }
            "done" if self.step == Step::Busy => self.finish(
                n(1) as u64,
                n(2) as usize,
                n(3) as usize,
                a.get(4).unwrap_or(&""),
            ),
            "fail" => {
                let why = a.get(1).copied().unwrap_or_default();
                if !why.is_empty() {
                    let name = match &self.files[..] {
                        [f] => f.name.clone(),
                        f => format!("{} files", f.len()),
                    };
                    self.failed(name, why.into())
                }
            }
            _ => {}
        }
    }
    fn finish(&mut self, bytes: u64, n: usize, bad: usize, path: &str) {
        let path = PathBuf::from(path);
        let t = self.way.unwrap_or(To::Pdf);
        let inside = std::fs::read_dir(&path).map(|d| d.count()).ok();
        let mut more = match (inside, t) {
            (Some(_), _) if n > 1 => "Next to the originals".into(),
            (Some(k), To::Split) => format!("{k} PDFs in a new folder"),
            (Some(k), To::Pics) => format!("{k} pictures in a new folder"),
            (Some(k), _) => format!("{k} files in a new folder"),
            _ => format!(
                "{}, next to the original{}",
                weigh(bytes),
                if self.files.len() > 1 { "s" } else { "" }
            ),
        };
        if bad > 0 {
            more += &format!(". {bad} did not work")
        }
        let title = if n == 1 {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into()
        } else {
            self.result(t, n).0
        };
        self.made = Some(Made { path, title, more });
        self.hand = None;
        self.go(Step::Done)
    }

    // ---- What you do
    pub fn on(&mut self, e: &Ev) -> Out {
        let me = self.s.hwnd.0 as isize;
        if self.closing.is_some() {
            return match e {
                Ev::Move(h, ..) | Ev::Down(h, ..) | Ev::Up(h, ..) | Ev::Leave(h) if *h == me => {
                    Out::Mine
                }
                _ => Out::Not,
            };
        }
        match e {
            Ev::Held(f) => {
                self.hang = true;
                if f.is_empty() {
                    return if self.waiting() {
                        Out::Close
                    } else {
                        Out::Mine
                    };
                }
                self.hold(f)
            }
            Ev::Over(x, y) => {
                let (x, y) = self.local(*x, *y);
                if self.step == Step::Pick && !self.held.is_empty() {
                    let k = self.aim(x, y);
                    self.point(k)
                }
            }
            Ev::Gone => return self.gone(),
            Ev::Let(f, x, y) => {
                self.hang = false;
                let (x, y) = self.local(*x, *y);
                let way = if self.step == Step::Pick {
                    self.aim(x, y).and_then(|k| self.ways.get(k).copied())
                } else {
                    None
                };
                self.take(f);
                self.front();
                if let Some(w) = way.filter(|w| self.ways.contains(w)) {
                    self.choose(w)
                }
            }
            Ev::Move(h, x, y) if *h == me => return self.moved(*x, *y),
            Ev::Leave(h) if *h == me => {
                self.over = false;
                self.hover = None;
                if !self.keys {
                    self.point(None)
                }
                self.dirty = true
            }
            Ev::Down(h, x, y) if *h == me => return self.pressed(*x, *y),
            Ev::Up(h, x, y, right) if *h == me => return self.released(*x, *y, *right),
            Ev::Wheel(h, n) if *h == me => {
                match self.step {
                    Step::Dial => self.nudge(if *n > 0.0 { 3 } else { -3 }),
                    Step::One | Step::Split => {
                        self.scroll = (self.scroll - n * 80.0).clamp(0.0, self.most())
                    }
                    _ => {}
                }
                self.dirty = true
            }
            Ev::Lost(h) if *h == me => {
                if !self.is_front() {
                    self.lost = Some(Instant::now())
                }
            }
            Ev::Shut(h) if *h == me => return Out::Close,
            Ev::Escape if self.is_front() => {
                if !self.back() {
                    return Out::Close;
                }
            }
            Ev::Key(k, extra) if self.is_front() => return self.key(*k, *extra),
            Ev::Use(a) if self.is_front() => return self.act(&a.clone()),
            Ev::Set(Act::Knob, v) => self.set(*v),
            _ => return Out::Not,
        }
        Out::Mine
    }
    fn local(&self, x: i32, y: i32) -> (f32, f32) {
        (
            (x - self.origin.0) as f32 / self.scale,
            (y - self.origin.1) as f32 / self.scale,
        )
    }
    /// Carried out again: a ring that opened for this file goes with it.
    fn gone(&mut self) -> Out {
        self.hang = false;
        self.held.clear();
        if self.files.is_empty() && self.by != By::Click {
            return Out::Close;
        }
        self.sorted();
        self.left = 0;
        if self.files.is_empty() {
            self.go(Step::Empty)
        }
        self.dirty = true;
        Out::Mine
    }
    fn moved(&mut self, x: f32, y: f32) -> Out {
        let (r, _) = self.want();
        self.over = r.has(x, y);
        if let Some(g) = self.grip {
            let by = |a: f32, b: f32| ((a - b) * self.scale).round() as i32;
            self.put((self.origin.0 + by(x, g.0), self.origin.1 + by(y, g.1)));
            return Out::Mine;
        }
        if self.by == By::Hand && !self.held.is_empty() {
            if (x - self.c.0).hypot(y - self.c.1) > 300.0 {
                return self.gone();
            }
            let k = self.aim(x, y);
            self.point(k);
            return Out::Mine;
        }
        match self.step {
            Step::Dial if self.turning => self.turn_to(x, y),
            Step::One if self.drag.as_ref().is_some_and(|d| d.land.is_none()) => {
                self.carry(x, y);
                return Out::Mine;
            }
            Step::Pick => {
                let k = self.aim(x, y).filter(|_| self.over);
                // After a key the resting mouse does not change what you chose.
                if k.is_some() || !self.keys {
                    self.point(k)
                }
                if self.awake {
                    self.keys = false
                }
            }
            _ => {}
        }
        let now = ui::hit(self.s.hwnd.0 as isize, x, y).map(|i| i.act);
        if now != self.hover {
            self.hover = now;
            self.dirty = true
        }
        Out::Mine
    }
    fn pressed(&mut self, x: f32, y: f32) -> Out {
        let (r, round) = self.want();
        let inside = if r.w == r.h {
            (x - r.mid().0).hypot(y - r.mid().1) <= round
        } else {
            r.has(x, y)
        };
        if !inside && !self.stays() {
            return Out::Close;
        }
        self.front();
        self.keys = false;
        self.dirty = true;
        let hit = ui::hit(self.s.hwnd.0 as isize, x, y);
        self.down = hit.as_ref().map(|i| i.act.clone());
        match (self.step, &self.down) {
            (Step::Dial, None | Some(Act::Knob)) => {
                self.turning = true;
                self.turn_to(x, y)
            }
            (Step::Busy | Step::Done | Step::Fail, None) => self.grip = Some((x, y)),
            (Step::One, Some(Act::Tile(id))) => {
                let r = hit.unwrap().r;
                // Only a part of the tile may show, so its real top is worked out from its place.
                let top = self.spot(self.place(*id)).1 - self.scroll + self.view().y;
                self.drag = Some(Drag {
                    id: *id,
                    from: (x, y),
                    grip: (x - r.x, y - top),
                    at: (x, y),
                    live: false,
                    land: None,
                })
            }
            _ => {}
        }
        Out::Mine
    }
    fn released(&mut self, x: f32, y: f32, right: bool) -> Out {
        self.dirty = true;
        let down = self.down.take();
        self.grip = None;
        if self.by == By::Hand && !self.held.is_empty() {
            let k = self.aim(x, y).and_then(|k| self.ways.get(k).copied());
            let f: Vec<PathBuf> = self.held.iter().map(|f| f.path.clone()).collect();
            if k.is_none() && !self.want().0.has(x, y) {
                return self.gone();
            }
            self.take(&f);
            self.front();
            if let Some(w) = k {
                self.choose(w)
            }
            return Out::Mine;
        }
        if std::mem::take(&mut self.turning) {
            self.measure();
            return Out::Mine;
        }
        if let Some(d) = &mut self.drag {
            if d.live {
                d.land = Some(Instant::now());
                return Out::Mine;
            }
            self.drag = None
        }
        if right {
            return Out::Mine;
        }
        if self.step == Step::Pick {
            self.awake = true;
            let k = self.aim(x, y);
            return match k.filter(|_| self.over) {
                Some(k) => self.act(&Act::Way(k as u8)),
                None => Out::Mine,
            };
        }
        match ui::hit(self.s.hwnd.0 as isize, x, y) {
            Some(i) if Some(&i.act) == down.as_ref() => self.act(&i.act),
            _ => Out::Mine,
        }
    }
    fn act(&mut self, a: &Act) -> Out {
        self.dirty = true;
        match a {
            Act::Way(k) => {
                if let Some(t) = self.ways.get(*k as usize).copied() {
                    if self.step == Step::Pick && !self.files.is_empty() {
                        self.choose(t)
                    }
                }
            }
            Act::Choose => self.browse(),
            Act::Back | Act::Cancel => {
                self.back();
            }
            Act::Shrink => self.run(To::Small),
            Act::LeaveOut(id) => self.leave_out(*id),
            Act::Cut(n) => {
                if !self.cuts.remove(n) {
                    self.cuts.insert(*n);
                }
            }
            Act::EveryPage => {
                self.cuts = if self.cuts.is_empty() {
                    (1..self.pages()).collect()
                } else {
                    Default::default()
                }
            }
            Act::Make if self.step == Step::One => self.run(To::One),
            Act::Make if !self.cuts.is_empty() => self.run(To::Split),
            Act::Open => {
                return self
                    .made
                    .as_ref()
                    .map_or(Out::Mine, |m| Out::Open(m.path.clone()));
            }
            Act::ShowIt => {
                return self
                    .made
                    .as_ref()
                    .map_or(Out::Mine, |m| Out::Show(m.path.clone()));
            }
            Act::Close => return Out::Close,
            _ => {}
        }
        Out::Mine
    }
    fn key(&mut self, k: VIRTUAL_KEY, extra: bool) -> Out {
        self.dirty = true;
        let first = !std::mem::replace(&mut self.keys, true);
        let way = match k {
            VK_RIGHT | VK_DOWN => 1,
            VK_LEFT | VK_UP => -1,
            _ => 0,
        };
        let tall = matches!(k, VK_UP | VK_DOWN);
        match (self.step, self.focus.clone()) {
            (Step::Pick, _) if way != 0 || k == VK_TAB => {
                let n = self.ways.len() as i32;
                let d = if way != 0 {
                    way
                } else if extra {
                    -1
                } else {
                    1
                };
                if n > 0 {
                    let to = match self.on {
                        Some(i) => (i as i32 + d).rem_euclid(n),
                        None if d > 0 => 0,
                        None => n - 1,
                    };
                    self.point(Some(to as usize));
                    self.aimed(Act::Way(to as u8))
                }
                return Out::Mine;
            }
            (Step::Dial, None | Some(Act::Knob)) => match k {
                VK_RIGHT | VK_UP => self.nudge(4),
                VK_LEFT | VK_DOWN => self.nudge(-4),
                VK_HOME => self.nudge(-100),
                VK_END => self.nudge(100),
                VK_RETURN => return self.act(&Act::Shrink),
                VK_TAB => self.tab(extra),
                _ => {}
            },
            (Step::One, Some(Act::Tile(id))) if way != 0 || k == VK_DELETE => {
                if k == VK_DELETE {
                    self.leave_out(id);
                    return Out::Mine;
                }
                let i = self.place(id);
                let to = (i as i32 + if tall { way * 4 } else { way })
                    .clamp(0, self.files.len() as i32 - 1) as usize;
                if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 {
                    let f = self.files.remove(i);
                    self.files.insert(to, f)
                }
                self.reveal(self.spot(to).1, TILE.1);
                let id = if self.files[to].id == id {
                    id
                } else {
                    self.files[to].id
                };
                self.aimed(Act::Tile(id))
            }
            (Step::Split, Some(Act::Cut(c))) if way != 0 => {
                let to = c as i32 + if tall { way * 5 } else { way };
                if to >= 1 && to < self.pages() as i32 {
                    self.reveal((to - 1).div_euclid(5) as f32 * (LEAF + 8.0), LEAF);
                    self.aimed(Act::Cut(to as u32))
                }
            }
            (_, f) => match k {
                VK_TAB => {
                    if !(first && f.is_some()) {
                        self.tab(extra)
                    }
                }
                _ if way != 0 => self.tab(way < 0),
                VK_RETURN | VK_SPACE => {
                    let there = ui::view(self.s.hwnd.0 as isize)
                        .is_some_and(|v| v.items.iter().any(|i| Some(&i.act) == f.as_ref()));
                    if let Some(a) = f.filter(|_| there) {
                        return self.act(&a);
                    }
                }
                _ => {}
            },
        }
        Out::Mine
    }
    fn aimed(&mut self, a: Act) {
        crate::access::focused(self.s.hwnd, &a);
        self.focus = Some(a)
    }
    fn tab(&mut self, back: bool) {
        let all = ui::view(self.s.hwnd.0 as isize).map_or(vec![], |v| v.items);
        let n = all.len() as i32;
        if n == 0 {
            return;
        }
        let now = all.iter().position(|i| Some(&i.act) == self.focus.as_ref());
        let to = match now {
            Some(i) => (i as i32 + if back { -1 } else { 1 }).rem_euclid(n),
            None if back => n - 1,
            None => 0,
        };
        self.aimed(all[to as usize].act.clone())
    }

    // ---- The dial
    /// The dot is the knob: from lower left, round the top, to lower right.
    fn turn_to(&mut self, x: f32, y: f32) {
        let q = dial_at(x - self.c.0, y - self.c.1);
        // Across the gap at the bottom it stays at its end, it does not jump to the other one.
        if (q as i32 - self.q as i32).abs() < 60 && q != self.q {
            self.q = q;
            self.turn = Glide::new([q as f32 * 2.7 - 135.0], 210.0);
            self.measure();
            self.dirty = true
        }
    }
    fn set(&mut self, q: u8) {
        if q != self.q && self.step == Step::Dial {
            self.q = q.min(100);
            self.measure();
            self.dirty = true
        }
    }
    fn nudge(&mut self, d: i32) {
        self.set((self.q as i32 + d).clamp(0, 100) as u8)
    }

    // ---- Tiles
    fn place(&self, id: u32) -> usize {
        self.files.iter().position(|f| f.id == id).unwrap_or(0)
    }
    /// Where a tile lies in the list, before scrolling.
    fn spot(&self, i: usize) -> (f32, f32) {
        ((i % 4) as f32 * 112.0, (i / 4) as f32 * 132.0)
    }
    fn view(&self) -> Rect {
        let (r, _) = self.want();
        Rect::new(r.x, r.y + 64.0, r.w, r.h - 121.0)
    }
    fn high(&self) -> f32 {
        match self.step {
            Step::One => self.files.len().div_ceil(4) as f32 * 132.0 + 6.0,
            _ => self.pages().div_ceil(5) as f32 * (LEAF + 8.0) + 6.0,
        }
    }
    fn most(&self) -> f32 {
        (self.high() - self.view().h).max(0.0)
    }
    fn reveal(&mut self, y: f32, h: f32) {
        self.scroll = self
            .scroll
            .max(y + h + 14.0 - self.view().h)
            .min(y - 10.0)
            .clamp(0.0, self.most())
    }
    /// Tiles make room at once while you carry one.
    fn carry(&mut self, x: f32, y: f32) {
        let v = self.view();
        let Some(d) = &mut self.drag else { return };
        d.at = (x, y);
        if !d.live {
            if (x - d.from.0).hypot(y - d.from.1) < 5.0 {
                return;
            }
            d.live = true
        }
        let id = d.id;
        let col = ((x - v.x - 36.0) / 112.0).floor().clamp(0.0, 3.0) as usize;
        let row = ((y - v.y + self.scroll + 4.0) / 132.0).floor().max(0.0) as usize;
        let to = (row * 4 + col).min(self.files.len() - 1);
        let i = self.place(id);
        if to != i {
            let f = self.files.remove(i);
            self.files.insert(to, f)
        }
        self.dirty = true
    }
    fn leave_out(&mut self, id: u32) {
        let i = self.place(id);
        self.files.retain(|f| f.id != id);
        self.scroll = self.scroll.min(self.most());
        if self.files.len() < 2 {
            self.back();
        } else if self.keys {
            let next = self.files[i.min(self.files.len() - 1)].id;
            self.aimed(Act::Tile(next))
        }
    }
    fn pages(&self) -> u32 {
        self.files.first().map_or(0, |f| f.pages)
    }

    // ---- Time
    pub fn wake(&self) -> Option<Instant> {
        [self.leave, self.lost].into_iter().flatten().min()
    }
    pub fn moving(&self) -> bool {
        let ms = |t: Instant| t.elapsed().as_millis();
        self.closing.is_some()
            || self.flow.moving
            || self.shape.moving()
            || self.turn.moving()
            || self.part.moving()
            || self.began.is_some_and(|t| ms(t) < 240)
            || ms(self.step_at) < if self.step == Step::Done { 360 } else { 220 }
            || self.drag.as_ref().is_some_and(|d| d.land.is_some())
    }
    /// True when it is time to go.
    pub fn time(&mut self) -> bool {
        if self.closing.is_some() {
            return false;
        }
        let now = Instant::now();
        if self.lost.is_some_and(|t| t <= now) {
            let held = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
            if held || self.hang {
                // You may be fetching a file for it.
                self.lost = Some(now + Duration::from_millis(150))
            } else {
                self.lost = None;
                if !self.is_front() && !self.stays() {
                    return true;
                }
            }
        }
        if self.leave.is_some_and(|t| t <= now) {
            let wait = if self.away {
                self.away = !here();
                if self.away { 1 } else { 6 }
            } else if self.over || self.keys && self.is_front() {
                // Never from under your mouse or keyboard.
                6
            } else {
                self.leave = None;
                return true;
            };
            self.leave = Some(now + Duration::from_secs(wait))
        }
        false
    }

    // ---- Drawing
    /// The shape it should have now, and how round it is.
    fn want(&self) -> (Rect, f32) {
        let circle = |d: f32| {
            (
                Rect::new(self.c.0 - d / 2.0, self.c.1 - d / 2.0, d, d),
                d / 2.0,
            )
        };
        match self.step {
            Step::Empty => circle(252.0),
            Step::Pick => circle(408.0),
            Step::Dial => circle(344.0),
            Step::One | Step::Split => {
                let h = (121.0 + self.high().max(130.0)).min(560.0).min(self.room.h);
                (inside(self.c, 480.0, h, self.room), 20.0)
            }
            _ => (inside(self.c, 500.0, 92.0, self.room), 46.0),
        }
    }
    pub fn draw(&mut self, shelf: &Shelf, light: f32) -> Result<()> {
        if self.waiting() {
            return Ok(());
        }
        self.dirty = false;
        self.flow.moving = false;
        if self.drag.as_ref().is_some_and(|d| {
            d.land
                .is_some_and(|t| self.still || t.elapsed().as_millis() > 130)
        }) {
            self.drag = None
        }
        if self.step == Step::One || self.step == Step::Split {
            self.scroll = self.scroll.min(self.most())
        }
        let (r, round) = self.want();
        self.shape.to([r.x, r.y, r.w, r.h, round], self.still);
        let angle = match self.step {
            Step::Dial => self.q as f32 * 2.7 - 135.0,
            _ => self
                .on
                .map_or(135.0, |k| k as f32 * 360.0 / self.ways.len().max(1) as f32),
        };
        // The dot takes the short way round.
        let was = self.turn.b[0];
        self.turn.to([was + short(angle - was)], self.still);
        self.reach();
        let at = |t: Instant, ms: f32| {
            if self.still {
                1.0
            } else {
                t.elapsed().as_secs_f32() * 1000.0 / ms
            }
        };
        let open = ease(
            [0.05, 0.7, 0.1, 1.0],
            self.began.map_or(1.0, |t| at(t, 220.0)),
        );
        let gone = self.closing.map_or(1.0, |t| (1.0 - at(t, 110.0)).max(0.0));
        let k = 0.45 + 0.55 * open;
        let c = self.c;
        let mut flow = std::mem::replace(&mut self.flow, Flow::new(self.still));
        let mut items = vec![];
        let focus = self.focus.clone().filter(|_| self.keys);
        self.s.draw(false, |g| {
            g.fade(gone * open, || {
                g.at(k, c.0 - c.0 * k, c.1 - c.1 * k, || {
                    let mut p = Page {
                        g,
                        flow: &mut flow,
                        hover: self.hover.clone(),
                        down: self.down.clone(),
                        items: vec![],
                        clip: None,
                    };
                    self.paint(&mut p, shelf, light);
                    // On the ring itself the lit part shows where you are.
                    if let Some(i) = focus
                        .as_ref()
                        .filter(|a| !matches!(a, Act::Way(_) | Act::Knob))
                        .and_then(|f| p.items.iter().find(|i| i.act == *f))
                    {
                        g.frame(
                            Rect::new(i.r.x - 1.0, i.r.y - 1.0, i.r.w + 2.0, i.r.h + 2.0),
                            12.0,
                            2.0,
                            (INK, 1.0),
                        )
                    }
                    items = p.items
                })
            })
        })?;
        self.flow = flow;
        ui::show(
            self.s.hwnd,
            View {
                name: "Converter".into(),
                items,
                scale: self.scale,
                focus: self.focus.clone(),
            },
        );
        Ok(())
    }
    /// Only the shape and its shadow take the mouse, or programs beside it could not be clicked. In a drag the whole window helps.
    fn reach(&mut self) {
        let full = self.moving_shape() || !self.held.is_empty() || self.hang;
        let (r, _) = self.want();
        let k = self.scale;
        let want = (!full).then(|| {
            [
                (r.x - EDGE) * k,
                (r.y - EDGE) * k,
                (r.x + r.w + EDGE) * k,
                (r.y + r.h + EDGE) * k,
            ]
            .map(|v| v.max(0.0) as i32)
        });
        if want != self.cut {
            self.cut = want;
            unsafe {
                let rgn = want.map(|w| CreateRectRgn(w[0], w[1], w[2], w[3]));
                SetWindowRgn(self.s.hwnd, rgn, false);
            }
        }
    }
    fn moving_shape(&self) -> bool {
        self.shape.moving()
    }
    fn paint(&self, p: &mut Page, shelf: &Shelf, light: f32) {
        let g = p.g;
        let [x, y, w, h, round] = self.shape.now();
        let r = Rect::new(x, y, w, h);
        g.panel(r, round.min(h / 2.0), light);
        let ms = if self.still {
            1000.0
        } else {
            self.step_at.elapsed().as_secs_f32() * 1000.0
        };
        let body = |p: &mut Page| match self.step {
            Step::Empty | Step::Pick | Step::Dial => {
                g.fade((ms / 90.0).min(1.0), || self.face(p, shelf))
            }
            _ => g.fade(((ms - 70.0) / 130.0).clamp(0.0, 1.0), || match self.step {
                Step::One => self.order(p, shelf),
                Step::Split => self.sheets(p),
                _ => self.pill(p, shelf),
            }),
        };
        if self.shape.moving() {
            g.through_pill(r, round.min(h / 2.0), || body(p))
        } else {
            body(p)
        }
    }
    fn face(&self, p: &mut Page, shelf: &Shelf) {
        let (g, (cx, cy)) = (p.g, self.c);
        let dial = self.step == Step::Dial;
        let d = p.flow.at("dial".into(), dial as u8 as f32, 110.0);
        let lit = p
            .flow
            .at("wedge".into(), self.on.is_some() as u8 as f32, 110.0);
        g.dot(cx, cy, 97.0, (0x08090A, 1.0));
        let [turn] = self.turn.now();
        if d > 0.0 {
            // The dot may have gone all the way round before. One degree of room, or an empty arc could be a full one.
            let far = (turn + 136.0).rem_euclid(360.0) - 1.0;
            // The arc starts at the lower left.
            g.with(spin(-135.0, cx, cy), || {
                g.arc(0.0, 0.0, 95.0, 0.75, 4.0, (WHITE, 0.16 * d));
                g.arc(0.0, 0.0, 95.0, (far / 360.0).max(0.005), 4.0, (INK, d))
            })
        }
        let n = self.ways.len().max(1) as f32;
        g.with(spin(turn, cx, cy), || {
            if lit > 0.0 {
                let half = ((180.0 / n).min(36.0) - 5.0).to_radians();
                let w = |r: f32, a: f32| format!("{:.2} {:.2}", r * a.sin(), -r * a.cos());
                let d = format!(
                    "M{}A184 184 0 0 1 {}L{}A126 126 0 0 0 {}Z",
                    w(184.0, -half),
                    w(184.0, half),
                    w(126.0, half),
                    w(126.0, -half)
                );
                g.fade(lit, || {
                    g.icon(&d, 10.0, 10.0, 20.0, 20.0, (0x222627, 1.0), true);
                    g.icon(&d, 10.0, 10.0, 20.0, 20.0, (0x222627, 1.0), false)
                })
            }
            g.icon(RING, 10.0, 10.0, 20.0, 1.0, (INK, 1.0 - d), true);
            g.dot(0.0, -95.0, 18.5, (PANEL, d));
            g.dot(0.0, -95.0, 12.0, (GREEN, 1.0))
        });
        match self.step {
            Step::Empty => {
                g.text(
                    "Drop files here",
                    Rect::new(cx - 78.0, cy - 33.0, 156.0, 22.0),
                    16.0,
                    300,
                    Align::Center,
                    (INK, 1.0),
                );
                let w = g.width("Choose files", 13.5, 500) + 24.0;
                tasks::word(
                    p,
                    Act::Choose,
                    Rect::new(cx - w / 2.0, cy, w, 32.0),
                    "Choose files",
                    0.1,
                    0.18,
                )
            }
            Step::Pick => self.middle(p, shelf),
            _ => self.knob(p),
        }
        if self.step == Step::Pick {
            for (k, t) in self.ways.iter().enumerate() {
                let (s, c) = (k as f32 * TAU / n).sin_cos();
                let (name, hint) = (face(*t).0, self.result(*t, self.files.len()).2);
                let w = g.width(name, 15.5, 400) + 16.0;
                let r = Rect::new(cx + 151.0 * s - w / 2.0, cy - 151.0 * c - 15.0, w, 30.0);
                let on = p
                    .flow
                    .at(format!("way{k}"), (self.on == Some(k)) as u8 as f32, 90.0);
                p.item(
                    Act::Way(k as u8),
                    r,
                    &format!("{name}. {hint}"),
                    Kind::Button,
                );
                g.text(
                    name,
                    r,
                    15.5,
                    400,
                    Align::Center,
                    (mix(SOFT, WHITE, on), 1.0),
                )
            }
        }
    }
    /// The file in the middle, or what it will be.
    fn middle(&self, p: &mut Page, shelf: &Shelf) {
        let (g, (cx, cy)) = (p.g, self.c);
        let all: Vec<&File> = self.all().collect();
        let Some(first) = all.first() else { return };
        let made = self
            .on
            .and_then(|k| self.ways.get(k))
            .map(|t| (self.result(*t, all.len()), *t));
        let (name, about) = match &made {
            Some(((name, _, hint), _)) => (name.clone(), hint.to_string()),
            None => {
                let name = if all.len() == 1 {
                    first.name.clone()
                } else if all.iter().all(|f| f.sort() == first.sort()) {
                    format!("{} {}", all.len(), kind(first.sort(), true))
                } else {
                    format!("{} files", all.len())
                };
                let about = if !self.held.is_empty() {
                    "Move to a format and let go".into()
                } else {
                    let pages = match (all.len(), first.pages) {
                        (1, 1) => "1 page, ".into(),
                        (1, n) if n > 1 => format!("{n} pages, "),
                        _ => String::new(),
                    };
                    let left = match self.left {
                        0 => String::new(),
                        n => format!(". {n} left out"),
                    };
                    format!("{pages}{}{left}", weigh(self.weight()))
                };
                (name, about)
            }
        };
        let a = g.middle(&name, 0.0, 0.0, 142.0, (13.5, 18.0), 2, (WHITE, 0.0));
        let b = g.middle(&about, 0.0, 0.0, 132.0, (12.5, 17.0), 3, (DIM, 0.0));
        let top = cy - (55.0 + a + 3.0 + b) / 2.0;
        // A picture stays the picture when it only changes its format.
        let same = |t: To| matches!(t, To::Png | To::Jpg | To::Webp | To::Small);
        match made {
            Some(((_, end, _), t)) if !(same(t) && all.len() == 1 && first.pic.is_some()) => {
                sign(g, shelf, &end, Rect::new(cx - 23.0, top, 46.0, 46.0))
            }
            _ => {
                if let [f] = all[..] {
                    if let Some(b) = &f.pic {
                        let r = Rect::new(cx - 32.0, top, 64.0, 46.0);
                        g.cover(b, r, r, 7.0)
                    } else {
                        look(g, shelf, f, Rect::new(cx - 23.0, top, 46.0, 46.0))
                    }
                } else {
                    let n = all.len().min(3);
                    for (i, f) in all.iter().take(3).enumerate().rev() {
                        let x = cx - 23.0 + (i as f32 - (n - 1) as f32 / 2.0) * 13.0;
                        let r = Rect::new(x, top, 46.0, 46.0);
                        if let Some(b) = &f.pic {
                            g.pill(
                                Rect::new(r.x - 2.0, r.y - 2.0, 50.0, 50.0),
                                9.0,
                                (0x08090A, 1.0),
                            );
                            g.cover(b, r, r, 7.0)
                        } else {
                            look(g, shelf, f, r)
                        }
                    }
                }
            }
        }
        g.middle(&name, cx, top + 55.0, 142.0, (13.5, 18.0), 2, (WHITE, 1.0));
        g.middle(
            &about,
            cx,
            top + 58.0 + a,
            132.0,
            (12.5, 17.0),
            3,
            (DIM, 1.0),
        );
    }
    fn knob(&self, p: &mut Page) {
        let (g, (cx, cy)) = (p.g, self.c);
        let (was, one) = (
            self.weight(),
            self.files.first().map_or(1, |f| f.size.max(1)),
        );
        // For many pictures the first one says how much smaller they get.
        let now = self
            .small
            .map(|s| (s as f64 / one as f64 * was as f64) as u64);
        let big = now.is_some_and(|n| n >= was);
        let sort = self.files.first().map_or(Sort::Pic, |f| f.sort());
        let word = match (self.q, sort) {
            _ if big => "It is already small",
            (60.., Sort::Pic) => "Looks the same",
            (60.., _) => "Looks almost the same",
            (30.., Sort::Video) => "A little less sharp",
            (30.., _) => "Small marks if you zoom in",
            _ => "You will see the difference",
        };
        let size = now.map_or("…".into(), |n| weigh(n.min(was)));
        // Only one picture is tried out in full.
        let from = if self.files.len() > 1 || sort != Sort::Pic {
            format!("about, from {}", weigh(was))
        } else {
            format!("from {}", weigh(was))
        };
        let tall = g.middle(word, 0.0, 0.0, 132.0, (13.0, 18.0), 2, (WHITE, 0.0));
        let top = cy - (75.0 + tall) / 2.0;
        p.item(
            Act::Knob,
            Rect::new(cx - 66.0, top, 132.0, 75.0 + tall),
            &format!("Size: {size}. {word}"),
            Kind::Slider(self.q),
        );
        g.text(
            &size,
            Rect::new(cx - 78.0, top + 6.0, 156.0, 38.0),
            31.0,
            300,
            Align::Center,
            (INK, 1.0),
        );
        g.text(
            &from,
            Rect::new(cx - 78.0, top + 44.0, 156.0, 17.0),
            12.5,
            400,
            Align::Center,
            (DIM, 1.0),
        );
        g.middle(
            word,
            cx,
            top + 67.0,
            132.0,
            (13.0, 18.0),
            2,
            (0xDDE1DF, 1.0),
        );
        let (a, b) = (
            g.width("Back", 13.5, 500) + 24.0,
            g.width("Compress", 13.5, 500) + 24.0,
        );
        let x = cx - (a + 4.0 + b) / 2.0;
        tasks::word(
            p,
            Act::Back,
            Rect::new(x, cy + 98.0, a, 32.0),
            "Back",
            0.0,
            0.1,
        );
        p.button(
            Act::Shrink,
            Rect::new(x + a + 4.0, cy + 98.0, b, 32.0),
            "Compress",
            true,
        )
    }
    /// The top and the bottom of both cards.
    fn card(
        &self,
        p: &mut Page,
        title: &str,
        help: &str,
        extra: &str,
        sum: &str,
        go: &str,
        can: bool,
    ) {
        let (g, (r, _)) = (p.g, self.want());
        let c = p.round_button(Act::Back, r.x + 12.0, r.y + 12.0, "Back");
        g.icon(
            "M12.4 4.8L7.2 10l5.2 5.2",
            r.x + 32.0,
            r.y + 32.0,
            20.0,
            1.6,
            (c, 1.0),
            false,
        );
        let w = g.width(title, 19.0, 300);
        g.text(
            title,
            Rect::new(r.x + 58.0, r.y + 12.0, w + 4.0, 40.0),
            19.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        g.text(
            help,
            Rect::new(r.x + 72.0 + w, r.y + 13.0, 260.0, 40.0),
            13.5,
            400,
            Align::Left,
            (DIM, 1.0),
        );
        if !extra.is_empty() {
            let w = g.width(extra, 13.5, 500) + 24.0;
            tasks::word(
                p,
                Act::EveryPage,
                Rect::new(r.x + r.w - 16.0 - w, r.y + 16.0, w, 32.0),
                extra,
                0.0,
                0.1,
            )
        }
        let y = r.y + r.h - 57.0;
        g.fill(Rect::new(r.x, y, r.w, 1.0), (WHITE, 0.08));
        g.text(
            sum,
            Rect::new(r.x + 24.0, y + 1.0, 280.0, 56.0),
            13.5,
            400,
            Align::Left,
            (SOFT, 1.0),
        );
        let w = g.width(go, 13.5, 500) + 24.0;
        let b = Rect::new(r.x + r.w - 14.0 - w, y + 13.0, w, 32.0);
        if can {
            p.button(Act::Make, b, go, true)
        } else {
            g.pill(b, 10.0, (WHITE, 0.1));
            g.text(go, b, 13.5, 400, Align::Center, (REST, 1.0))
        }
    }
    fn order(&self, p: &mut Page, shelf: &Shelf) {
        let sum = format!("{} files, {}", self.files.len(), weigh(self.weight()));
        self.card(
            p,
            "One PDF",
            "Drag them into the right order",
            "",
            &sum,
            "Make one PDF",
            true,
        );
        let (g, v) = (p.g, self.view());
        let top = v.y - self.scroll;
        let drag = self.drag.as_ref().filter(|d| d.live);
        let mut home = (0.0, 0.0);
        p.clip = Some(v);
        g.clip(v, || {
            for (i, f) in self.files.iter().enumerate() {
                let (x, y) = self.spot(i);
                let x = p.flow.at(format!("x{}", f.id), x, 150.0);
                let y = p.flow.at(format!("y{}", f.id), y, 150.0);
                let r = Rect::new(v.x + 20.0 + x, top + y, TILE.0, TILE.1);
                let away = drag.is_some_and(|d| d.id == f.id);
                if away {
                    home = (r.x, r.y)
                }
                // The numbers and the keyboard need all of them, the drawing only those you see.
                if r.y > v.y + v.h || r.y + r.h < v.y {
                    continue;
                }
                let (tile, off) = (Act::Tile(f.id), Act::LeaveOut(f.id));
                p.item(
                    tile.clone(),
                    r,
                    &format!(
                        "{}. {}. Shift and an arrow key moves it, Delete leaves it out",
                        i + 1,
                        f.name
                    ),
                    Kind::Button,
                );
                let near = |a: &Option<Act>| a.as_ref().is_some_and(|a| *a == tile || *a == off);
                let lit = near(&p.hover) || self.keys && near(&self.focus);
                g.fade(if away { 0.22 } else { 1.0 }, || {
                    draw_tile(g, shelf, f, r, lit);
                    let n = (i + 1).to_string();
                    let w = (g.width(&n, 12.0, 400) + 12.0).max(20.0);
                    let b = Rect::new(r.x + 7.0, r.y + 7.0, w, 20.0);
                    g.pill(b, 7.0, (PANEL, 0.86));
                    g.text(&n, b, 12.0, 400, Align::Center, (WHITE, 1.0))
                });
                if lit && drag.is_none() {
                    let b = Rect::new(r.x + r.w - 32.0, r.y + 4.0, 28.0, 28.0);
                    let l = p.item(off, b, &format!("Leave out {}", f.name), Kind::Button);
                    g.pill(b, 9.0, (PANEL, 0.86));
                    let (x, y) = b.mid();
                    g.icon(CROSS, x, y, 16.0, 1.6, (mix(SOFT, WHITE, l), 1.0), false)
                }
            }
        });
        p.clip = None;
        g.fade_ends(v, self.scroll > 2.0, self.scroll < self.most() - 2.0, PANEL);
        if let (Some(d), Some(f)) = (
            drag,
            drag.and_then(|d| self.files.iter().find(|f| f.id == d.id)),
        ) {
            let mut at = (d.at.0 - d.grip.0, d.at.1 - d.grip.1);
            let mut k = 1.04;
            if let Some(t) = d.land {
                let e = ease([0.2, 0.0, 0.0, 1.0], t.elapsed().as_secs_f32() / 0.13);
                at = (at.0 + (home.0 - at.0) * e, at.1 + (home.1 - at.1) * e);
                k = 1.04 - 0.04 * e
            }
            let r = Rect::new(at.0, at.1, TILE.0, TILE.1);
            let (x, y) = r.mid();
            g.at(k, x - x * k, y - y * k, || {
                for i in 0..8 {
                    let s = i as f32 * 2.2;
                    g.pill(
                        Rect::new(r.x - s, r.y - s + 8.0, r.w + 2.0 * s, r.h + 2.0 * s),
                        14.0 + s,
                        (0, 0.07),
                    )
                }
                draw_tile(g, shelf, f, r, true);
                g.frame(r, 14.0, 1.0, (WHITE, 0.14))
            })
        }
    }
    fn sheets(&self, p: &mut Page) {
        let (n, cuts) = (self.pages(), self.cuts.len());
        self.card(
            p,
            "Split",
            "Click between two pages",
            match (n, cuts) {
                (0 | 1, _) => "",
                (_, 0) => "Every page",
                _ => "Undo cuts",
            },
            &match cuts {
                0 => "Still one PDF".into(),
                c => format!("{} PDFs", c + 1),
            },
            "Split",
            cuts > 0,
        );
        let (g, v) = (p.g, self.view());
        let wide = (v.w - 44.0) / 5.0;
        p.clip = Some(v);
        g.clip(v, || {
            for no in 1..=n {
                let i = no - 1;
                let y = v.y - self.scroll + (i / 5) as f32 * (LEAF + 8.0);
                if y > v.y + v.h || y + LEAF < v.y {
                    continue;
                }
                let x = v.x + 22.0 + (i % 5) as f32 * wide;
                let first = i == 0 || self.cuts.contains(&i);
                let end = no == n || self.cuts.contains(&no);
                let gap = |on: bool, key: &str, p: &mut Page| {
                    let t = p.flow.at(format!("{key}{no}"), on as u8 as f32, 140.0);
                    ease([0.2, 0.0, 0.0, 1.0], t)
                };
                let a = gap(first, "l", p);
                let b = gap(end, "r", p);
                let l = if i % 5 > 0 && i > 0 { 4.0 * a } else { 0.0 };
                let r = if no % 5 > 0 && no < n { 4.0 * b } else { 0.0 };
                let leaf = Rect::new(x + l, y, wide - l - r, LEAF);
                // Each half has its own corners, so pages that stay together touch.
                let half = |x: f32, k: f32, left: bool| {
                    let c = Rect::new(x, leaf.y, leaf.w / 2.0 + 0.5, LEAF);
                    let far = if left { c.x } else { c.x - 20.0 };
                    g.clip(c, || {
                        g.pill(
                            Rect::new(far, c.y, c.w + 20.0, c.h),
                            12.0 * k,
                            (0x1C2021, 1.0),
                        )
                    })
                };
                half(leaf.x, a, true);
                half(leaf.x + leaf.w / 2.0 - 0.5, b, false);
                let sheet = Rect::new(leaf.x + (leaf.w - 62.0) / 2.0, y + 9.0, 62.0, 86.0);
                match self.leaves.get(i as usize).and_then(|b| b.as_ref()) {
                    Some(b) => {
                        let s = unsafe { b.GetSize() };
                        let k = (sheet.w / s.width).min(sheet.h / s.height);
                        let (w, h) = (s.width * k, s.height * k);
                        let (x, y) = sheet.mid();
                        g.picture(b, Rect::new(x - w / 2.0, y - h / 2.0, w, h), 1.0)
                    }
                    None => g.pill(sheet, 4.0, (0xDDE1DF, 0.9)),
                }
                g.text(
                    &no.to_string(),
                    Rect::new(leaf.x, y + 95.0, leaf.w, 24.0),
                    12.0,
                    400,
                    Align::Center,
                    (DIM, 1.0),
                )
            }
            // The places to cut lie over both pages beside them.
            for no in 1..n.max(1) {
                let i = no - 1;
                let y = v.y - self.scroll + (i / 5) as f32 * (LEAF + 8.0);
                if y > v.y + v.h || y + LEAF < v.y {
                    continue;
                }
                let x = v.x + 22.0 + (i % 5 + 1) as f32 * wide;
                let on = self.cuts.contains(&no);
                let l = p.item(
                    Act::Cut(no),
                    Rect::new(x - 13.0, y, 26.0, LEAF),
                    &format!("Cut after page {no}"),
                    Kind::Switch(on),
                );
                g.pill(
                    Rect::new(x - 1.0, y + 10.0, 2.0, LEAF - 20.0),
                    1.0,
                    (WHITE, l * if on { 0.35 } else { 0.9 }),
                )
            }
        });
        p.clip = None;
        g.fade_ends(v, self.scroll > 2.0, self.scroll < self.most() - 2.0, PANEL)
    }
    fn pill(&self, p: &mut Page, shelf: &Shelf) {
        let (g, (r, _)) = (p.g, self.want());
        let (x, y) = (r.x + 46.0, r.y + r.h / 2.0);
        let mut right = r.x + r.w - 20.0;
        let mut word = |p: &mut Page, a: Act, name: &str, lit: bool| {
            let w = g.width(name, 13.5, 500) + 24.0;
            let b = Rect::new(right - w, y - 16.0, w, 32.0);
            right -= w + 6.0;
            let (rest, on) = if lit { (0.1, 0.18) } else { (0.0, 0.1) };
            tasks::word(p, a, b, name, rest, on)
        };
        let n = self.files.len();
        let (title, more, icon) = match self.step {
            Step::Busy => {
                word(p, Act::Cancel, "Cancel", false);
                let t = self.way.unwrap_or(To::Pdf);
                let (name, end, _) = self.result(t, n);
                let more = if n > 1 && t != To::One {
                    format!("{} of {}", self.now.0, self.now.1)
                } else {
                    format!("{:.0}%", self.part.b[0] * 100.0)
                };
                let wait = if self.asked {
                    ". Wait for this one, or cancel it"
                } else {
                    ""
                };
                (name, more + wait, Some(end))
            }
            Step::Done => {
                word(p, Act::ShowIt, "Show in folder", true);
                let m = self.made.as_ref();
                let many = m.is_some_and(|m| m.path.is_dir()) || n > 1 && self.way != Some(To::One);
                if !many {
                    word(p, Act::Open, "Open", false)
                }
                let end = m.map_or(String::new(), |m| {
                    if m.path.is_dir() {
                        "\\".into()
                    } else {
                        convert::ext(&m.path)
                    }
                });
                let (a, b) = m.map_or(Default::default(), |m| (m.title.clone(), m.more.clone()));
                (a, b, Some(end))
            }
            _ => {
                let c = p.round_button(Act::Close, right - 40.0, y - 20.0, "Close");
                g.icon(CROSS, right - 20.0, y, 18.0, 1.5, (c, 1.0), false);
                right -= 46.0;
                (self.fail.0.clone(), self.fail.1.clone(), None)
            }
        };
        if self.step == Step::Busy {
            let [k] = self.part.now();
            g.ring(x, y, 24.0, 3.4, (WHITE, 0.16));
            g.arc(x, y, 24.0, k, 3.4, (INK, 1.0));
            let (s, c) = (k * TAU).sin_cos();
            g.dot(x + 24.0 * s, y - 24.0 * c, 8.0, (PANEL, 1.0));
            g.dot(x + 24.0 * s, y - 24.0 * c, 5.0, (GREEN, 1.0))
        } else {
            let done = self.step == Step::Done;
            let t = if self.still || !done {
                1.0
            } else {
                ease(
                    [0.2, 0.0, 0.0, 1.0],
                    self.step_at.elapsed().as_secs_f32() / 0.34,
                )
            };
            g.with(spin(-135.0 * (1.0 - t), x, y), || {
                g.icon(
                    MARK,
                    0.0,
                    0.0,
                    62.0,
                    1.0,
                    (if done { INK } else { GREY }, 1.0),
                    true,
                );
                g.dot(15.6, 15.6, 8.28, (if done { GREEN } else { GREY }, 1.0))
            })
        }
        if let Some(e) = icon {
            let d = if self.step == Step::Busy { 0.0 } else { -2.0 };
            sign(
                g,
                shelf,
                &e,
                Rect::new(x - 11.0 + d, y - 11.0 + d, 22.0, 22.0),
            )
        }
        let (x, w) = (r.x + 91.0, right - r.x - 91.0);
        // A longer reason takes two lines.
        let two = self.step == Step::Fail && g.width(&more, 13.0, 400) > w;
        let y = y - if two { 28.5 } else { 19.5 };
        g.text(
            &title,
            Rect::new(x, y, w, 21.0),
            14.5,
            400,
            Align::Left,
            (WHITE, 1.0),
        );
        g.lines(
            &more,
            Rect::new(x, y + 21.0, w, if two { 36.0 } else { 18.0 }),
            13.0,
            18.0,
            (SOFT, 1.0),
        )
    }
}
fn draw_tile(g: &Gfx, shelf: &Shelf, f: &File, r: Rect, lit: bool) {
    g.pill(r, 14.0, (if lit { 0x262B2D } else { 0x1C2021 }, 1.0));
    match &f.pic {
        Some(b) => g.cover(b, Rect::new(r.x, r.y, r.w, 88.0), r, 14.0),
        None => look(g, shelf, f, Rect::new(r.x + 30.0, r.y + 22.0, 44.0, 44.0)),
    }
    g.text(
        &f.name,
        Rect::new(r.x + 10.0, r.y + 97.0, r.w - 20.0, 17.0),
        12.0,
        400,
        Align::Left,
        (SOFT, 1.0),
    )
}
/// The picture Windows shows for this file.
fn look(g: &Gfx, shelf: &Shelf, f: &File, r: Rect) {
    shelf.draw(g, &f.path.to_string_lossy(), &f.name, r, 1.0)
}
/// The picture of a kind of file, for one that is not there yet.
fn sign(g: &Gfx, shelf: &Shelf, end: &str, r: Rect) {
    let (x, y) = r.mid();
    match end {
        "epub" => g.icon(BOOK, x, y, r.w, 1.0, (INK, 1.0), false),
        "\\" => {
            // A plain folder that every Windows has.
            let p = std::env::var("ProgramFiles").unwrap_or("C:\\Program Files".into());
            shelf.draw(g, &format!("{p}\\"), "Folder", r, 1.0)
        }
        e => shelf.draw(g, &format!("C:\\new.{e}"), e, r, 1.0),
    }
}
/// A shape around the middle that stays on the screen.
/// The mouse or the keyboard was used just now.
fn here() -> bool {
    let mut l = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        GetLastInputInfo(&mut l).as_bool()
            && SystemInformation::GetTickCount().wrapping_sub(l.dwTime) < 1500
    }
}
fn inside(c: (f32, f32), w: f32, h: f32, room: Rect) -> Rect {
    let keep = |v: f32, a: f32, b: f32| v.min(b).max(a);
    Rect::new(
        keep(c.0 - w / 2.0, room.x, room.x + room.w - w),
        keep(c.1 - h / 2.0, room.y, room.y + room.h - h),
        w,
        h,
    )
}
fn spin(deg: f32, x: f32, y: f32) -> Matrix3x2 {
    let (s, c) = deg.to_radians().sin_cos();
    Matrix3x2 {
        M11: c,
        M12: s,
        M21: -s,
        M22: c,
        M31: x,
        M32: y,
    }
}
/// The same angle, -180 to 180.
fn short(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}
/// The first choice stands at the top, the others follow clockwise.
fn way_at(dx: f32, dy: f32, n: usize) -> Option<usize> {
    if n == 0 || dx.hypot(dy) <= 58.0 {
        return None;
    }
    let a = dx.atan2(-dy).rem_euclid(TAU);
    Some((a / (TAU / n as f32)).round() as usize % n)
}
fn dial_at(dx: f32, dy: f32) -> u8 {
    let a = dx.atan2(-dy).to_degrees().clamp(-135.0, 135.0);
    ((a + 135.0) / 2.7).round() as u8
}
/// Pixels from the helper: red first, not yet multiplied, written as letters.
fn bitmap(g: &Gfx, w: u32, h: u32, hex: &str) -> Option<ID2D1Bitmap> {
    let px = pixels(w, h, hex)?;
    g.bitmap(&px, w, h)
}
fn pixels(w: u32, h: u32, hex: &str) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || w > 1000 || h > 1000 || hex.len() != (w * h * 8) as usize {
        return None;
    }
    let d = |c: u8| (c as char).to_digit(16).map(|v| v as u8);
    let mut b = Vec::with_capacity(hex.len() / 2);
    for c in hex.as_bytes().chunks_exact(2) {
        b.push(d(c[0])? << 4 | d(c[1])?)
    }
    for c in b.chunks_exact_mut(4) {
        let m = |v: u8| (v as u32 * c[3] as u32 / 255) as u8;
        (c[0], c[1], c[2]) = (m(c[2]), m(c[1]), m(c[0]))
    }
    Some(b)
}

// ---- Files dragged in
thread_local! { static TAKES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) }; }
/// Lets you drop files on the ring. It only reads their names and never moves them.
#[implement(IDropTarget)]
struct Door;
fn paths(o: Ref<IDataObject>) -> Vec<PathBuf> {
    if !TAKES.get() {
        return vec![];
    }
    tasks::dropped(o).into_iter().map(PathBuf::from).collect()
}
impl IDropTarget_Impl for Door_Impl {
    fn DragEnter(
        &self,
        o: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let f = paths(o);
        tasks::soft(e, !f.is_empty());
        push(Ev::Held(f));
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        tasks::soft(e, TAKES.get());
        push(Ev::Over(p.x, p.y));
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        push(Ev::Gone);
        Ok(())
    }
    fn Drop(
        &self,
        o: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        p: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let f = paths(o);
        tasks::soft(e, !f.is_empty());
        push(if f.is_empty() {
            Ev::Gone
        } else {
            Ev::Let(f, p.x, p.y)
        });
        Ok(())
    }
}
/// Can these files be converted together? Only looks at their names. What the converter cannot read does not count.
pub fn fits(all: &[String]) -> bool {
    let v: Vec<PathBuf> = all
        .iter()
        .filter(|p| !p.ends_with('\\'))
        .map(PathBuf::from)
        .filter(|p| convert::sort(p).is_some())
        .collect();
    !convert::choices(&v).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shaking() {
        let run = |half: f64, wide: f64| {
            let (mut s, t) = (Shake::new(), Instant::now());
            (0..300).any(|i| {
                let ms = i as f64 * 15.6;
                let p = (ms / half) % 2.0;
                let x = 500.0 + wide * if p < 1.0 { p } else { 2.0 - p };
                s.feed(
                    t + Duration::from_micros((ms * 1000.0) as u64),
                    x as i32,
                    40,
                )
            })
        };
        assert!(run(90.0, 150.0) && run(200.0, 120.0));
        assert!(!run(600.0, 400.0) && !run(60.0, 20.0))
    }
    #[test]
    fn directions() {
        let at = |x, y, n| way_at(x, y, n);
        assert_eq!(at(0.0, -100.0, 6), Some(0));
        assert_eq!(at(-5.0, -100.0, 6), Some(0));
        assert_eq!(at(100.0, 0.0, 4), Some(1));
        assert_eq!(at(0.0, 100.0, 4), Some(2));
        assert_eq!(at(-100.0, 0.0, 4), Some(3));
        assert_eq!(at(20.0, 20.0, 4), None);
        assert_eq!(at(100.0, 0.0, 0), None);
        assert_eq!(
            [
                dial_at(0.0, -90.0),
                dial_at(-60.0, 60.0),
                dial_at(60.0, 60.0)
            ],
            [50, 0, 100]
        );
        assert_eq!(
            [short(350.0), short(-190.0), short(90.0)],
            [-10.0, 170.0, 90.0]
        )
    }
    #[test]
    fn pixels_from_letters() {
        assert_eq!(pixels(1, 1, "ff800080"), Some(vec![0, 64, 128, 128]));
        assert_eq!(pixels(1, 1, "ff8000"), None);
        assert_eq!(pixels(1, 1, "zz800080"), None)
    }
    #[test]
    fn on_the_screen() {
        let room = Rect::new(12.0, 12.0, 1000.0, 700.0);
        let r = inside((20.0, 690.0), 500.0, 92.0, room);
        assert_eq!((r.x, r.y), (12.0, 620.0))
    }
}
