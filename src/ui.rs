//! What every Quanta window shares: a list of things you can use, and one queue of what you did.
use crate::gfx::{Align, Gfx, INK, PANEL, Rect, SOFT, WHITE};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    time::Instant,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT},
    System::Power::POWERBROADCAST_SETTING,
    UI::{
        Accessibility::*, Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Start,
    App(String),
    Tray,
    Mic,
    Load,
    Quick,
    Language,
    Time,
    Window(isize),
    /// The X of a window's preview.
    CloseIt(isize),
    Small(u32, u32),
    Bright,
    Mute,
    Volume,
    List(u8),
    Flip(u8),
    Pick(u8, usize),
    /// How loud one app is.
    Loud(usize),
    Key,
    Cancel,
    Join,
    AddDevice,
    Air,
    Night,
    Gear,
    Back,
    AskOff,
    Stay,
    TurnOff,
    Whole,
    // Settings and the first start
    City,
    Town(usize),
    Auto,
    Begin,
    // Start
    Search,
    Clear,
    Go(String),
    More(u8),
    Jump(char),
    Letter(char),
    Account,
    Power,
    // Folders
    Folders,
    Card(u32),
    Thing(String),
    Disk(char),
    NewFolder,
    BackAll,
    Title,
    Naming,
    TakeOut,
    Bin,
    EmptyNo,
    EmptyYes,
    // Start, Folders and the clipboard
    Choice(usize),
    Undo,
    /// With everything you selected: 0 lets it go, 1 converts, 2 puts it in a folder, 3 into the Recycle Bin.
    /// In the clipboard: 0 stops choosing, 1 begins it, 2 deletes the chosen things and 3 all of them.
    Many(u8),
    // Clipboard
    Clip(u64),
    /// Pin, group, edit or delete.
    Tool(u64, u8),
    Tab(u32),
    NewTab,
    Pause,
    Area,
    Save,
    // Teleprompter
    Follow,
    Script,
    Done,
    Shut,
    Scripts,
    NewScript,
    /// Opens a script, or deletes it.
    Read(u32),
    Toss(u32),
    /// The row with text size and speed. True: bigger or faster.
    Looks,
    Size(bool),
    Speed(bool),
    // Task manager
    Span(u8),
    Meter(u8),
    Plot,
    Moment(u64),
    ToNow,
    Prog(u16),
    End(u16),
    No,
    Yes(u16),
    Choose,
    Again,
    ShowIt,
    Close,
    // Pointer
    Wear(u8),
    Role(u8),
    Glow,
    Glass,
    Redo,
    Brush(u8),
    Board,
    Try,
    Inside(u8),
    Rim(u8),
    /// Any colour, for the edge or for the inside.
    AnyInk(bool),
    Thick,
    Full,
    Mix(u8),
    // Converter
    Way(u8),
    Knob,
    Shrink,
    Tile(u32),
    LeaveOut(u32),
    Cut(u32),
    EveryPage,
    Make,
    Open,
    /// One of your games on the desktop.
    Play(usize),
    /// Something on the live cards below the games.
    Live(crate::live::Hit),
    /// The line at the foot of the strip: all windows away, or back.
    Bare,
    /// For the smaller panels in sheet.rs: which list, and which one in it.
    Do(u8, usize),
}
#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Button,
    Switch(bool),
    Slider(u8),
    /// A password.
    Field,
    Text,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub act: Act,
    pub r: Rect,
    pub name: String,
    pub kind: Kind,
}
pub enum Ev {
    Move(isize, f32, f32),
    Leave(isize),
    Down(isize, f32, f32),
    Up(isize, f32, f32, bool),
    /// The middle mouse button.
    Middle(isize, f32, f32),
    Wheel(isize, f32),
    /// Two fingers sideways.
    Side(isize, f32),
    Key(VIRTUAL_KEY, bool),
    Char(char),
    Escape,
    /// The Windows key.
    Start,
    /// Win+V.
    Clip,
    /// Win+T.
    Strip,
    /// Ctrl+Shift+Esc.
    Tasks,
    /// Another key, with its number in keys.rs.
    Hot(usize),
    /// A window asks for you.
    Calls(isize),
    /// A file hangs over the task manager, or not any more.
    Hang(bool),
    Dropped(String),
    /// Files hang over the notch, or not any more. And they are let go there.
    Near(bool),
    /// A link hangs over the notch.
    NearLink,
    Laid(Vec<String>),
    /// Another program shows the picture of something you drag.
    Drag,
    /// Files hang over the ring, move over it, leave it, or are let go. None: it is no file.
    Held(Vec<std::path::PathBuf>),
    Over(i32, i32),
    Gone,
    Let(Vec<std::path::PathBuf>, i32, i32),
    Copied,
    Lost(isize),
    /// Alt+F4.
    Shut(isize),
    Use(Act),
    Set(Act, u8),
    News,
    Changed,
    /// This window is gone.
    Dead(isize),
    Screens,
    Explorer,
    Display(bool),
    Bye,
}
/// What a window shows right now, for the mouse and for screen readers.
#[derive(Default, Clone)]
pub struct View {
    pub name: String,
    pub items: Vec<Item>,
    pub scale: f32,
    pub focus: Option<Act>,
}

pub const NEWS: u32 = WM_APP + 1;
pub const KEYS: u32 = WM_APP + 2;
thread_local! { static QUEUE: RefCell<VecDeque<Ev>> = RefCell::default(); static VIEWS: RefCell<HashMap<isize, View>> = RefCell::default(); static NO_FOCUS: RefCell<Vec<isize>> = RefCell::default(); static BEHIND: RefCell<Vec<isize>> = RefCell::default(); static CURSOR: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) }; static EXPLORER: u32 = unsafe { RegisterWindowMessageW(windows::core::w!("TaskbarCreated")) }; static SHELL: u32 = unsafe { RegisterWindowMessageW(windows::core::w!("SHELLHOOK")) }; }
thread_local! { static HALF: std::cell::Cell<u16> = const { std::cell::Cell::new(0) }; }
/// Most emoji come in two messages. The first half waits for the second.
fn letter(half: &std::cell::Cell<u16>, c: u16) -> Option<char> {
    let first = (0xD800..0xDC00).contains(&c);
    let was = half.replace(if first { c } else { 0 });
    if first {
        return None;
    }
    let both = [was, c].into_iter().filter(|c| *c != 0);
    char::decode_utf16(both).last()?.ok()
}
/// What Windows' shell hook says when a window asks for you.
const FLASH: usize = 0x8006;
pub fn push(e: Ev) {
    QUEUE.with_borrow_mut(|q| q.push_back(e))
}
/// Which of Windows' pointers the mouse shows over Quanta. None: the normal one.
pub fn pointer(id: Option<u32>) {
    if CURSOR.replace(id) != id {
        set_pointer(id.unwrap_or(IDC_ARROW.0 as u32))
    }
}
fn set_pointer(id: u32) {
    unsafe {
        if let Ok(c) = LoadCursorW(None, windows::core::PCWSTR(id as usize as *const u16)) {
            SetCursor(Some(c));
        }
    }
}
pub fn next() -> Option<Ev> {
    QUEUE.with_borrow_mut(VecDeque::pop_front)
}
pub fn show(h: HWND, v: View) {
    VIEWS.with_borrow_mut(|m| m.insert(h.0 as isize, v));
}
pub fn forget(h: HWND) {
    VIEWS.with_borrow_mut(|m| m.remove(&(h.0 as isize)));
    NO_FOCUS.with_borrow_mut(|v| v.retain(|x| *x != h.0 as isize));
}
pub fn view(h: isize) -> Option<View> {
    VIEWS.with_borrow(|m| m.get(&h).cloned())
}
pub fn hit(h: isize, x: f32, y: f32) -> Option<Item> {
    VIEWS.with_borrow(|m| {
        m.get(&h)?
            .items
            .iter()
            .rev()
            .find(|i| i.r.has(x, y))
            .cloned()
    })
}
/// The strip and its little windows never take the keyboard away from your program.
pub fn never_focus(h: HWND) {
    NO_FOCUS.with_borrow_mut(|v| v.push(h.0 as isize))
}
/// Until now this window left the keyboard alone, now you want to type in it.
pub fn may_focus(h: HWND) {
    NO_FOCUS.with_borrow_mut(|v| v.retain(|x| *x != h.0 as isize));
}
/// This window stays behind all others, while `on`.
pub fn behind(h: HWND, on: bool) {
    BEHIND.with_borrow_mut(|v| {
        v.retain(|x| *x != h.0 as isize);
        if on {
            v.push(h.0 as isize)
        }
    })
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        let id = h.0 as isize;
        let scale = VIEWS
            .with_borrow(|v| v.get(&id).map_or(1.0, |v| v.scale))
            .max(0.1);
        let at = || (b.0 as i16 as f32 / scale, (b.0 >> 16) as i16 as f32 / scale);
        match m {
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
                let (x, y) = at();
                push(Ev::Move(id, x, y))
            }
            WM_MOUSELEAVE => push(Ev::Leave(id)),
            WM_SETCURSOR if b.0 as u32 & 0xFFFF == HTCLIENT => {
                if let Some(c) = CURSOR.get() {
                    set_pointer(c);
                    return LRESULT(1);
                }
            }
            WM_LBUTTONDOWN => {
                SetCapture(h);
                let (x, y) = at();
                push(Ev::Down(id, x, y))
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let _ = ReleaseCapture();
                let (x, y) = at();
                push(Ev::Up(id, x, y, m == WM_RBUTTONUP))
            }
            WM_MBUTTONUP => {
                let (x, y) = at();
                push(Ev::Middle(id, x, y))
            }
            WM_MOUSEWHEEL => push(Ev::Wheel(id, (a.0 >> 16) as i16 as f32 / 120.0)),
            WM_MOUSEHWHEEL => push(Ev::Side(id, (a.0 >> 16) as i16 as f32 / 120.0)),
            WM_CLIPBOARDUPDATE => push(Ev::Copied),
            WM_KEYDOWN => push(Ev::Key(
                VIRTUAL_KEY(a.0 as u16),
                GetKeyState(if a.0 == VK_TAB.0 as usize {
                    VK_SHIFT.0
                } else {
                    VK_CONTROL.0
                } as i32)
                    < 0,
            )),
            WM_SYSKEYDOWN if a.0 == VK_F10.0 as usize => {
                push(Ev::Key(VK_F10, false));
                return LRESULT(0);
            }
            WM_CHAR => {
                if let Some(c) = HALF.with(|h| letter(h, a.0 as u16)).filter(|c| !c.is_control()) {
                    push(Ev::Char(c))
                }
            }
            WM_ACTIVATE if a.0 & 0xFFFF == 0 => push(Ev::Lost(id)),
            WM_MOUSEACTIVATE if NO_FOCUS.with_borrow(|v| v.contains(&id)) => {
                return LRESULT(MA_NOACTIVATE as isize);
            }
            WM_WINDOWPOSCHANGING if BEHIND.with_borrow(|v| v.contains(&id)) => {
                (*(b.0 as *mut WINDOWPOS)).hwndInsertAfter = HWND_BOTTOM
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => push(Ev::Screens),
            WM_POWERBROADCAST if a.0 == PBT_POWERSETTINGCHANGE as usize => {
                let s = &*(b.0 as *const POWERBROADCAST_SETTING);
                push(Ev::Display(s.Data[0] != 0))
            }
            WM_ENDSESSION if a.0 != 0 => {
                crate::clips::settle();
                crate::safety::restore();
                std::process::exit(0)
            }
            // Alt+F4 on the strip leaves the strip, and Quanta stays on.
            WM_SYSCOMMAND if a.0 as u32 & 0xFFF0 == SC_CLOSE => {
                push(Ev::Shut(id));
                return LRESULT(0);
            }
            WM_CLOSE => {
                // Alt+F4 in a panel closes that panel, not Quanta.
                let mine = NO_FOCUS.with_borrow(|v| v.contains(&id));
                push(if mine { Ev::Bye } else { Ev::Shut(id) });
                return LRESULT(0);
            }
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                BeginPaint(h, &mut p);
                let _ = EndPaint(h, &p);
                return LRESULT(0);
            }
            WM_GETOBJECT if b.0 as i32 == UiaRootObjectId => {
                if let Some(r) = crate::access::answer(h, a, b) {
                    return r;
                }
            }
            WM_DESTROY => crate::access::forget(h),
            NEWS => push(Ev::News),
            KEYS if a.0 == crate::keys::START => push(Ev::Start),
            KEYS if a.0 == crate::keys::CLIP => push(Ev::Clip),
            KEYS if a.0 == crate::keys::WALK => push(Ev::Strip),
            KEYS if a.0 == crate::keys::TASKS => push(Ev::Tasks),
            KEYS if a.0 == crate::keys::ESCAPE => push(Ev::Escape),
            KEYS => push(Ev::Hot(a.0)),
            _ if EXPLORER.with(|e| *e == m) => push(Ev::Explorer),
            _ if SHELL.with(|e| *e == m) && a.0 == FLASH => push(Ev::Calls(b.0)),
            _ => {}
        }
        DefWindowProcW(h, m, a, b)
    }
}

/// Values that glide to where they should be: hover light, switches, dots, rings.
pub struct Flow {
    all: HashMap<String, (f32, f32, Instant)>,
    pub moving: bool,
    pub still: bool,
}
impl Flow {
    pub fn new(still: bool) -> Flow {
        Flow {
            all: HashMap::new(),
            moving: false,
            still,
        }
    }
    pub fn at(&mut self, key: String, to: f32, ms: f32) -> f32 {
        if self.still {
            return to;
        }
        let e = self.all.entry(key).or_insert((to, to, Instant::now()));
        let p = (e.2.elapsed().as_secs_f32() * 1000.0 / ms).min(1.0);
        let now = e.0 + (e.1 - e.0) * p;
        if e.1 != to {
            *e = (now, to, Instant::now());
            self.moving = true
        } else if p < 1.0 {
            self.moving = true
        }
        now
    }
}
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].iter().fold(0, |c, s| {
        let f = |v: u32| ((v >> s) & 255) as f32;
        c | ((f(a) + (f(b) - f(a)) * t).round() as u32) << s
    })
}

/// One picture being drawn, and the list of things on it that you can use.
pub struct Page<'a> {
    pub g: &'a Gfx,
    pub flow: &'a mut Flow,
    pub hover: Option<Act>,
    pub down: Option<Act>,
    pub items: Vec<Item>,
    pub clip: Option<Rect>,
}
impl Page<'_> {
    /// Adds a thing you can use. Gives how much the mouse lights it up, 0 to 1.
    pub fn item(&mut self, act: Act, r: Rect, name: &str, kind: Kind) -> f32 {
        let on = self.hover.as_ref() == Some(&act);
        let glow = self.flow.at(format!("{act:?}"), on as u8 as f32, 120.0);
        let r = match self.clip {
            Some(c) => {
                let (t, b) = (r.y.max(c.y), (r.y + r.h).min(c.y + c.h));
                if b - t < 6.0 {
                    return glow;
                }
                Rect::new(r.x, t, r.w, b - t)
            }
            None => r,
        };
        self.items.push(Item {
            act,
            r,
            name: name.into(),
            kind,
        });
        glow
    }
    pub fn pressed(&self, act: &Act) -> f32 {
        if self.down.as_ref() == Some(act) && self.hover.as_ref() == Some(act) {
            0.92
        } else {
            1.0
        }
    }
    /// A small filled button with words. `go`: the main one.
    pub fn button(&mut self, act: Act, r: Rect, name: &str, go: bool) {
        let l = self.item(act, r, name, Kind::Button);
        self.g.pill(
            r,
            11.0,
            (
                if go {
                    mix(INK, WHITE, l)
                } else {
                    mix(0x262B2D, 0x353B3D, l)
                },
                1.0,
            ),
        );
        self.g.text(
            name,
            r,
            13.5,
            400,
            Align::Center,
            (if go { 0x08090A } else { INK }, 1.0),
        )
    }
    pub fn switch(&mut self, act: Act, x: f32, y: f32, name: &str, on: bool, green: u32) {
        let r = Rect::new(x, y, 44.0, 26.0);
        let p = self.flow.at(format!("knob{act:?}"), on as u8 as f32, 160.0);
        let p = ease([0.2, 0.0, 0.0, 1.0], p);
        self.item(act, r, name, Kind::Switch(on));
        self.g.pill(r, 13.0, (WHITE, 0.12 + 0.14 * p));
        self.g.dot(
            x + 13.0 + 18.0 * p,
            y + 13.0,
            9.0,
            (mix(0x949B99, green, p), 1.0),
        )
    }
    pub fn slider(&mut self, act: Act, r: Rect, name: &str, v: u8, green: u32) {
        let held = self.down.as_ref() == Some(&act);
        self.item(act, r, name, Kind::Slider(v));
        let (y, f) = (r.y + r.h / 2.0, v as f32 / 100.0);
        let x = r.x + 9.0 + (r.w - 18.0) * f;
        self.g
            .pill(Rect::new(r.x, y - 2.0, r.w, 4.0), 2.0, (WHITE, 0.2));
        self.g.pill(
            Rect::new(r.x, y - 2.0, (x - r.x).max(4.0), 4.0),
            2.0,
            (INK, 1.0),
        );
        self.g.dot(x, y, 13.0, (PANEL, 1.0));
        self.g.dot(x, y, 9.0, (if held { green } else { INK }, 1.0))
    }
    /// The soft light behind a row or an icon button.
    pub fn light(&self, r: Rect, radius: f32, a: f32) {
        if a > 0.01 {
            self.g.pill(r, radius, (WHITE, 0.075 * a))
        }
    }
    pub fn round_button(&mut self, act: Act, x: f32, y: f32, name: &str) -> u32 {
        let r = Rect::new(x, y, 40.0, 40.0);
        let l = self.item(act, r, name, Kind::Button);
        self.light(r, 12.0, l);
        mix(SOFT, WHITE, l)
    }
}
/// Where on a slider you are, 0 to 100.
pub fn slide_value(r: &Rect, x: f32) -> u8 {
    ((x - r.x - 9.0) / (r.w - 18.0) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8
}

/// The curves of the design page, like cubic-bezier(.05,.7,.1,1).
pub fn ease(c: [f32; 4], t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let f = |a: f32, b: f32, s: f32| {
        3.0 * a * s * (1.0 - s) * (1.0 - s) + 3.0 * b * s * s * (1.0 - s) + s * s * s
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..18 {
        let m = (lo + hi) / 2.0;
        if f(c[0], c[2], m) < t { lo = m } else { hi = m }
    }
    f(c[1], c[3], (lo + hi) / 2.0)
}
#[cfg(test)]
mod tests {
    #[test]
    fn emoji_in_two_halves() {
        let h = std::cell::Cell::new(0);
        let all: Vec<char> = "aک😀b".encode_utf16().filter_map(|c| super::letter(&h, c)).collect();
        assert_eq!(all, ['a', 'ک', '😀', 'b']);
        // A lost half never spoils the next letter.
        assert_eq!(super::letter(&h, 0xD83D), None);
        assert_eq!(super::letter(&h, 97), Some('a'));
        assert_eq!(super::letter(&h, 0xDE00), None);
    }
    #[test]
    fn curves() {
        let c = [0.05, 0.7, 0.1, 1.0];
        assert_eq!(super::ease(c, 0.0), 0.0);
        assert_eq!(super::ease(c, 1.0), 1.0);
        let v: Vec<f32> = (0..=20).map(|i| super::ease(c, i as f32 / 20.0)).collect();
        assert!(v.windows(2).all(|w| w[1] >= w[0]) && v[5] > 0.7);
        assert!((super::ease([0.0, 0.0, 1.0, 1.0], 0.5) - 0.5).abs() < 0.01);
    }
    #[test]
    fn sliders() {
        let r = super::Rect::new(60.0, 0.0, 254.0, 40.0);
        assert_eq!(
            [0.0, 69.0, 187.0, 305.0, 900.0].map(|x| super::slide_value(&r, x)),
            [0, 0, 50, 100, 100]
        );
        assert_eq!(super::mix(0, 0xFFFFFF, 0.5), 0x808080);
    }
}
