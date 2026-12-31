//! The running desktop: stars, strip, small windows and quick settings, and what every press does.
use crate::{
    apps::{self, Apps},
    bar::{self, Bar, Carry, Landed},
    bits::{self, Entry, Note, Shelf},
    clips::Clips,
    cursor::{self, Look},
    find::{self, Docs},
    folders::{self, Folders},
    games::Games,
    gfx::*,
    keys, names,
    notify::Mail,
    pins,
    playing::{Playing, Say, Song},
    drawer::Drawer,
    pointer::{self, Pointer},
    prompt::{self, Prompter},
    quick::{self, CABLE, CARD, Facts, OUT, PLANE, Quick, Side, TOOTH, Typed, WAVE, WIDE, WIFI, horn},
    recent, remind,
    ring::{By, Out, Ring, Shake},
    safety,
    setup::{self, Settings},
    side,
    skin,
    sky::{self, Sky, Stars},
    spot::{self, Spot},
    start::{self, Kit, Start},
    sys::{self, *},
    tasks::{self, Tasks},
    tray,
    ui::{self, *},
    watch::{Order, Reply, Watch},
    live::Live,
    weather::{self, Weather},
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{atomic::Ordering::SeqCst, mpsc::Receiver},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{
            DataExchange::AddClipboardFormatListener, LibraryLoader::GetModuleHandleW, Power::*,
            SystemServices::GUID_CONSOLE_DISPLAY_STATE, Threading::*,
        },
        UI::{Accessibility::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub mod more;
mod news;
pub mod notch;
mod second;
mod stuff;
/// The row with a song under the previews, and its buttons for Act::Do.
const SONG: f32 = 38.0;
const PLAY: u8 = 9;

const STRIP: f32 = 64.0;
const CELL: f32 = 41.0;
const TOP: f32 = 112.0;
const FOOT: f32 = 299.0;
/// How far a panel's window reaches past the panel, for its shadow. On the left it starts at the strip.
const LEFT: f32 = 10.0;
const EDGE: f32 = 44.0;

enum What {
    Start(Start),
    Folders(Folders),
    Quick(Quick),
    Tray(Vec<tray::Icon>),
    Clips(Box<Bar>),
    Tasks(Box<Tasks>),
    Pointer(Box<Pointer>),
    /// The right mouse button on the stars.
    Spot(Box<Spot>),
    Peek {
        key: String,
        y: f32,
        app: String,
        wins: Vec<(HWND, String)>,
        thumbs: Vec<isize>,
    },
    /// One of the smaller panels. They bring everything themselves.
    Sheet(Box<dyn crate::sheet::Sheet>),
}
struct Panel {
    s: Surface,
    what: What,
    r: Rect,
    from: f32,
    began: Instant,
    closing: Option<Instant>,
    focus: Option<Act>,
    keys: bool,
    /// How much of the window is there for the mouse, its width and height. 0: all of it.
    cut: (f32, f32),
}
/// The thing you carry out of the clipboard bar.
struct Ghost {
    s: Surface,
    id: u64,
    /// Where you hold it, in design units.
    hold: (f32, f32),
    /// On its way home or into a group: from, to, since when.
    fly: Option<((f32, f32), Landed, Instant)>,
}
/// The room around it for its shadow.
const ROUND: f32 = 30.0;
/// What was on before airplane mode, also after Quanta starts again.
const AIR: &str = "air.txt";
/// The teleprompter in its window under the webcam.
struct Prompt {
    s: Surface,
    p: Prompter,
    /// The middle of its top edge on the screen, and whether it hangs from the top there.
    at: ((i32, i32), bool),
    /// You hold it: where the mouse was, where the box was, and whether it moves.
    hold: Option<((i32, i32), (i32, i32), bool)>,
    began: Instant,
    closing: Option<Instant>,
    cut: RECT,
    dirty: bool,
    drawn: Instant,
    wake: Option<Instant>,
}
struct Tip {
    s: Surface,
    now: Option<(String, f32, Instant)>,
    shown: bool,
}

struct Desk {
    g: Rc<Gfx>,
    still: bool,
    /// The background stands still: like everything else, or because the laptop runs on its battery.
    calm: bool,
    /// When the background moved last.
    moved: Instant,
    screen: RECT,
    scale: f32,
    w: f32,
    h: f32,
    monitors: Vec<(RECT, u32)>,
    skies: Vec<Sky>,
    seen: Vec<bool>,
    awake: bool,
    raised: bool,
    drift: f32,
    drawn: Instant,
    strip: Surface,
    dust: Option<Stars>,
    edge: HWND,
    notch: notch::Notch,
    /// Two invisible pixels in the middle of the top edge, for the tools.
    brow: HWND,
    drop_at: Option<Instant>,
    clips: Clips,
    ghost: Option<Ghost>,
    prompter: Option<Prompt>,
    ring: Option<Box<Ring>>,
    /// A file is dragged somewhere: does it shake?
    shake: Option<Shake>,
    tip: Tip,
    panel: Option<Panel>,
    flow: Flow,
    light: Flow,
    apps: Apps,
    album: tray::Album,
    shelf: Shelf,
    mail: Mail,
    playing: Playing,
    /// The newest notification you have seen.
    mail_seen: i64,
    cards: Option<news::Cards>,
    /// Every installed app, and the ones you pinned to Start.
    entries: Vec<Entry>,
    pins: Vec<String>,
    installed: Option<Receiver<Vec<Entry>>>,
    finder: names::Finder,
    docs: Option<Docs>,
    turn: u32,
    set: Settings,
    /// Quanta starts with Windows. Wallpaper Engine is running. Both as they were when Quanta last looked.
    auto: bool,
    wall: bool,
    /// Wallpaper Engine was running when Quanta started, and you do not know it yet.
    warn: bool,
    weather: Weather,
    now: Option<(weather::Now, Instant)>,
    games: Games,
    /// The game you started, until its window is there.
    starts: Option<(usize, Instant)>,
    live: Live,
    /// The cards on the desktop changed. With still stars nothing else draws them soon.
    side_new: bool,
    sky_at: Option<Instant>,
    /// Where the keyboard is on the strip.
    walk: Option<Act>,
    tip_at: Option<Instant>,
    wake_at: Option<Instant>,
    tray: HWND,
    load: Load,
    watch: Watch,
    /// The task manager lost the keyboard while you held the mouse button, maybe with a file.
    /// The mouse pointers you chose, and when Windows gets them.
    look: Look,
    wear_at: Option<Instant>,
    worn: u64,
    lost_at: Option<Instant>,
    helper: Helper,
    sys: Sys,
    out: Option<Sound>,
    mic: Option<Sound>,
    vol: Option<u8>,
    mic_off: Option<bool>,
    night: bool,
    before: Option<(bool, bool)>,
    front: HWND,
    open: bool,
    full: bool,
    stay: bool,
    over: bool,
    shown: bool,
    slide: (f32, f32, Instant),
    scroll: f32,
    spin: Option<Instant>,
    at: isize,
    hover: Option<(isize, Act)>,
    /// Where the mouse was when it last chose something in a panel.
    rest: (i32, i32),
    down: Option<(isize, Act)>,
    minute: u16,
    dirty: bool,
    panel_dirty: bool,
    hook: HWINEVENTHOOK,
    /// Windows has no taskbar yet, so Quanta looks again soon.
    bar_at: Option<Instant>,
    late: bool,
    /// When Quanta starts Windows' own desktop again, because it is gone.
    shell_at: Option<Instant>,
    refresh_at: Option<Instant>,
    hide_at: Option<Instant>,
    edge_at: Option<Instant>,
    peek_at: Option<(Instant, String, f32)>,
    unpeek_at: Option<Instant>,
    screens_at: Option<Instant>,
    tick_at: Instant,
    look_at: Instant,
    beat: u32,
    more: more::More,
    drawer: Drawer,
    dues: remind::Dues,
}

fn ms(n: u64) -> Option<Instant> {
    Some(Instant::now() + Duration::from_millis(n))
}
fn due(t: &mut Option<Instant>) -> bool {
    if t.is_some_and(|t| t <= Instant::now()) {
        *t = None;
        true
    } else {
        false
    }
}
unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    e: u32,
    h: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == 0 && child == 0 && unsafe { GetAncestor(h, GA_ROOT) } == h {
        // Windows shows what you drag in a small window of its own. So at rest nothing has to watch the mouse.
        if e == EVENT_OBJECT_SHOW {
            match apps::class(h).as_str() {
                "SysDragImage" => ui::push(Ev::Drag),
                apps::SIGN => apps::hide_sign(h),
                _ => {}
            }
        }
        ui::push(Ev::Changed)
    } else if object == 0 && child == 0 && !unsafe { IsWindow(Some(h)) }.as_bool() {
        ui::push(Ev::Dead(h.0 as isize))
    }
}
/// The Windows key does not make us the program you use, as a click does. So Quanta borrows that right for a moment.
pub fn take_front(h: HWND) {
    unsafe {
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            let (me, now) = (
                GetCurrentThreadId(),
                GetWindowThreadProcessId(GetForegroundWindow(), None),
            );
            let _ = AttachThreadInput(me, now, true);
            let _ = SetForegroundWindow(h);
            let _ = AttachThreadInput(me, now, false);
        }
        if GetForegroundWindow() != h {
            // Who pressed a key last may choose what is in front. This key means nothing to any program.
            keys::dummy();
            let _ = SetForegroundWindow(h);
        }
        let _ = SetFocus(Some(h));
    }
}
fn mouse() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}
fn monitors() -> Vec<(RECT, u32)> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
        unsafe {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            (*(l.0 as *mut Vec<(RECT, u32)>)).push((*r, x))
        }
        TRUE
    }
    let mut v: Vec<(RECT, u32)> = vec![];
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut v as isize)) };
    v.sort_by_key(|(r, _)| (r.left, r.top) != (0, 0));
    // For tests: one screen plays two.
    if let (true, [(r, dpi)]) = (std::env::var_os("QUANTA_HALVES").is_some(), &v[..]) {
        let (r, dpi, mid) = (*r, *dpi, (r.left + r.right) / 2);
        v = vec![
            (RECT { right: mid, ..r }, dpi),
            (RECT { left: mid, ..r }, dpi),
        ]
    }
    v
}
fn frame(h: HWND) -> RECT {
    unsafe {
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            let _ = GetWindowRect(h, &mut r);
        }
        r
    }
}
/// True when these windows together leave nothing of the screen to see.
fn covered(screen: &RECT, windows: &[RECT]) -> bool {
    unsafe {
        let left = CreateRectRgnIndirect(screen);
        let mut kind = SIMPLEREGION;
        for r in windows {
            let w = CreateRectRgn(r.left - 2, r.top - 2, r.right + 2, r.bottom + 2);
            kind = CombineRgn(Some(left), Some(left), Some(w), RGN_DIFF);
            let _ = DeleteObject(w.into());
        }
        let _ = DeleteObject(left.into());
        kind == NULLREGION
    }
}
/// A film or a game fills the whole screen and has no title bar. A window with one is only big, even when it reaches past the edges.
fn fills(r: &RECT, screen: &RECT, style: u32) -> bool {
    let over = r.left <= screen.left
        && r.top <= screen.top
        && r.right >= screen.right
        && r.bottom >= screen.bottom;
    let titled = style & WS_CAPTION.0 == WS_CAPTION.0;
    over && style & WS_MAXIMIZE.0 == 0 && (!titled || r == screen)
}
/// Invisible pixels that notice the mouse.
fn line(x: i32, y: i32, w: i32, h: i32) -> Result<HWND> {
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    unsafe {
        let me = Some(HINSTANCE(GetModuleHandleW(None)?.0));
        CreateWindowExW(
            ex,
            w!("QuantaEdge"),
            None,
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            me,
            None,
        )
    }
}
fn meets(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Runs until the off signal. `off` is the event the off switch sets.
pub fn run(off: HANDLE) -> Result<()> {
    unsafe {
        let timer = CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )?;
        let mut d = Desk::new()?;
        d.dress();
        // A slow disk must not hold up the desktop.
        std::thread::spawn(crate::fetch::homes);
        d.ask_screens()?;
        let watch = |a, b| {
            SetWinEventHook(
                a,
                b,
                None,
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        for (a, b) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            watch(a, b);
        }
        loop {
            if !d.hear()? {
                return Ok(());
            }
            d.time()?;
            d.draw()?;
            let wait = d
                .next()
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1));
            SetWaitableTimer(
                timer,
                &-(wait.as_nanos() as i64 / 100),
                0,
                None,
                None,
                false,
            )?;
            if MsgWaitForMultipleObjectsEx(
                Some(&[off, timer]),
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            ) == WAIT_OBJECT_0
            {
                return Ok(());
            }
            // Never more than a few at once: the off signal must get through even when messages flood in.
            let mut m = MSG::default();
            for _ in 0..64 {
                if !PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    break;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
                // At once: later Ctrl and Shift may be up again, and a click would open what it should select.
                if !d.hear()? {
                    return Ok(());
                }
            }
        }
    }
}

impl Desk {
    fn new() -> Result<Desk> {
        unsafe {
            let g = Gfx::new()?;
            let monitors = monitors();
            let (screen, dpi) = *monitors.first().ok_or_else(Error::empty)?;
            let scale = dpi as f32 / 96.0;
            let mut motion = BOOL(1);
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut motion).cast()),
                Default::default(),
            );
            let still = !motion.as_bool();
            let mut skies = vec![];
            for (i, (r, dpi)) in monitors.iter().enumerate() {
                let s = Surface::new(
                    &g,
                    w!("QuantaSky"),
                    Some(ui::proc),
                    WS_EX_NOACTIVATE,
                    w!("Quanta"),
                    *r,
                    *dpi as f32 / 96.0,
                )?;
                ui::behind(s.hwnd, true);
                ui::never_focus(s.hwnd);
                ui::show(
                    s.hwnd,
                    View {
                        name: "Quanta".into(),
                        scale: s.scale,
                        ..Default::default()
                    },
                );
                let mut k = Sky::new(&g, s, i == 0);
                k.draw(&g, 0.0, still, None, false, None)?;
                let _ = SetWindowPos(
                    k.surface.hwnd,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                skies.push(k)
            }
            let r = RECT {
                right: screen.left + (STRIP * scale).round() as i32,
                ..screen
            };
            let strip = Surface::new(
                &g,
                safety::STRIP_CLASS,
                Some(ui::proc),
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("Quanta strip"),
                r,
                scale,
            )?;
            ui::never_focus(strip.hwnd);
            let (w, h) = (
                (screen.right - screen.left) as f32 / scale,
                (screen.bottom - screen.top) as f32 / scale,
            );
            let tip = Surface::new(
                &g,
                w!("QuantaTip"),
                Some(ui::proc),
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("Quanta"),
                RECT {
                    left: 0,
                    top: 0,
                    right: (480.0 * scale) as i32,
                    bottom: (50.0 * scale) as i32,
                },
                scale,
            )?;
            ui::never_focus(tip.hwnd);
            // Two invisible pixels at the left edge that notice the mouse.
            let me = Some(HINSTANCE(GetModuleHandleW(None)?.0));
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(ui::proc),
                hInstance: me.unwrap(),
                lpszClassName: w!("QuantaEdge"),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
            let edge = line(screen.left, screen.top, 2, screen.bottom - screen.top)?;
            ui::never_focus(edge);
            let wide = (420.0 * scale) as i32;
            let brow = line((screen.left + screen.right - wide) / 2, screen.top, wide, 2)?;
            ui::never_focus(brow);
            let notch = notch::Notch::new(&g, &screen, scale)?;
            let _ = AddClipboardFormatListener(strip.hwnd);
            let _ = RegisterPowerSettingNotification(
                HANDLE(strip.hwnd.0),
                &GUID_CONSOLE_DISPLAY_STATE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            let helper = Helper::new(strip.hwnd, ui::NEWS);
            keys::catch(strip.hwnd, ui::KEYS);
            let _ = RegisterShellHookWindow(strip.hwnd);
            sys::watch_light(strip.hwnd, ui::KEYS);
            let set = Settings::load();
            let wall = setup::wallpaper();
            let to = strip.hwnd.0 as isize;
            helper.ask(Ask::Look(true));
            let now = Instant::now();
            let mut d = Desk {
                dust: Stars::strip(&g, STRIP, h),
                seen: vec![true; skies.len()],
                tray: HWND::default(),
                still,
                calm: still,
                moved: now,
                screen,
                scale,
                w,
                h,
                monitors,
                skies,
                awake: true,
                raised: false,
                drift: 0.0,
                drawn: now,
                strip,
                edge,
                notch,
                brow,
                drop_at: None,
                mail: Mail::new(to, ui::NEWS, set.cards),
                mail_seen: 0,
                playing: Playing::new(to, ui::NEWS),
                cards: None,
                clips: Clips::new(to, ui::NEWS),
                ghost: None,
                prompter: None,
                ring: None,
                shake: None,
                tip: Tip {
                    s: tip,
                    now: None,
                    shown: false,
                },
                panel: None,
                flow: Flow::new(still),
                light: Flow::new(still),
                apps: Apps::default(),
                album: Default::default(),
                shelf: Shelf::new(to, ui::NEWS),
                entries: vec![],
                pins: vec![],
                installed: Some(bits::installed(to, ui::NEWS)),
                finder: names::Finder::new(set.whole, to, ui::NEWS),
                docs: None,
                turn: 0,
                auto: false,
                wall,
                warn: wall && set.met,
                weather: Weather::new(to, ui::NEWS),
                now: None,
                games: Games::new(to, ui::NEWS),
                live: Live::new(to, ui::NEWS),
                starts: None,
                side_new: false,
                sky_at: set.city.as_ref().map(|_| now),
                walk: None,
                tip_at: None,
                set,
                wake_at: None,
                load: Load::default(),
                watch: Watch::new(to, ui::NEWS),
                lost_at: None,
                look: cursor::load(),
                wear_at: ms(150),
                worn: 0,
                helper,
                sys: Sys::default(),
                out: Sound::output(),
                mic: Sound::microphone(),
                vol: None,
                mic_off: None,
                night: false,
                before: bits::load(AIR).and_then(|t| {
                    let (w, b) = t.split_once(' ')?;
                    Some((w.parse().ok()?, b.parse().ok()?))
                }),
                front: HWND::default(),
                open: false,
                full: false,
                stay: false,
                over: false,
                shown: false,
                slide: (-STRIP, -STRIP, now),
                scroll: 0.0,
                spin: None,
                at: 0,
                hover: None,
                rest: (0, 0),
                down: None,
                minute: 99,
                dirty: true,
                panel_dirty: false,
                hook: HWINEVENTHOOK::default(),
                bar_at: None,
                late: false,
                shell_at: None,
                refresh_at: None,
                hide_at: None,
                edge_at: None,
                peek_at: None,
                unpeek_at: None,
                screens_at: None,
                tick_at: now,
                look_at: now + Duration::from_secs(15),
                beat: 0,
                more: Default::default(),
                drawer: Drawer::load(),
                dues: remind::Dues::load(),
                g,
            };
            d.tuned();
            d.scenes();
            d.load_again();
            d.drawer.watch(d.strip.hwnd.0 as isize, ui::NEWS);
            bar::open_door(d.brow);
            d.meet_bar()?;
            d.load.look();
            d.apps.load(&d.g);
            d.listen();
            d.sides()?;
            d.refresh();
            setup::start_sooner();
            if !d.set.met && std::env::var_os("QUANTA_QUIET").is_none() {
                d.show_first()?
            }
            Ok(d)
        }
    }

    // ---- What is true right now
    fn has_panel(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| {
            p.closing.is_none() && (p.keys || !matches!(p.what, What::Peek { .. }))
        })
    }
    fn has_bar(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel {
                what: What::Clips(_),
                closing: None,
                ..
            })
        )
    }
    fn wanted(&self) -> bool {
        !self.open || self.stay || self.walk.is_some() || self.has_panel() && !self.has_bar()
    }
    fn listen(&mut self) {
        let v = self
            .out
            .as_ref()
            .map(|o| if o.muted() { 0 } else { o.level() });
        let m = self.mic.as_ref().map(Sound::muted);
        if (v, m) != (self.vol, self.mic_off) {
            self.vol = v;
            self.mic_off = m;
            self.dirty = true;
            self.panel_dirty = true
        }
        if m == Some(true) {
            if let Some(p) = &mut self.prompter {
                p.p.muted();
                p.dirty = true
            }
        }
    }
    fn refresh(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        if !front.is_invalid() && safety::pid(front) != std::process::id() && front != self.front {
            self.front = front;
            self.dirty = true
        }
        let all = apps::windows();
        let up: Vec<(HWND, RECT)> = all
            .iter()
            .filter(|h| !unsafe { IsIconic(**h) }.as_bool())
            .map(|h| (*h, frame(*h)))
            .collect();
        let rects: Vec<RECT> = up.iter().map(|x| x.1).collect();
        // Win+D brings Windows' own desktop to the front, above the stars. They go above it again, twice, because Windows moves it once more.
        let bare = if safety::pid(front) == std::process::id() {
            self.raised
        } else {
            matches!(apps::class(front).as_str(), "Progman" | "WorkerW")
        };
        let put = |after: HWND| {
            for s in &self.skies {
                ui::behind(s.surface.hwnd, after == HWND_BOTTOM);
                let _ = unsafe {
                    SetWindowPos(
                        s.surface.hwnd,
                        Some(after),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    )
                };
            }
        };
        if bare {
            put(HWND_TOPMOST);
            put(HWND_NOTOPMOST);
            if !self.raised {
                self.refresh_at = ms(300)
            }
        } else if self.raised {
            put(HWND_BOTTOM)
        }
        self.raised = bare;
        self.games.look(front, &self.entries);
        // In a test the background goes on under the windows, so its cost can be measured.
        let test = std::env::var_os("QUANTA_SEEN").is_some();
        for (i, (m, _)) in self.monitors.iter().enumerate() {
            self.seen[i] = bare || !covered(m, &rects) || test
        }
        let open = !bare && rects.iter().any(|r| meets(r, &self.screen));
        if open && !self.open && self.over {
            self.stay = true
        }
        self.open = open;
        self.full = up.iter().any(|(h, r)| {
            *h == front
                && fills(r, &self.screen, unsafe { GetWindowLongPtrW(*h, GWL_STYLE) }
                    as u32)
        });
        keys::FULL.store(self.full, SeqCst);
        self.more_refresh(&all);
        if self.apps.refresh(&self.g, &all) {
            self.dirty = true;
            self.scroll = self.scroll.min(self.over_scroll());
            self.peek_again()
        }
        self.notch.under(!bare && rects.iter().any(|r| meets(r, &self.notch.place)));
        self.side_windows(&up);
        self.follow();
    }
    /// Windows' own taskbar goes as soon as it is there. At sign-in Quanta is there first.
    fn meet_bar(&mut self) -> Result<()> {
        if !safety::hide(&mut self.hook) {
            self.late = true;
            let now = Instant::now();
            let at = *self.shell_at.get_or_insert(now + Duration::from_secs(30));
            if at <= now {
                self.shell_at = Some(now + Duration::from_secs(300));
                std::thread::spawn(safety::bring_shell);
            }
            let soon = at > now && at - now <= Duration::from_secs(30);
            self.bar_at = ms(if soon { 30 } else { 500 });
            return Ok(());
        }
        self.shell_at = None;
        if self.tray.is_invalid() {
            self.tray = tray::begin()?
        } else {
            // Explorer began again and knows nothing of it.
            tray::lead(self.tray)
        }
        tray::first(self.tray);
        if std::mem::take(&mut self.late) {
            // Now Windows has the rest ready too, such as your apps and their pictures.
            self.apps.load(&self.g);
            self.installed = Some(bits::installed(self.strip.hwnd.0 as isize, ui::NEWS));
            self.refresh();
            self.dirty = true
        }
        Ok(())
    }
    /// Slides the strip in or out, and sets the edge that calls it back.
    fn follow(&mut self) {
        let want = self.wanted();
        if want == self.shown {
            return self.edge();
        }
        self.shown = want;
        let x = self.place();
        self.slide = (x, if want { 0.0 } else { -STRIP - 1.0 }, Instant::now());
        if want {
            self.strip.slide(x);
            self.strip.show(self.screen.left, self.screen.top);
            self.dirty = true;
            self.listen();
            self.load.look();
            self.helper.ask(Ask::Look(false));
            // Under the mouse it would be gone at once.
            if !self.over && std::mem::take(&mut self.warn) {
                self.say(
                    "Wallpaper Engine is running too. Please close it to save battery.".into(),
                    31.0,
                );
                self.tip_at = ms(12_000)
            }
        } else {
            self.tip.now = None;
            self.peek_at = None;
            self.over = false;
            self.stay = false;
            if matches!(
                self.panel,
                Some(Panel {
                    what: What::Peek { .. },
                    ..
                })
            ) {
                self.close()
            }
        }
        self.edge();
    }
    fn edge(&self) {
        let peek = matches!(&self.panel, Some(p) if matches!(p.what, What::Peek { .. }));
        for (h, off) in [
            (self.edge, self.shown),
            (
                self.brow,
                self.panel.is_some() && !peek
                    || self.prompter.as_ref().is_some_and(|p| p.at.1)
                    || self.notch.speaks(),
            ),
        ] {
            let show = if off || self.full {
                SW_HIDE
            } else {
                SW_SHOWNOACTIVATE
            };
            let _ = unsafe { ShowWindow(h, show) };
        }
    }
    fn place(&self) -> f32 {
        let (from, to, t) = self.slide;
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        if self.still {
            return to;
        }
        let p = if to == 0.0 {
            ease([0.05, 0.7, 0.1, 1.0], ms / 260.0)
        } else {
            ease([0.3, 0.0, 1.0, 1.0], ms / 170.0)
        };
        from + (to - from) * p
    }
    fn sliding(&self) -> bool {
        !self.still && self.slide.0 != self.slide.1 && self.slide.2.elapsed().as_millis() < 280
    }
    fn facts<'a>(
        sys: &'a Sys,
        vol: Option<u8>,
        night: bool,
        air: bool,
        set: &'a Settings,
        auto: bool,
        wall: bool,
    ) -> Facts<'a> {
        Facts {
            sys,
            vol,
            battery: sys::battery(),
            night,
            air,
            set,
            auto,
            wall,
        }
    }
    fn over_scroll(&self) -> f32 {
        (self.apps.list.len() as f32 * CELL - (self.h - TOP - FOOT)).max(0.0)
    }

    // ---- Time
    fn moving(&self) -> bool {
        self.sliding()
            || self.flow.moving
            || self.light.moving
            || self.ring.as_ref().is_some_and(|r| r.moving())
            || self.spin.is_some()
            || self.notch.moving()
            || self.more_moving()
            || self.ghost.as_ref().is_some_and(|g| g.fly.is_some())
            || self
                .tip
                .now
                .as_ref()
                .is_some_and(|t| t.2.elapsed().as_millis() < 130)
            || self.panel.as_ref().is_some_and(|p| {
                p.closing.is_some() || p.began.elapsed().as_millis() < 290 || p.what.moving()
            })
    }
    fn starry(&self) -> bool {
        self.awake && !self.calm && self.seen.contains(&true)
    }
    /// How long one picture of the background stays, in milliseconds.
    fn gap(&self) -> u64 {
        crate::scene::wait(self.set.scene)
    }
    /// The cards change at most so often. A list that turns goes smoothly.
    fn side_gap(&self) -> u64 {
        if self.live.gliding() { 15 } else { 32 }
    }
    /// Your background, on every screen.
    fn scenes(&mut self) {
        for s in &mut self.skies {
            s.choose(&self.g, self.set.scene)
        }
        self.rests();
        self.side_new = true
    }
    fn rests(&mut self) {
        let battery = self.set.scene > 0 && self.set.rest && sys::battery().is_some_and(|b| !b.1);
        self.calm = self.still || battery
    }
    fn next(&self) -> Instant {
        let mut t = self.tick_at;
        for x in [
            self.bar_at,
            self.refresh_at,
            self.hide_at,
            self.edge_at,
            self.drop_at,
            self.unpeek_at,
            self.screens_at,
            self.wake_at,
            self.lost_at,
            self.wear_at,
            self.tip_at,
            self.peek_at.as_ref().map(|p| p.0),
            self.more_next(),
            self.notch_next(),
            self.side_next(),
            self.prompter.as_ref().and_then(|p| p.wake),
            self.ring.as_ref().and_then(|r| r.wake()),
            self.shake.as_ref().map(|s| s.next),
            self.panel.as_ref().and_then(|p| match &p.what {
                What::Pointer(p) => p.turn_at,
                _ => None,
            }),
        ]
        .into_iter()
        .flatten()
        {
            t = t.min(x)
        }
        if self.moving() {
            t = t.min(Instant::now() + Duration::from_millis(8))
        }
        if self.prompter.as_ref().is_some_and(Prompt::moving) {
            t = t.min(Instant::now() + Duration::from_millis(12))
        }
        if self.starry() {
            t = t.min(self.moved + Duration::from_millis(self.gap()));
            if self.side_new {
                t = t.min(self.drawn + Duration::from_millis(self.side_gap() + 1))
            }
        }
        t
    }
    fn time(&mut self) -> Result<()> {
        if due(&mut self.bar_at) {
            self.meet_bar()?
        }
        if due(&mut self.refresh_at) {
            self.refresh()
        }
        if due(&mut self.edge_at) {
            self.stay = true;
            self.over = true;
            self.follow()
        }
        if due(&mut self.drop_at) {
            self.show_bar(true)?
        }
        if due(&mut self.hide_at) {
            self.stay = false;
            if !self.has_panel() {
                self.close()
            }
            self.follow()
        }
        self.shaking()?;
        if self.ring.as_mut().is_some_and(|r| r.time()) {
            self.close_ring()
        }
        if due(&mut self.unpeek_at)
            && matches!(
                self.panel,
                Some(Panel {
                    what: What::Peek { .. },
                    ..
                })
            )
        {
            self.close()
        }
        if due(&mut self.tip_at) {
            self.tip.now = None
        }
        if due(&mut self.wear_at) {
            cursor::wear(&self.g, &self.look, self.scale);
            self.worn = cursor::mark();
            let _ = cursor::save(&self.look);
        }
        if due(&mut self.lost_at) {
            let held = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
            // Let go over the panel: the file arrives in a moment.
            if held || self.with_tasks(|t, _, _| t.hang) == Some(true) {
                self.lost_at = ms(150)
            } else if self.with_tasks(|t, _, _| t.picking) == Some(false) && !self.in_front() {
                self.close()
            }
        }
        if due(&mut self.wake_at) {
            self.panel_dirty = true;
            self.with_tasks(|t, w, _| t.due(w));
            let note = match self.panel.as_mut().map(|p| &mut p.what) {
                Some(What::Start(s)) => &mut s.note,
                Some(What::Folders(f)) => &mut f.note,
                Some(What::Clips(b)) => &mut b.note,
                _ => &mut None,
            };
            if note.take_if(|n| n.until <= Instant::now()).is_some() && self.has_bar() {
                self.clips.forget()
            }
            if self.with_bar(|b, _, _, _| due(&mut b.out_at)) == Some(true) {
                self.close();
                self.give_back_mine()
            }
        }
        if self.peek_at.as_ref().is_some_and(|p| p.0 <= Instant::now()) {
            let (_, key, y) = self.peek_at.take().unwrap();
            self.peek(key, y, false)?
        }
        self.more_time()?;
        self.notch_time()?;
        if due(&mut self.screens_at) && monitors() != self.monitors {
            // Files on their way arrive first.
            if self.more.job.is_some() {
                self.screens_at = ms(1000);
                return Ok(());
            }
            // Dropping it saves what you typed last.
            self.prompter = None;
            crate::clips::settle();
            std::process::exit(safety::AGAIN)
        }
        if self.tick_at <= Instant::now() {
            self.tick()
        }
        Ok(())
    }
    fn tick(&mut self) {
        if matches!(
            &self.panel,
            Some(Panel {
                what: What::Peek { .. } | What::Quick(_),
                ..
            })
        ) {
            self.playing.say(Say::Near)
        }
        self.tick_at = Instant::now() + Duration::from_secs(1);
        self.beat += 1;
        // The list of apps with a sound takes longer.
        if self.with_bar(|b, _, _, _| b.page != crate::notch::Tab::Loud) == Some(true) || self.beat % 3 == 0 {
            self.look_drawer()
        }
        if let Err(e) = self.stuff_time() {
            eprintln!("drives: {e}")
        }
        let panel = matches!(
            self.panel,
            Some(Panel {
                what: What::Quick(_),
                ..
            })
        );
        if self.beat % 5 == 0 {
            // Windows tells nobody when it reads its own pointers again, for example after you change its theme.
            if self.look.set != cursor::Set::Windows
                && self.wear_at.is_none()
                && cursor::mark() != self.worn
            {
                self.wear_at = ms(0)
            }
            self.refresh();
            if self.bar_at.is_none() && safety::missing() {
                self.bar_at = ms(0)
            }
            unsafe {
                if FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|h| h != self.tray) {
                    tray::first(self.tray)
                }
            }
        }
        // So soon after you sign in, Windows may not have every app's picture yet.
        let bare = |a: &apps::App| a.pics.is_none() && !start::own(&a.key);
        if self.beat == 20 && self.apps.list.iter().any(bare) {
            self.apps.load(&self.g);
            self.refresh();
            self.dirty = true
        }
        if tray::changed() {
            self.dirty = true;
            if let Some(Panel {
                what: What::Tray(v),
                ..
            }) = &mut self.panel
            {
                let new = tray::icons();
                if new.len() == v.len() {
                    *v = new;
                    self.panel_dirty = true
                } else {
                    self.close()
                }
            }
        }
        if let Some(What::Folders(f)) = self.panel.as_mut().map(|p| &mut p.what) {
            self.panel_dirty |= f.look() | f.count_bin(self.beat % 3 == 0)
        }
        if self.awake && due(&mut self.sky_at) {
            self.look_up()
        }
        // Only while you can see the cards, and never during a game.
        if self.awake && !self.full && self.seen.first() == Some(&true) {
            self.live.look(self.set.live)
        }
        if self.awake && self.beat % 600 == 0 {
            self.games.count()
        }
        if self.starts.is_some_and(|s| s.1.elapsed().as_secs() >= 6) {
            self.starts = None;
            self.side_new = true
        }
        self.rests();
        self.side_new |= self.calm && self.beat % 5 == 0 && sky::clock().2 < 5.1;
        // Muted somewhere else than on the strip.
        if self.beat % 2 == 0 && self.prompter.as_ref().is_some_and(|p| p.p.live()) {
            self.listen()
        }
        if !self.awake || !self.shown && !panel {
            return;
        }
        if self.beat % 2 == 0 {
            self.helper.ask(Ask::Who)
        }
        let m = sky::clock().1;
        if m != self.minute {
            self.minute = m;
            self.dirty = true
        }
        if self.beat % 3 == 0 {
            // While it is open, the rings show the same numbers as the task manager.
            if self.with_tasks(|_, _, _| ()).is_none() {
                self.load.look()
            }
            self.dirty = true
        }
        if panel || self.beat % 2 == 0 {
            if self.beat % 6 == 0 {
                self.out = Sound::output();
                self.mic = Sound::microphone()
            }
            self.listen()
        }
        if self.look_at <= Instant::now() {
            self.look_at = Instant::now() + Duration::from_secs(if panel { 6 } else { 15 });
            self.helper.ask(Ask::Look(panel));
            self.panel_dirty = true
        }
    }

    // ---- The weather
    fn look_up(&mut self) {
        if let Some(c) = &self.set.city {
            // If no answer comes, it asks again. Sooner right after a start: then the Wi-Fi may still be joining.
            let soon = self.now.is_none() && self.beat < 120;
            self.sky_at = Some(Instant::now() + Duration::from_secs(if soon { 10 } else { 300 }));
            self.weather.ask(weather::Ask::Look(c.clone()))
        }
    }
    fn weather_news(&mut self) {
        while let Ok(n) = self.weather.news.try_recv() {
            self.side_new = true;
            self.dirty = true;
            self.panel_dirty = true;
            match n {
                weather::News::Found(turn, all) => {
                    self.with_quick(|q, _| q.towns.answer(turn, all));
                }
                weather::News::Now(c, n) if Some(&c) == self.set.city.as_ref() => {
                    let old = |t: &Instant| t.elapsed().as_secs() > 2 * 3600;
                    if let Some(n) = n {
                        self.now = Some((n, Instant::now()));
                        self.sky_at = Some(Instant::now() + Duration::from_secs(1800))
                    } else if self.now.as_ref().is_some_and(|n| old(&n.1)) {
                        self.now = None
                    }
                }
                _ => {}
            }
        }
    }
    /// What the box for your city wants after a key or a click.
    fn typed(&mut self, t: Typed) {
        self.panel_dirty = true;
        match t {
            Typed::Nothing => {}
            Typed::Ask(n, w) => self.weather.ask(weather::Ask::Find(n, w)),
            Typed::City(c) => {
                if c != self.set.city {
                    self.now = None;
                    self.dirty = true;
                    self.set.city = c;
                    self.set.save();
                    self.sky_at = None;
                    self.look_up()
                }
                self.with_quick(|q, s| q.towns.reset(s.city.as_ref()));
            }
        }
    }
    fn with_quick<T>(&mut self, f: impl FnOnce(&mut Quick, &Settings) -> T) -> Option<T> {
        match &mut self.panel {
            Some(Panel {
                what: What::Quick(q),
                closing: None,
                ..
            }) => Some(f(q, &self.set)),
            _ => None,
        }
    }
    /// The first start card waits until you are done with it.
    fn first(&self) -> bool {
        matches!(&self.panel, Some(Panel { what: What::Quick(q), closing: None, .. }) if q.side == Side::First)
    }
    fn show_first(&mut self) -> Result<()> {
        let q = Quick::page(Side::First, &self.set);
        let f = Self::facts(
            &self.sys,
            self.vol,
            self.night,
            self.before.is_some(),
            &self.set,
            self.auto,
            self.wall,
        );
        let h = q.height(&f, self.h);
        let r = Rect::new(
            ((self.w - CARD) / 2.0).round(),
            ((self.h - h) / 2.0).round().max(12.0),
            CARD,
            h,
        );
        self.window(What::Quick(q), r, 0.0, w!("Welcome to Quanta"), true)?;
        if let Some(p) = &mut self.panel {
            p.focus = Some(Act::City)
        }
        Ok(())
    }

    // ---- The right mouse button on the stars
    fn with_spot<T>(&mut self, f: impl FnOnce(&mut Spot) -> T) -> Option<T> {
        match &mut self.panel {
            Some(Panel {
                what: What::Spot(s),
                closing: None,
                ..
            }) => Some(f(s)),
            _ => None,
        }
    }
    /// `i`: which screen.
    fn show_spot(&mut self, i: usize) -> Result<()> {
        let Some(place) = folders::desktops().into_iter().next() else {
            return Ok(());
        };
        let (screen, dpi) = self.monitors[i];
        let k = dpi as f32 / 96.0;
        let (w, h) = (
            (screen.right - screen.left) as f32 / k,
            (screen.bottom - screen.top) as f32 / k,
        );
        let (x, y) = mouse();
        let (x, y) = ((x - screen.left) as f32 / k, (y - screen.top) as f32 / k);
        let left = if screen == self.screen { STRIP } else { 0.0 };
        let r = Rect::new(
            x.min(w - spot::WIDE - 10.0).max(left + 10.0),
            y.min(h - spot::TALL - 10.0).max(10.0),
            spot::WIDE,
            spot::TALL,
        );
        let s = Box::new(Spot::new(place, screen, k));
        self.window(What::Spot(s), r, 0.0, w!("Desktop"), true)
    }
    fn run_spot(&mut self, d: Option<spot::Do>) -> Result<()> {
        use spot::Do;
        let Some(d) = d else {
            // Another page came: the keyboard starts at its first choice.
            let to = self.with_spot(Spot::first);
            if let Some(p) = &mut self.panel {
                p.focus = to
            }
            return Ok(());
        };
        self.close();
        match d {
            Do::Size(n) => self.set.size = n,
            Do::Sort(n) => self.set.sort = n,
            Do::Refresh => {
                self.apps.load(&self.g);
                self.refresh();
                self.dirty = true;
                self.sky_at = Some(Instant::now());
                self.live.again();
                self.give_back();
                return Ok(());
            }
            Do::Back => {
                let (w, h) = crate::back::TILE;
                let px = |v: f32| (v * self.scale) as u32;
                let pics = crate::scene::small(&self.g, px(w), px(h));
                let s = &self.set;
                let b = crate::back::Back::new(pics, s.scene, s.follow, s.rest);
                return self.sheet(Box::new(b));
            }
            Do::Display => {
                apps::open(Path::new("ms-settings:display"));
                return Ok(());
            }
            Do::Personal => {
                apps::open(Path::new("ms-settings:personalization"));
                return Ok(());
            }
            Do::Settings => {
                self.show_quick()?;
                self.act_quick(Act::Gear)?;
                return Ok(());
            }
            Do::Made(p) => {
                self.show_folders()?;
                self.with_folders(|f, _, _| {
                    f.sel = Some(Act::Thing(p.to_string_lossy().into_owned()));
                    f.see = true
                });
                if let Some(p) = &mut self.panel {
                    p.keys = true
                }
                self.panel_dirty = true;
                return Ok(());
            }
        }
        self.set.save();
        // Your desktop's things live there, so there you see the change.
        self.show_folders()
    }

    // ---- The strip by keyboard
    /// Everything on the strip, from top to bottom.
    fn stops(&self) -> Vec<Act> {
        let mut v = vec![Act::Start, Act::Folders];
        v.extend(self.apps.list.iter().map(|a| Act::App(a.key.clone())));
        v.extend([
            Act::Tray,
            Act::Mic,
            Act::Load,
            Act::Quick,
            Act::Language,
            Act::Time,
            Act::Bare,
        ]);
        v
    }
    fn on_strip(&self) -> bool {
        self.walk.is_some() && unsafe { GetForegroundWindow() } == self.strip.hwnd
    }
    /// Win+T: to the first app, and from there one further each time.
    fn walk(&mut self) -> Result<()> {
        if self.on_strip() {
            return self.step(1);
        }
        self.close();
        let v = self.stops();
        self.walk = v
            .iter()
            .find(|a| matches!(a, Act::App(_)))
            .or(v.first())
            .cloned();
        self.follow();
        take_front(self.strip.hwnd);
        keys::PANEL.store(true, SeqCst);
        self.step(0)
    }
    fn step(&mut self, by: i32) -> Result<()> {
        let v = self.stops();
        let at = v.iter().position(|a| Some(a) == self.walk.as_ref());
        // The app you stood on closed meanwhile.
        let i = (at.unwrap_or(0) as i32 + by).rem_euclid(v.len() as i32) as usize;
        self.walk = Some(v[i].clone());
        if let Act::App(_) = v[i] {
            let (y, room) = ((i - 2) as f32 * CELL, self.h - TOP - FOOT);
            self.scroll = self
                .scroll
                .max(y + CELL * 1.5 - room)
                .min((y - CELL * 0.5).max(0.0));
            self.scroll = self.scroll.clamp(0.0, self.over_scroll())
        }
        self.draw_strip()?;
        if let Some(i) = self.stop() {
            crate::access::focused(self.strip.hwnd, &i.act);
            self.say(i.name, i.r.mid().1)
        }
        Ok(())
    }
    fn stop(&self) -> Option<Item> {
        ui::view(self.strip.hwnd.0 as isize)?
            .items
            .into_iter()
            .find(|i| Some(&i.act) == self.walk.as_ref())
    }
    fn leave_strip(&mut self) {
        if self.walk.take().is_some() {
            self.tip.now = None;
            self.dirty = true;
            keys::PANEL.store(self.has_panel() || self.has_more(), SeqCst);
            self.follow()
        }
    }
    fn strip_key(&mut self, k: VIRTUAL_KEY, back: bool) -> Result<bool> {
        match k {
            VK_TAB if back => self.step(-1)?,
            VK_DOWN | VK_RIGHT | VK_TAB => self.step(1)?,
            VK_UP | VK_LEFT => self.step(-1)?,
            VK_HOME | VK_END => {
                self.walk = Some(Act::Start);
                self.step(if k == VK_END { -1 } else { 0 })?
            }
            VK_RETURN | VK_SPACE => {
                let Some(i) = self.stop() else {
                    return Ok(true);
                };
                // These change something right here, so you stay.
                if matches!(i.act, Act::Mic | Act::Language) {
                    return self.act(i.act, Some(i.r));
                }
                let app = match &i.act {
                    Act::App(k) => self.apps.list.iter().find(|a| a.key == *k),
                    _ => None,
                };
                if let Some(a) = app.filter(|a| a.wins.len() > 1) {
                    let key = a.key.clone();
                    self.peek(key, i.r.mid().1, true)?
                } else if app.is_some_and(|a| a.wins.contains(&self.front)) {
                    // The mouse would minimize it. With the keyboard you want to go there.
                    self.give_back()
                } else {
                    let on = self.act(i.act, Some(i.r))?;
                    self.leave_strip();
                    return Ok(on);
                }
                self.leave_strip()
            }
            _ => {}
        }
        Ok(true)
    }

    // ---- What you do
    /// Handles all that has happened. False: Quanta ends.
    fn hear(&mut self) -> Result<bool> {
        while let Some(e) = ui::next() {
            if !self.on(e)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn on(&mut self, e: Ev) -> Result<bool> {
        let strip = self.strip.hwnd.0 as isize;
        let in_panel = |s: &Self, h: isize| {
            s.panel
                .as_ref()
                .is_some_and(|p| p.s.hwnd.0 as isize == h && p.closing.is_none())
        };
        let Some(e) = self.on_notch(e)? else {
            return Ok(true);
        };
        let Some(e) = self.on_ring(e) else {
            return Ok(true);
        };
        let Some(e) = self.on_prompter(e)? else {
            return Ok(true);
        };
        let Some(e) = self.on_side(e)? else {
            return Ok(true);
        };
        let Some(e) = self.on_more(e)? else {
            return Ok(true);
        };
        match e {
            Ev::Move(h, x, y) => {
                if h == self.edge.0 as isize {
                    if self.edge_at.is_none() && !self.shown {
                        self.edge_at = ms(120)
                    }
                    return Ok(true);
                }
                if h == self.brow.0 as isize {
                    if self.drop_at.is_none() && self.panel.is_none() {
                        self.drop_at = ms(150)
                    }
                    return Ok(true);
                }
                self.at = h;
                if in_panel(self, h) && self.has_bar() && self.carry(x, y)? {
                    return Ok(true);
                }
                if h == strip || in_panel(self, h) {
                    self.hide_at = None;
                    self.unpeek_at = None;
                    if h == strip && !self.over {
                        self.over = true;
                        if self.open {
                            self.stay = true
                        }
                    }
                }
                if let Some((dh, act)) = self.down.clone() {
                    if dh == h
                        && matches!(
                            act,
                            Act::Volume | Act::Loud(_) | Act::Bright | Act::Glow | Act::Thick | Act::Mix(_)
                        )
                    {
                        if let Some(i) =
                            ui::view(h).and_then(|v| v.items.into_iter().find(|i| i.act == act))
                        {
                            self.set(act, ui::slide_value(&i.r, x))
                        }
                        return Ok(true);
                    }
                }
                let hit = ui::hit(h, x, y);
                if in_panel(self, h) {
                    let r = self.panel.as_ref().unwrap().r;
                    if let Some(What::Folders(f)) = self.panel.as_mut().map(|p| &mut p.what) {
                        if f.drag(x, y, hit.as_ref()) {
                            self.panel_dirty = true;
                            if let Some(f) = f.carried_out(r) {
                                self.down = None;
                                self.show_ring(&f, By::Hand, mouse())?;
                                self.close()
                            }
                            return Ok(true);
                        }
                    }
                }
                if in_panel(self, h) && self.with_start(|s, kit, _| s.drag(x, y, kit)) == Some(true)
                {
                    self.panel_dirty = true;
                    return Ok(true);
                }
                if in_panel(self, h)
                    && self.with_pointer(|p, l, g| p.drag(g, l, x, y)) == Some(true)
                {
                    self.panel_dirty = true;
                    return Ok(true);
                }
                if in_panel(self, h) {
                    self.with_tasks(|t, w, r| t.mouse(x, y, hit.as_ref(), r, &w.look()));
                    self.panel_dirty |= hit.as_ref().is_some_and(|i| i.act == Act::Plot)
                }
                let now = hit.as_ref().map(|i| (h, i.act.clone()));
                if now == self.hover {
                    return Ok(true);
                }
                self.hover = now;
                self.touch(h);
                self.face();
                // The cards on the desktop have no names to show and no part in a panel.
                let hit = hit.filter(|_| !self.skies.iter().any(|s| s.surface.hwnd.0 as isize == h));
                if matches!(
                    &self.panel,
                    Some(Panel {
                        what: What::Peek { .. },
                        ..
                    })
                ) {
                    self.may_look(match &hit {
                        Some(Item {
                            act: Act::Window(w),
                            ..
                        }) if h != strip => Some(*w),
                        _ => None,
                    })
                }
                if h == strip {
                    self.point(hit)
                } else if mouse() != self.rest {
                    self.rest = mouse();
                    // Windows also says "moved" when something else moves under a resting mouse. That must not change what Enter opens.
                    self.point_in(hit.map(|i| i.act))
                }
            }
            Ev::Leave(h) => {
                if h == self.edge.0 as isize {
                    self.edge_at = None;
                    return Ok(true);
                }
                if h == self.brow.0 as isize {
                    self.drop_at = None;
                    return Ok(true);
                }
                if in_panel(self, h) {
                    self.with_bar(|b, _, _, _| b.mouse(false));
                    self.with_tasks(|t, _, _| t.leave());
                }
                if self.hover.as_ref().is_some_and(|x| x.0 == h) {
                    self.hover = None;
                    if h != strip {
                        self.point_in(None)
                    }
                }
                self.touch(h);
                if h == strip {
                    self.over = false
                }
                // The mouse is already in the next window: this message is late.
                if self.at != h {
                    return Ok(true);
                }
                self.tip.now = None;
                self.peek_at = None;
                if !self.has_panel() {
                    if self.open {
                        self.hide_at = ms(280)
                    }
                    self.unpeek_at = ms(180)
                }
            }
            Ev::Down(h, x, y) => {
                if h == self.edge.0 as isize {
                    self.edge_at = ms(0);
                    return Ok(true);
                }
                if h == self.brow.0 as isize {
                    self.drop_at = ms(0);
                    return Ok(true);
                }
                let hit = ui::hit(h, x, y);
                self.leave_strip();
                if let Some(p) = &mut self.panel {
                    p.keys = false
                }
                // Around the menu its window goes on, but there is nothing to see.
                if self.with_spot(|_| ()).is_some()
                    && in_panel(self, h)
                    && !self.panel.as_ref().unwrap().r.has(x, y)
                {
                    self.close();
                    self.give_back();
                    return Ok(true);
                }
                if !in_panel(self, h)
                    && !(self.first() && hit.is_none())
                    && !hit.as_ref().is_some_and(|i| {
                        matches!(
                            i.act,
                            Act::Tray | Act::Quick | Act::Start | Act::Folders | Act::Load
                        )
                    })
                {
                    self.close()
                }
                if in_panel(self, h) && self.press(hit.as_ref(), x, y) {
                    self.keyboard();
                    return Ok(true);
                }
                if let Some(i) = hit {
                    self.down = Some((h, i.act.clone()));
                    if let Kind::Slider(_) = i.kind {
                        self.set(i.act, ui::slide_value(&i.r, x))
                    }
                    self.touch(h)
                }
            }
            Ev::Up(h, _, _, true)
                if let Some(i) =
                    (self.skies.iter()).position(|s| s.surface.hwnd.0 as isize == h) =>
            {
                if !self.first() {
                    self.show_spot(i)?
                }
            }
            Ev::Up(h, x, y, right) => {
                let hit = ui::hit(h, x, y);
                let down = self.down.take();
                self.touch(h);
                self.with_tasks(|t, _, _| t.release());
                self.with_pointer(|p, l, _| p.release(l));
                if self.with_folders(|f, w, r| f.drop(w, r)) == Some(true)
                    || self.with_start(|s, kit, _| s.drop(kit)) == Some(true)
                    || self.landed()
                {
                    return Ok(true);
                }
                if hit.is_none() && right && in_panel(self, h) {
                    self.with_folders(|f, _, r| {
                        if f.menu.take().is_none() {
                            f.menu_for(Some((Act::Folders, x, y)), r)
                        }
                    });
                    self.panel_dirty = true
                }
                if let Some(i) = hit {
                    if right {
                        if let Act::Small(..) = i.act {
                            self.small(&i.act, true)
                        } else if h == strip {
                            self.strip_menu(i.act)?
                        } else if let (true, Act::Window(w)) = (in_panel(self, h), &i.act) {
                            self.peek_menu(*w, i.r.x + i.r.w)?
                        } else if in_panel(self, h) {
                            self.menu(i.act, x, y)
                        }
                    } else if down == Some((h, i.act.clone())) && !matches!(i.kind, Kind::Slider(_))
                    {
                        if in_panel(self, h) && self.choose(&i.act) {
                            return Ok(true);
                        }
                        let on = self.act(i.act, Some(i.r))?;
                        self.keyboard();
                        return Ok(on);
                    }
                }
            }
            Ev::Wheel(h, n) => {
                if h == strip {
                    self.scroll = (self.scroll - n * CELL * 2.0).clamp(0.0, self.over_scroll());
                    self.dirty = true;
                    self.tip.now = None;
                    self.peek_at = None
                } else if let Some(s) = self.skies.first().filter(|s| s.surface.hwnd.0 as isize == h) {
                    // The news and the repos of GitHub turn under the mouse.
                    let (x, y) = s.surface.mouse();
                    let on = match &self.hover {
                        Some((w, Act::Live(hit))) if *w == h && hit.card() != crate::live::NASA => Some(hit.card()),
                        _ => None,
                    };
                    let reel = s.side.as_ref().and_then(|s| s.reel(x, y).or_else(|| s.over(on?)));
                    if let Some((card, over)) = reel {
                        self.live.wheel(card, n, over);
                        self.side_new = true
                    }
                } else if in_panel(self, h) {
                    self.panel_dirty = true;
                    let (x, y) = self.panel.as_ref().map_or((0.0, 0.0), |p| p.s.mouse());
                    match self.panel.as_mut().map(|p| &mut p.what) {
                        Some(What::Start(s)) => s.scroll(-n * 80.0),
                        Some(What::Folders(f)) => f.scroll(-n * 80.0),
                        Some(What::Clips(b)) => b.wheel(-n * 100.0, x, y),
                        Some(What::Tasks(t)) => t.scroll(-n * 80.0),
                        Some(What::Pointer(p)) => p.scroll(-n * 80.0),
                        Some(What::Sheet(s)) => s.wheel(-n * 80.0),
                        _ => {}
                    }
                    let f = Self::facts(
                        &self.sys,
                        self.vol,
                        self.night,
                        self.before.is_some(),
                        &self.set,
                        self.auto,
                        self.wall,
                    );
                    if let Some(Panel {
                        what: What::Quick(q),
                        ..
                    }) = &mut self.panel
                    {
                        q.scroll(-n * 60.0, &f, self.h - 24.0);
                        self.panel_dirty = true
                    }
                }
            }
            Ev::Side(h, n) => {
                if in_panel(self, h) {
                    self.with_bar(|b, _, _, _| b.wheel(n * 100.0, 0.0, bar::TALL));
                    self.panel_dirty = true
                }
            }
            Ev::Use(act) => return self.act(act, None),
            Ev::Set(act, v) => self.set(act, v),
            Ev::Key(k, extra) if self.on_strip() => return self.strip_key(k, extra),
            Ev::Key(k, extra) => return self.key(k, extra),
            Ev::Strip => self.walk()?,
            Ev::Start => return self.act(Act::Start, None),
            Ev::Clip => {
                if self.has_bar() {
                    self.close();
                    self.give_back_mine()
                } else {
                    self.show_bar(false)?
                }
            }
            Ev::Tasks => return self.act(Act::Load, None),
            Ev::Hang(on) => {
                self.with_tasks(|t, _, _| t.hang = on);
                self.panel_dirty = true
            }
            Ev::Dropped(f) => self.file(f),
            Ev::Copied => {
                self.clips.look();
                self.panel_dirty = true
            }
            Ev::Char(c) => {
                self.panel_dirty = true;
                self.with_folders(|f, _, _| f.char(c));
                self.with_bar(|b, _, _, _| b.char(c));
                self.with_spot(|s| s.char(c));
                if self.with_sheet(|s| s.char(c)).is_some() {
                    self.fit_sheet()?
                }
                if self.in_city() {
                    if let Some(t) = self.with_quick(|q, _| q.towns.char(c)) {
                        self.typed(t)
                    }
                }
                self.with_start(|s, kit, _| s.char(c, kit));
                self.search();
                if let Some(Panel {
                    what: What::Quick(q),
                    closing: None,
                    ..
                }) = &mut self.panel
                {
                    if q.ask.is_some() && q.pw.len() < 63 {
                        q.pw.push(c);
                        q.bad.clear();
                        self.panel_dirty = true
                    }
                }
            }
            Ev::Escape if self.on_strip() => {
                self.leave_strip();
                self.give_back()
            }
            Ev::Escape => {
                if self.with_spot(Spot::back) == Some(true) {
                    self.run_spot(None)?;
                    self.panel_dirty = true;
                    return Ok(true);
                }
                if self.with_sheet(|s| s.back()) == Some(true) {
                    return self.run_sheet(vec![]);
                }
                if self.with_quick(|q, s| q.side != Side::Main && q.towns.reset(s.city.as_ref()))
                    == Some(true)
                {
                    self.panel_dirty = true;
                    return Ok(true);
                }
                let mut back = self.with_folders(|f, _, _| f.back()) != Some(true)
                    && self.with_bar(|b, _, _, _| b.back()) != Some(true)
                    && self.with_start(|s, kit, _| s.back(kit.apps)) != Some(true)
                    && self.with_tasks(|t, _, _| t.back()) != Some(true)
                    && self.with_pointer(|p, _, _| p.back()) != Some(true);
                self.wants();
                self.search();
                if let Some(Panel {
                    what: What::Quick(q),
                    focus,
                    ..
                }) = &mut self.panel
                {
                    if q.sure {
                        q.sure = false;
                        *focus = Some(Act::AskOff);
                        back = false
                    } else if q.ask.is_some() {
                        q.ask = None;
                        q.pw.clear();
                        q.bad.clear();
                        back = false
                    }
                }
                self.ghost = None;
                if back {
                    self.close();
                    self.give_back()
                }
                self.panel_dirty = true
            }
            Ev::Lost(h) if h == strip => self.leave_strip(),
            Ev::Lost(h) => {
                // Windows takes the keyboard for a moment while it moves a file, and gives it back.
                if in_panel(self, h)
                    && !self.first()
                    && unsafe { GetForegroundWindow() }.0 as isize != h
                {
                    // You may be fetching a file for it from File Explorer.
                    match self.with_tasks(|t, _, _| t.picking) {
                        Some(true) => {}
                        Some(false) => self.lost_at = ms(1),
                        None => self.close(),
                    }
                }
            }
            Ev::News => {
                while let Ok(s) = self.helper.news.try_recv() {
                    if let (
                        Some(name),
                        Some(Panel {
                            what: What::Quick(q),
                            ..
                        }),
                    ) = (&s.refused, &mut self.panel)
                    {
                        if self.sys.joining.as_ref() == Some(name) {
                            q.ask = Some(name.clone());
                            q.bad = "This password did not work. Try again.".into()
                        }
                    }
                    self.sys = s;
                    self.dirty = true;
                    self.panel_dirty = true
                }
                self.found();
                self.weather_news();
                self.side_new |= self.games.collect(&self.g);
                self.side_new |= self.live.collect(&self.g);
                self.mail_news()?;
                self.files_news()?;
                self.film_news()?;
                self.load_news()?;
                self.panel_dirty |= self.drawer.hear();
                if self.drawer.grows() {
                    self.notch_tick()
                }
                if self.more_stale() {
                    self.refresh()
                }
                self.peek_again();
                self.numbers();
                if let Some(r) = &mut self.ring {
                    r.news(&self.g)
                }
            }
            Ev::Drag => {
                let held = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
                if self.shake.is_none() && held {
                    self.shake = Some(Shake::new())
                }
            }
            // Only the ring hears these.
            Ev::Held(_) | Ev::Over(..) | Ev::Gone | Ev::Let(..) => {}
            Ev::Hot(_) | Ev::Calls(_) | Ev::Middle(..) | Ev::Near(_) | Ev::NearLink | Ev::Laid(_) => {}
            Ev::Changed => {
                if self.refresh_at.is_none() {
                    self.refresh_at = ms(60)
                }
            }
            // It was already gone when Windows told us. Most of them are small parts inside other windows.
            Ev::Dead(h) => {
                if self.refresh_at.is_none()
                    && (self.apps.list.iter()).any(|a| a.wins.iter().any(|w| w.0 as isize == h))
                {
                    self.refresh_at = ms(60)
                }
            }
            Ev::Screens => self.screens_at = ms(1000),
            Ev::Explorer => {
                self.bar_at = ms(0);
                self.refresh_at = ms(500)
            }
            Ev::Display(on) => {
                self.awake = on;
                self.wear_at = ms(500)
            }
            Ev::Shut(h) => {
                if h == strip && self.on_strip() {
                    self.leave_strip();
                    self.give_back()
                }
                if in_panel(self, h) {
                    self.close();
                    self.give_back()
                }
            }
            Ev::Bye => return Ok(false),
        }
        Ok(true)
    }
    fn touch(&mut self, h: isize) {
        if h == self.strip.hwnd.0 as isize {
            self.dirty = true
        } else {
            self.panel_dirty = true;
            self.side_new = true
        }
    }
    /// The mouse came to something on the strip: its name, and after a moment its windows.
    fn point(&mut self, hit: Option<Item>) {
        self.tip.now = None;
        self.peek_at = None;
        let Some(i) = hit else {
            self.unpeek_at = ms(180);
            return;
        };
        if self.has_panel() {
            return;
        }
        if i.act == Act::Start && !self.still {
            self.spin = Some(Instant::now())
        }
        let y = i.r.mid().1;
        let peeking = self.panel.is_some();
        let live = if let Act::App(k) = &i.act {
            self.apps
                .list
                .iter()
                .find(|a| a.key == *k)
                .is_some_and(|a| a.wins.len() > 1 || a.wins.len() == 1 && a.wins[0] != self.front)
        } else {
            false
        };
        if let (true, Act::App(k)) = (live, &i.act) {
            self.peek_at = Some((
                Instant::now() + Duration::from_millis(if peeking { 70 } else { 380 }),
                k.clone(),
                y,
            ))
        } else if peeking {
            self.close()
        }
        if !(live && peeking) {
            self.say(i.name, y)
        }
    }
    fn say(&mut self, text: String, y: f32) {
        self.tip_at = None;
        self.tip.now = Some((text, y, Instant::now()))
    }
    fn set(&mut self, act: Act, v: u8) {
        match act {
            Act::Volume => {
                if let Some(o) = &self.out {
                    o.set_level(v);
                    if v > 0 && o.muted() {
                        o.mute(false)
                    }
                    self.vol = Some(v)
                }
            }
            Act::Bright => {
                self.sys.bright = Some(v);
                self.helper.ask(Ask::Bright(v))
            }
            Act::Loud(i) => {
                if let Some(x) = self.sys.voices.get_mut(i) {
                    x.v = v;
                    if std::mem::take(&mut x.mute) {
                        self.helper.ask(Ask::Hush(x.file.clone(), false))
                    }
                    self.helper.ask(Ask::Loud(x.file.clone(), v))
                }
            }
            Act::Glow | Act::Thick | Act::Mix(_) => {
                self.with_pointer(|p, l, _| p.set(l, &act, v));
            }
            Act::Plot => {
                self.with_tasks(|t, w, _| t.set(v, &w.look()));
            }
            _ => return,
        }
        self.dirty = true;
        self.panel_dirty = true
    }
    fn small(&mut self, act: &Act, right: bool) {
        let icon = if let Some(Panel {
            what: What::Tray(v),
            ..
        }) = &self.panel
        {
            v.iter().find(|i| Act::Small(i.hwnd, i.id) == *act).cloned()
        } else {
            None
        };
        if let Some(i) = icon {
            let mut p = POINT::default();
            let _ = unsafe { GetCursorPos(&mut p) };
            tray::click(&i, right, p.x, p.y);
            self.close()
        }
    }

    fn act(&mut self, act: Act, at: Option<Rect>) -> Result<bool> {
        let y = at.map(|r| r.mid().1);
        if self.tools(&act)? {
            return Ok(true);
        }
        if !matches!(
            act,
            Act::Tray | Act::Quick | Act::Start | Act::Folders | Act::Load
        ) && ui::view(self.strip.hwnd.0 as isize)
            .is_some_and(|v| v.items.iter().any(|i| i.act == act))
        {
            self.close();
            self.peek_at = None
        }
        match &act {
            Act::Play(i) => {
                // A second click while it starts would start it twice.
                if self.starts.is_none() {
                    self.games.play(*i, &self.entries);
                    self.starts = Some((*i, Instant::now()));
                    self.side_new = true
                }
            }
            Act::Live(hit) => {
                self.live.press(*hit);
                self.side_new = true
            }
            // From the desktop, where no panel is open yet.
            Act::Gear if self.with_quick(|_, _| ()).is_none() => {
                self.show_quick()?;
                return self.act_quick(Act::Gear);
            }
            Act::Start => {
                let was = self.with_start(|_, _, _| ()).is_some();
                self.close();
                if was {
                    self.give_back()
                } else {
                    self.show_start()?
                }
            }
            Act::Folders => {
                let was = self.with_folders(|_, _, _| ()).is_some();
                self.close();
                if !was {
                    self.show_folders()?
                }
            }
            Act::Load => {
                let was = self.with_tasks(|_, _, _| ()).is_some();
                self.close();
                if was {
                    self.give_back()
                } else {
                    self.show_tasks()?
                }
            }
            Act::Time => {
                self.tip.now = None;
                self.switch_times()?
            }
            Act::Bare => {
                self.tip.now = None;
                sys::press(&[VK_LWIN, VK_D])
            }
            Act::Mic => {
                if let Some(m) = &self.mic {
                    let off = !m.muted();
                    m.mute(off);
                    self.listen();
                    if let Some(y) = y {
                        self.say(
                            if off {
                                "Microphone muted"
                            } else {
                                "Microphone on"
                            }
                            .into(),
                            y,
                        )
                    }
                }
            }
            Act::Language => {
                sys::next_language(self.front);
                std::thread::sleep(Duration::from_millis(40));
                let n = sys::language_name(sys::language(self.front)).1;
                self.dirty = true;
                if let Some(y) = y {
                    self.say(n, y)
                }
            }
            Act::App(k) if k == start::OWN_PROMPTER => {
                self.tip.now = None;
                self.switch_prompter()?
            }
            Act::App(k) => {
                if let Some(a) = self.apps.list.iter().find(|a| a.key == *k) {
                    self.tip.now = None;
                    if a.wins.contains(&self.front) && !unsafe { IsIconic(self.front) }.as_bool() {
                        let _ = unsafe { ShowWindowAsync(self.front, SW_MINIMIZE) };
                    } else if let Some(w) = a.wins.first() {
                        apps::front(*w)
                    } else if let Some(p) = &a.pin {
                        apps::open(p)
                    }
                }
            }
            Act::Window(h) => {
                apps::front(HWND(*h as *mut _));
                self.close()
            }
            // Its preview goes when the window is really gone. A program may still ask you to save.
            Act::CloseIt(h) => apps::close(HWND(*h as *mut _)),
            Act::Do(PLAY, n) => {
                if let Some(s) = self.song() {
                    self.playing.say(Say::Button(s.app, *n as u8))
                }
            }
            Act::Small(..) => self.small(&act, false),
            Act::Tray => {
                let was = matches!(
                    self.panel,
                    Some(Panel {
                        what: What::Tray(_),
                        closing: None,
                        ..
                    })
                );
                self.close();
                if !was {
                    self.show_tray()?
                }
            }
            Act::Quick => {
                let was = matches!(
                    self.panel,
                    Some(Panel {
                        what: What::Quick(_),
                        closing: None,
                        ..
                    })
                );
                self.close();
                if !was {
                    self.show_quick()?
                }
            }
            _ => {
                self.panel_dirty = true;
                if let Some(d) = self.with_start(|s, kit, r| s.act(&act, at, kit, r)) {
                    self.search();
                    return self.run_start(d);
                }
                if let Some(d) = self.with_folders(|f, w, r| f.act(&act, w, r)) {
                    self.run_folders(d)?;
                    return Ok(true);
                }
                if self.with_bar(|b, c, _, r| b.act(&act, at, c, r)).is_some() {
                    self.bar_load()?;
                    return Ok(true);
                }
                if self.with_tasks(|_, _, _| ()).is_some() {
                    return self.act_tasks(&act);
                }
                if let Some(w) = self.with_sheet(|s| s.act(&act)) {
                    return self.run_sheet(w);
                }
                if let Some(d) = self.with_spot(|s| s.act(&act)) {
                    self.run_spot(d)?;
                    return Ok(true);
                }
                if let Some(shut) = self.with_pointer(|p, l, _| p.act(l, &act)) {
                    if shut {
                        self.close();
                        self.give_back()
                    }
                    self.face();
                    return Ok(true);
                }
                return self.act_quick(act);
            }
        }
        Ok(true)
    }

    // ---- Start and Folders
    fn with_start<T>(&mut self, f: impl FnOnce(&mut Start, &Kit, Rect) -> T) -> Option<T> {
        let kit = Kit {
            shelf: &self.shelf,
            apps: &self.entries,
            pins: &self.pins,
            strip: &self.apps,
        };
        let Some(Panel {
            what: What::Start(s),
            r,
            closing: None,
            ..
        }) = &mut self.panel
        else {
            return None;
        };
        let out = f(s, &kit, *r);
        if let Some(new) = s.pins.take() {
            if bits::save("pins.txt", &new.join("\n")).is_err() {
                s.note = Note::new("This could not be saved. Is the disk full?".into(), false)
            }
            self.pins = new
        }
        Some(out)
    }
    fn with_folders<T>(&mut self, f: impl FnOnce(&mut Folders, HWND, Rect) -> T) -> Option<T> {
        match &mut self.panel {
            Some(Panel {
                what: What::Folders(d),
                r,
                s,
                closing: None,
                ..
            }) => Some(f(d, s.hwnd, *r)),
            _ => None,
        }
    }
    // ---- The pointer
    fn with_pointer<T>(&mut self, f: impl FnOnce(&mut Pointer, &mut Look, &Gfx) -> T) -> Option<T> {
        match &mut self.panel {
            Some(Panel {
                what: What::Pointer(p),
                closing: None,
                focus,
                ..
            }) => {
                let out = f(p, &mut self.look, &self.g);
                if std::mem::take(&mut p.fresh) {
                    self.wear_at = ms(150)
                }
                if p.want.is_some() {
                    *focus = p.want.take()
                }
                Some(out)
            }
            _ => None,
        }
    }
    fn show_pointer(&mut self) -> Result<()> {
        let r = Rect::new(
            74.0,
            12.0,
            pointer::WIDE.min(self.w - 74.0 - 12.0),
            self.h - 24.0,
        );
        let p = Box::new(Pointer::new());
        self.window(What::Pointer(p), r, 0.0, w!("Pointer"), true)
    }
    /// The mouse turns into the shape it points at.
    fn face(&mut self) {
        let a = self.hover.as_ref().map(|h| h.1.clone());
        let id = self.with_pointer(|p, _, _| p.shows(a.as_ref())).flatten();
        ui::pointer(id)
    }
    // ---- The task manager
    fn with_tasks<T>(&mut self, f: impl FnOnce(&mut Tasks, &Watch, Rect) -> T) -> Option<T> {
        match &mut self.panel {
            Some(Panel {
                what: What::Tasks(t),
                r,
                closing: None,
                ..
            }) => Some(f(t, &self.watch, *r)),
            _ => None,
        }
    }
    fn show_tasks(&mut self) -> Result<()> {
        self.watch.ask(Order::Open);
        let r = Rect::new(
            74.0,
            12.0,
            tasks::WIDE.min(self.w - 74.0 - 12.0),
            self.h - 24.0,
        );
        let t = Box::new(Tasks::new(self.still));
        self.window(What::Tasks(t), r, 0.0, w!("Task manager"), true)?;
        if let Some(p) = &self.panel {
            tasks::open_door(p.s.hwnd)
        }
        Ok(())
    }
    /// The keyboard goes where the task manager wants it.
    fn wants(&mut self) {
        if let Some(a) = self.with_tasks(|t, _, _| t.want.take()).flatten() {
            let p = self.panel.as_mut().unwrap();
            p.focus = Some(a);
            p.keys = true
        }
    }
    fn in_front(&self) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|p| p.s.hwnd == unsafe { GetForegroundWindow() })
    }
    fn file(&mut self, f: String) {
        self.with_tasks(|t, w, _| t.look_at(f, w));
        self.panel_dirty = true;
        if let Some(p) = &self.panel {
            take_front(p.s.hwnd)
        }
    }
    /// New numbers and answers came.
    fn numbers(&mut self) {
        let all = std::mem::take(&mut self.watch.look().news);
        let focus = self.panel.as_ref().and_then(|p| p.focus.clone());
        for r in all {
            if let Reply::Picked(f) = r {
                if self.with_tasks(|t, _, _| std::mem::take(&mut t.picking)) == Some(true) {
                    let h = self.panel.as_ref().unwrap().s.hwnd;
                    // When that window ended in a bad way, ours could still be waiting for it.
                    let _ = unsafe { EnableWindow(h, true) };
                    take_front(h);
                    if !f.is_empty() {
                        self.file(f)
                    }
                }
                continue;
            }
            self.with_tasks(|t, w, _| t.news(r, &w.look(), focus.as_ref()));
            self.wants()
        }
        if self.with_tasks(|_, _, _| ()).is_some() {
            if let Some(l) = self.watch.look().log.back() {
                let (cpu, mem) = (l.all[0] / 100.0, l.all[1] / 100.0);
                // Less than this you cannot see in the rings.
                if (self.load.cpu - cpu).abs() + (self.load.mem - mem).abs() > 0.02 {
                    self.load.cpu = cpu;
                    self.load.mem = mem;
                    self.dirty = true
                }
            }
            self.panel_dirty = true
        }
    }
    fn act_tasks(&mut self, act: &Act) -> Result<bool> {
        self.panel_dirty = true;
        let was = self.with_tasks(|t, _, _| t.picking);
        let d = self.with_tasks(|t, w, _| t.act(act, w));
        if was == Some(false) && self.with_tasks(|t, _, _| t.picking) == Some(true) {
            let h = self.panel.as_ref().unwrap().s.hwnd;
            self.watch.ask(Order::Pick(h.0 as isize))
        }
        match d {
            Some(tasks::Do::Off) => return Ok(false),
            Some(tasks::Do::Close) => {
                self.close();
                self.give_back()
            }
            Some(tasks::Do::Open(id)) => apps::open(Path::new(&id)),
            Some(tasks::Do::Deep(i)) => {
                self.close();
                return self
                    .sheet(Box::new(crate::deep::Deep::new(i)))
                    .map(|_| true);
            }
            Some(tasks::Do::Show(f)) => {
                self.close();
                apps::show_in_folder(&f)
            }
            _ => {}
        }
        self.wants();
        Ok(true)
    }
    // ---- The teleprompter
    fn switch_prompter(&mut self) -> Result<()> {
        if let Some(p) = &mut self.prompter {
            if p.closing.is_none() {
                p.closing = Some(Instant::now());
                p.p.stop();
                self.dirty = true;
                keys::PANEL.store(self.has_panel() || self.has_more(), SeqCst);
                self.give_back_mine()
            }
            return Ok(());
        }
        // Big enough for the biggest text. Only the part around the box is there, `place_prompter` cuts it out.
        let k = self.scale;
        let long = |v: f32| ((v + 2.0 * EDGE) * k) as i32;
        let (left, top) = (self.screen.left, self.screen.top);
        let at = RECT {
            left,
            top,
            right: left + long(prompt::ROOM.0),
            bottom: top + long(prompt::ROOM.1),
        };
        let s = Surface::new(
            &self.g,
            w!("QuantaPrompter"),
            Some(ui::proc),
            WS_EX_TOPMOST,
            w!("Teleprompter"),
            at,
            k,
        )?;
        // Others do not see it when you share your screen. My screen tests turn that off.
        let seen = std::env::var_os("QUANTA_SEEN").is_some();
        let hidden =
            seen || unsafe { SetWindowDisplayAffinity(s.hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_ok();
        let h = s.hwnd;
        self.prompter = Some(Prompt {
            at: ((i32::MIN, 0), false),
            hold: None,
            s,
            p: Prompter::new(hidden, self.still),
            began: Instant::now(),
            closing: None,
            cut: RECT::default(),
            dirty: true,
            drawn: Instant::now(),
            wake: None,
        });
        self.draw_prompter()?;
        self.listen();
        take_front(h);
        keys::PANEL.store(true, SeqCst);
        self.dirty = true;
        self.edge();
        Ok(())
    }
    /// What you do in the teleprompter. Gives the event back when it was meant for something else.
    fn on_prompter(&mut self, e: Ev) -> Result<Option<Ev>> {
        let Some(p) = self.prompter.as_mut().filter(|p| p.closing.is_none()) else {
            return Ok(Some(e));
        };
        let (hwnd, tell) = (p.s.hwnd, self.strip.hwnd.0 as isize);
        let h = hwnd.0 as isize;
        let front = unsafe { GetForegroundWindow() } == hwnd;
        let g = self.g.clone();
        let home = home(&self.screen);
        let r = p.r();
        let inside = |p: &Prompt, x, y| Rect::new(r.x, r.y, r.w, p.p.room()).has(x, y);
        // Only the text wants the keyboard. A button leaves it with your program.
        let write = |p: &mut Prompt| {
            ui::may_focus(hwnd);
            take_front(hwnd);
            p.p.typing = true
        };
        let mut act = None;
        match e {
            Ev::Move(w, x, y) if w == h => {
                self.at = h;
                self.hover = ui::hit(h, x, y).map(|i| (h, i.act));
                if let Some(d) = self.down.as_ref().filter(|_| p.hold.is_none()) {
                    p.p.press(&g, &d.1, r, x, y, true)
                }
                // Something else can take the mouse away without a word.
                if unsafe { GetKeyState(VK_LBUTTON.0 as i32) } >= 0 && p.hold.take().is_some() {
                    ui::pointer(None)
                }
                p.p.near = p.hold.is_some() || inside(p, x, y);
                if let Some((from, at, moves)) = p.hold {
                    let m = mouse();
                    let (dx, dy) = (m.0 - from.0, m.1 - from.1);
                    if moves || dx.abs().max(dy.abs()) as f32 > 6.0 * p.s.scale {
                        p.hold = Some((from, at, true));
                        self.hover = None;
                        ui::pointer(Some(IDC_SIZEALL.0 as u32));
                        p.carry((at.0 + dx, at.1 + dy), home, 18.0)
                    }
                }
            }
            Ev::Leave(w) if w == h => {
                p.p.near = false;
                self.hover = None
            }
            Ev::Down(w, x, y) if w == h => {
                p.p.keys = false;
                self.down = ui::hit(h, x, y).map(|i| (h, i.act));
                let on = self.down.as_ref().map(|d| &d.1);
                if let (Some(a @ (Act::Area | Act::Title)), true) = (on, p.p.edit.is_some()) {
                    p.p.press(&g, a, r, x, y, false);
                    write(p)
                } else if inside(p, x, y) && matches!(on, None | Some(Act::Area)) {
                    // Where the mouse went down, not where it is by now.
                    p.hold = Some((p.out(x, y), p.at.0, false))
                }
                p.dirty = true;
                self.close();
                return Ok(None);
            }
            Ev::Up(w, x, y, right) if w == h => {
                p.p.let_go();
                let down = self.down.take();
                let hold = p.hold.take();
                if let Some((.., true)) = hold {
                    ui::pointer(None);
                    p.p.keep()
                } else if let Some(i) = ui::hit(h, x, y).filter(|_| !right) {
                    if down == Some((h, i.act.clone())) {
                        if hold.is_some() {
                            // You held the text but did not move it, so you meant this word.
                            p.p.press(&g, &i.act, r, x, y, false);
                            write(p)
                        }
                        act = Some(i.act)
                    }
                }
            }
            Ev::Wheel(w, n) if w == h => p.p.wheel(n),
            Ev::Lost(w) if w == h => {
                p.p.typing = unsafe { GetForegroundWindow() } == hwnd;
                if !p.p.typing {
                    ui::never_focus(hwnd)
                }
            }
            Ev::Shut(w) if w == h => act = Some(Act::Shut),
            Ev::Use(ref a)
                if matches!(a, Act::Follow | Act::Script | Act::Done | Act::Shut)
                    || matches!(
                        a,
                        Act::Scripts | Act::NewScript | Act::Read(_) | Act::Toss(_)
                    )
                    || matches!(a, Act::Looks | Act::Size(_) | Act::Speed(_))
                    || *a == Act::Undo && self.panel.is_none() =>
            {
                act = Some(a.clone())
            }
            Ev::Char(c) if front => p.p.char(c),
            // Ctrl and an arrow key move the box, for hands that cannot drag.
            Ev::Key(k @ (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN), true)
                if front && p.p.edit.is_none() =>
            {
                let ((x, y), d) = (p.at.0, (24.0 * p.s.scale) as i32);
                let to = match k {
                    VK_LEFT => (x - d, y),
                    VK_RIGHT => (x + d, y),
                    VK_UP => (x, y - d),
                    _ => (x, y + d),
                };
                p.carry(to, home, 0.0);
                p.p.keep()
            }
            Ev::Key(k, extra) if front => {
                let all = ui::view(h).unwrap_or_default().items;
                let all: Vec<Act> = all.into_iter().map(|i| i.act).collect();
                act = p.p.key(&g, k, extra, &all)
            }
            // The bar at the top can open beside it now. That one closes first.
            Ev::Escape if front && self.panel.as_ref().is_none_or(|p| p.closing.is_some()) => {
                act = p.p.back().then_some(Act::Shut)
            }
            // It speaks to the strip's window, so the others look at their news too.
            Ev::News => {
                p.dirty = true;
                return Ok(Some(e));
            }
            _ => return Ok(Some(e)),
        }
        p.dirty = true;
        if let Some(a) = act {
            let muted = self.mic_off == Some(true);
            let (was, wrote) = (p.p.live(), p.p.edit.is_some());
            let shut = p.p.act(&a, muted, tell);
            if shut {
                self.switch_prompter()?
            } else if p.p.live() && !was {
                // You talk now, and your own program has the keyboard.
                self.give_back_mine()
            } else if p.p.edit.is_some() && !wrote {
                write(p);
                keys::PANEL.store(true, SeqCst)
            }
        }
        Ok(None)
    }
    fn draw_prompter(&mut self) -> Result<()> {
        let still = self.still;
        let Some(p) = &mut self.prompter else {
            return Ok(());
        };
        let gone = p.closing.map(|t| t.elapsed().as_millis());
        if gone.is_some_and(|t| still || t > 170) {
            let p = self.prompter.take().unwrap();
            ui::forget(p.s.hwnd);
            drop(p);
            self.dirty = true;
            self.edge();
            return Ok(());
        }
        let due = p.wake.is_some_and(|t| t <= Instant::now());
        if !(p.dirty || due || p.moving() && p.drawn.elapsed().as_millis() >= 11) {
            return Ok(());
        }
        p.dirty = false;
        p.drawn = Instant::now();
        p.p.tick();
        let hung = p.at.1;
        p.place(home(&self.screen));
        let (hangs, r) = (p.at.1, p.r());
        // From the top it slides down. Anywhere else it fades in.
        let mut seen = 1.0;
        if !(hangs && slide_down(still, p.began, p.closing, p.p.room(), |y| p.s.fall(y))) {
            p.s.fall(0.0);
            let part = |t: Instant| (t.elapsed().as_secs_f32() / 0.14).min(1.0);
            if !still {
                seen = part(p.began) * (1.0 - p.closing.map_or(0.0, part))
            }
        }
        let id = p.s.hwnd.0 as isize;
        let mine = |x: &Option<(isize, Act)>| x.as_ref().filter(|x| x.0 == id).map(|x| x.1.clone());
        let (hover, down) = (mine(&self.hover), mine(&self.down));
        let (flow, light, q) = (&mut self.light, sky::light(), &mut p.p);
        let glows = std::mem::replace(&mut flow.moving, false);
        let mut items = vec![];
        p.s.draw(false, |g| {
            let mut page = Page {
                g,
                flow,
                hover,
                down,
                items: vec![],
                clip: None,
            };
            g.fade(seen, || q.paint(&mut page, r, light, hangs));
            items = page.items
        })?;
        p.dirty |= std::mem::replace(&mut flow.moving, glows);
        p.wake = if p.dirty { ms(8) } else { p.p.wake() };
        let focus = p.p.sel.clone().or(Some(Act::Area));
        let focus = focus.filter(|a| items.iter().any(|i| i.act == *a));
        let was = ui::view(id).and_then(|v| v.focus);
        ui::show(
            p.s.hwnd,
            View {
                name: "Teleprompter".into(),
                items,
                scale: p.s.scale,
                focus: focus.clone(),
            },
        );
        if let Some(a) = focus.filter(|a| p.p.typing && was.as_ref() != Some(a)) {
            crate::access::focused(p.s.hwnd, &a)
        }
        if hung != hangs {
            self.edge()
        }
        Ok(())
    }

    // ---- The clipboard
    fn with_bar<T>(&mut self, f: impl FnOnce(&mut Bar, &mut Clips, &Gfx, Rect) -> T) -> Option<T> {
        match &mut self.panel {
            Some(Panel {
                what: What::Clips(b),
                r,
                closing: None,
                ..
            }) => Some(f(
                b,
                &mut self.clips,
                &self.g,
                Rect::new(r.x, r.y, r.w, bar::ROOM),
            )),
            _ => None,
        }
    }
    fn show_bar(&mut self, touch: bool) -> Result<()> {
        let w = bar::WIDE.min(self.w - 2.0 * EDGE);
        let mut b = Box::new(Bar::new(touch, self.pill_size(), &mut self.clips));
        if touch && self.more.film.is_some() {
            // While you film, you come to stop it.
            b.page = crate::notch::Tab::Film
        }
        let r = Rect::new((self.w - w) / 2.0, 0.0, w, bar::TALL);
        self.window(What::Clips(b), r, 0.0, w!("Quanta tools"), !touch)?;
        if let Some(p) = &self.panel {
            bar::open_door(p.s.hwnd)
        }
        Ok(())
    }
    /// Opened by a touch of the edge it leaves the keyboard with your program, until you want to type in it.
    fn keyboard(&mut self) {
        if self.with_bar(|b, _, _, _| b.types()) != Some(true) {
            return;
        }
        let h = self.panel.as_ref().unwrap().s.hwnd;
        if unsafe { GetForegroundWindow() } != h {
            ui::may_focus(h);
            take_front(h);
            keys::PANEL.store(true, SeqCst)
        }
    }
    /// Gives the keyboard back, when it was here.
    fn give_back_mine(&self) {
        if safety::pid(unsafe { GetForegroundWindow() }) == std::process::id() {
            self.give_back()
        }
    }
    /// The mouse moves over the bar, maybe with something in your hand. True: that was all it meant.
    fn carry(&mut self, x: f32, y: f32) -> Result<bool> {
        let hit = self
            .panel
            .as_ref()
            .and_then(|p| ui::hit(p.s.hwnd.0 as isize, x, y));
        if let Some(p) = self.panel.as_mut().filter(|_| mouse() != self.rest) {
            p.keys = false
        }
        let r = self.panel.as_ref().map(|p| p.r).unwrap_or_default();
        let held = self.down.is_some();
        let c = self.with_bar(|b, _, g, _| {
            b.mouse(r.has(x, y) || held);
            b.drag(g, x, y, hit.as_ref(), r)
        });
        self.panel_dirty = true;
        match c {
            Some(Carry::Begin(id, hx, hy)) => {
                let (w, h) = (bar::W + 2.0 * ROUND, bar::H + 2.0 * ROUND);
                let k = self.scale;
                let s = Surface::new(
                    &self.g,
                    w!("QuantaTip"),
                    Some(ui::proc),
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                    w!("Quanta"),
                    RECT {
                        left: 0,
                        top: 0,
                        right: (w * k) as i32,
                        bottom: (h * k) as i32,
                    },
                    k,
                )?;
                self.ghost = Some(Ghost {
                    s,
                    id,
                    hold: (hx, hy),
                    fly: None,
                });
                self.down = None;
                self.paint_ghost(1.0, 1.0)?;
                self.move_ghost()
            }
            Some(Carry::Move) => self.move_ghost(),
            Some(Carry::Out(id)) => self.carry_out(id)?,
            Some(Carry::File(i)) => self.carry_file(i)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
    fn paint_ghost(&self, size: f32, a: f32) -> Result<()> {
        let (Some(o), Some(What::Clips(b))) = (&self.ghost, self.panel.as_ref().map(|p| &p.what))
        else {
            return Ok(());
        };
        o.s.draw(false, |g| {
            let (w, h) = o.s.size();
            let (x, y) = (w / 2.0 * (1.0 - size), h / 2.0 * (1.0 - size));
            g.fade(a, || {
                g.at(size, x, y, || {
                    let r = Rect::new(ROUND, ROUND, bar::W, bar::H);
                    b.ghost(g, o.id, &self.clips, &self.shelf, r)
                })
            })
        })
    }
    fn move_ghost(&self) {
        if let Some(g) = &self.ghost {
            let (x, y) = mouse();
            let (dx, dy) = g.offset();
            g.s.show(x - dx, y - dy)
        }
    }
    /// You let go over the bar. True: you were carrying something.
    fn landed(&mut self) -> bool {
        let r = self.panel.as_ref().map(|p| p.r).unwrap_or_default();
        let to = self
            .with_bar(|b, c, _, _| b.drop(c, r))
            .unwrap_or(Landed::No);
        if to == Landed::No {
            return false;
        }
        self.panel_dirty = true;
        self.keyboard();
        let (x, y) = mouse();
        if let Some(g) = &mut self.ghost {
            let (dx, dy) = g.offset();
            g.fly = Some((((x - dx) as f32, (y - dy) as f32), to, Instant::now()))
        }
        if self.still {
            self.ghost = None
        }
        true
    }
    fn fly(&mut self) -> Result<()> {
        let Some((from, to, t)) = self.ghost.as_ref().and_then(|g| g.fly.as_ref()) else {
            return Ok(());
        };
        let Some(p) = &self.panel else {
            self.ghost = None;
            return Ok(());
        };
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        let mut o = RECT::default();
        let _ = unsafe { GetWindowRect(p.s.hwnd, &mut o) };
        // The clip's corner, or the middle of the group's name.
        let (long, x, y, last) = match *to {
            Landed::In(x, y) => (130.0, x - bar::W / 2.0, y - bar::H / 2.0, (0.3, 0.2)),
            Landed::Home(x, y) => (170.0, x, y, (1.0, 1.0)),
            Landed::No => (0.0, 0.0, 0.0, (1.0, 1.0)),
        };
        let k = ease([0.2, 0.0, 0.0, 1.0], ms / long);
        let end = (
            o.left as f32 + (x - ROUND) * self.scale,
            o.top as f32 + (y - ROUND) * self.scale,
        );
        let at = (from.0 + (end.0 - from.0) * k, from.1 + (end.1 - from.1) * k);
        if ms >= long {
            self.ghost = None;
            return Ok(());
        }
        if last.0 < 1.0 {
            self.paint_ghost(1.0 + (last.0 - 1.0) * k, 1.0 + (last.1 - 1.0) * k)?
        }
        if let Some(g) = &self.ghost {
            g.s.show(at.0 as i32, at.1 as i32)
        }
        Ok(())
    }
    /// Below the bar: it slides away, and Windows carries the thing into another program.
    fn carry_out(&mut self, id: u64) -> Result<()> {
        let Some(data) = self.clips.carry(id) else {
            self.with_bar(|b, _, _, _| {
                b.note = Note::new("This can not be opened any more.".into(), false)
            });
            self.landed();
            return Ok(());
        };
        let t = Instant::now();
        while let (Some(p), Some(g), false) = (&self.panel, &self.ghost, self.still) {
            let k = t.elapsed().as_secs_f32() / 0.17;
            p.s.fall(-(bar::TALL + EDGE) * ease([0.3, 0.0, 1.0, 1.0], k));
            let ((x, y), (dx, dy)) = (mouse(), g.offset());
            g.s.show(x - dx, y - dy);
            if k >= 1.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(6))
        }
        let (Some(p), Some(g)) = (&self.panel, &self.ghost) else {
            return Ok(());
        };
        let _ = unsafe { ReleaseCapture() };
        // Not hidden: then the keyboard would go to another window, and the bar could not come back.
        unsafe { SetWindowRgn(p.s.hwnd, Some(CreateRectRgn(0, 0, 0, 0)), false) };
        let mut door = RECT::default();
        let _ = unsafe { GetWindowRect(p.s.hwnd, &mut door) };
        door.bottom = door.top + (8.0 * self.scale) as i32;
        let back = bar::carry(&data, g.s.hwnd, g.offset(), door);
        let hwnd = p.s.hwnd;
        self.down = None;
        if back {
            // You came back to the top edge: the bar is there again, with the thing still in your hand.
            unsafe { SetCapture(hwnd) };
            if let Some(p) = &mut self.panel {
                p.cut = (0.0, 0.0);
                p.s.fall(0.0);
                if let What::Clips(b) = &mut p.what {
                    b.size = crate::notch::Glide::at((crate::notch::LEAST, 0.0))
                }
                p.began = Instant::now()
            }
            self.panel_dirty = true
        } else {
            self.ghost = None;
            self.give_back_mine();
            self.drop_panel();
            self.follow()
        }
        Ok(())
    }
    /// Asks for files and documents when the words have changed.
    fn search(&mut self) {
        let old = self.turn;
        let Some((turn, words)) = self.with_start(|s, _, _| (s.turn, s.text.s.clone())) else {
            return;
        };
        if turn != old {
            self.turn = turn;
            self.ask(words)
        }
    }
    fn ask(&self, words: String) {
        if words.trim().is_empty() {
            return;
        }
        if let Some(d) = &self.docs {
            d.ask(self.turn, &words)
        }
        self.finder.ask(names::Ask::Look(self.turn, words))
    }
    /// Answers from the helpers: files, documents, installed apps, pictures.
    fn found(&mut self) {
        while let Ok(n) = self.finder.news.try_recv() {
            self.panel_dirty = true;
            match n {
                names::News::Found(t, f) => {
                    self.with_start(|s, _, _| s.found_files(t, f));
                }
                names::News::Ready => {
                    if let Some(w) = self.with_start(|s, _, _| s.text.s.clone()) {
                        self.ask(w)
                    }
                }
            }
        }
        while let Some((t, v)) = self.docs.as_ref().and_then(|d| d.news.try_recv().ok()) {
            self.with_start(|s, _, _| s.found_text(t, v));
            self.panel_dirty = true
        }
        self.with_start(|s, _, _| s.heard());
        if let Some(mut v) = self.installed.as_ref().and_then(|r| r.try_recv().ok()) {
            self.installed = None;
            for (id, name) in start::OWN {
                let low = find::fold(name);
                let at = v.partition_point(|e| e.low < low);
                v.insert(
                    at,
                    Entry {
                        id: id.into(),
                        name: name.into(),
                        low,
                        target: String::new(),
                        key: id.into(),
                    },
                )
            }
            self.pins = bits::load("pins.txt")
                .map(|t| t.lines().map(String::from).collect())
                .unwrap_or_else(|| start::first_pins(&v));
            // Ready before you open Start for the first time.
            for p in pins::ids(&self.pins).into_iter().filter(|p| !start::own(p)) {
                self.shelf.want(p)
            }
            self.entries = v;
            self.panel_dirty = true
        }
        if self.shelf.collect(&self.g) {
            self.panel_dirty = true;
            if let Some(r) = &mut self.ring {
                r.dirty = true
            }
        }
        if self.clips.collect() {
            self.panel_dirty = true;
            let new = std::mem::take(&mut self.clips.small);
            self.with_bar(|b, c, g, _| {
                for (id, p) in new {
                    b.picture(id, p.and_then(|(px, w, h)| g.bitmap(&px, w, h)))
                }
                b.news(c)
            });
        }
    }
    fn point_in(&mut self, a: Option<Act>) {
        self.with_start(|s, _, _| s.point(a.as_ref()));
        self.with_folders(|f, _, _| f.point(a.as_ref()));
        self.with_bar(|b, _, _, _| b.point(a.as_ref()));
    }
    /// The mouse went down in Start or Folders. True: that was all it meant.
    fn press(&mut self, hit: Option<&Item>, x: f32, y: f32) -> bool {
        self.panel_dirty = true;
        let g = self.g.clone();
        self.with_spot(|s| s.press(&g, hit, x));
        self.with_sheet(|s| s.press(&g, hit, x, y));
        let was = self.in_city();
        if let Some(on) =
            self.with_quick(|q, s| q.side != Side::Main && q.press(&g, hit, x, was, s))
        {
            if on || was && !hit.is_some_and(|i| matches!(i.act, Act::Town(_))) {
                self.panel.as_mut().unwrap().focus = on.then_some(Act::City)
            }
        }
        self.with_start(|s, kit, r| {
            if hit.is_none() {
                s.keep_name(kit);
                if s.menu.take().is_some() {
                    return true;
                }
                s.picked.clear()
            }
            if hit.is_some_and(|i| i.act == Act::Search) {
                let f = s.field(r);
                s.text.press(&g, f, 20.0, 300, x)
            }
            if let Some(i) = hit {
                if i.act != Act::Title {
                    s.keep_name(kit)
                }
                s.grab(&i.act, x, y, kit)
            }
            false
        })
        .or_else(|| {
            self.with_folders(|f, _, _| {
                if hit.is_none() && f.menu.take().is_some() {
                    return true;
                }
                f.press(&g, hit, x);
                if let Some(i) = hit {
                    f.grab(&i.act, i.r, x, y)
                }
                false
            })
        })
        .or_else(|| self.with_tasks(|t, w, r| t.press(hit, x, r, &w.look())))
        .or_else(|| self.with_pointer(|p, l, g| p.press(g, l, hit, x, y)))
        .or_else(|| {
            let r = self.panel.as_ref().map(|p| p.r).unwrap_or_default();
            self.with_bar(|b, c, g, _| b.press(g, hit, r, x, y, c))
        })
        .unwrap_or(false)
    }
    /// With Ctrl or Shift held a click selects, and opens nothing.
    fn choose(&mut self, a: &Act) -> bool {
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let with = (held(VK_CONTROL), held(VK_SHIFT));
        if with == (false, false) {
            return false;
        }
        self.panel_dirty = true;
        self.with_folders(|f, _, _| f.choose(a, with))
            .or_else(|| self.with_start(|s, _, _| s.choose(a, with)))
            == Some(true)
    }
    /// The right mouse button.
    fn menu(&mut self, a: Act, x: f32, y: f32) {
        self.with_start(|s, kit, r| {
            if s.menu.take().is_none() && matches!(a, Act::Go(_) | Act::Do(..)) {
                s.point(Some(&a));
                s.menu_for(Some((x, y)), kit, r)
            }
        });
        self.with_folders(|f, _, r| {
            if f.menu.take().is_none() {
                f.menu_for(Some((a.clone(), x, y)), r)
            }
        });
        self.with_bar(|b, c, _, r| b.menu_for(a, x, y, c, r));
        self.keyboard()
    }
    /// The program you used before is in front again.
    fn give_back(&self) {
        if !self.front.is_invalid() {
            let _ = unsafe { SetForegroundWindow(self.front) };
        }
    }
    fn note(&mut self, t: String) {
        self.with_start(|s, _, _| s.note = Note::new(t, false));
        self.panel_dirty = true
    }
    fn run_start(&mut self, d: Option<start::Do>) -> Result<bool> {
        use start::Do;
        let Some(d) = d else { return Ok(true) };
        let entry = |id: &str| self.entries.iter().find(|e| e.id == id).cloned();
        match d {
            Do::Open(id) if id == start::OWN_SETTINGS => {
                self.close();
                self.show_quick()?;
                self.act_quick(Act::Gear)?;
            }
            Do::Open(id) if id == start::OWN_TASKS => {
                self.close();
                self.show_tasks()?
            }
            Do::Open(id) if id == start::OWN_POINTER => {
                self.close();
                self.show_pointer()?
            }
            Do::Open(id) if id == start::OWN_CONVERTER => self.convert(&[])?,
            Do::Convert(v) => self.convert(&v)?,
            Do::Open(id) if id == start::OWN_DOWNLOAD => self.show_load()?,
            Do::Open(id) if id == start::OWN_VOICE => {
                self.close();
                self.show_tune()
            }
            Do::Open(id) if id == start::OWN_CLIPS => {
                self.close();
                self.show_bar(false)?
            }
            Do::Open(id) if id == start::OWN_PROMPTER => {
                self.close();
                if self.prompter.is_none() {
                    self.switch_prompter()?
                }
            }
            Do::Open(id) => {
                self.close();
                apps::open(Path::new(&id))
            }
            Do::Admin(id) => {
                self.close();
                apps::start(Path::new(&id), w!("runas"))
            }
            Do::Show(path) => {
                self.close();
                apps::show_in_folder(&path)
            }
            Do::Uninstall(id) => {
                self.close();
                let family = id
                    .strip_prefix("shell:AppsFolder\\")
                    .and_then(|i| i.split_once('!'));
                apps::open(Path::new(
                    &family.map_or("ms-settings:appsfeatures".into(), |f| {
                        format!("ms-settings:appsfeatures-app?{}", f.0)
                    }),
                ))
            }
            Do::Take(n) => {
                bits::copy(&n);
                self.note(format!("{n} copied."))
            }
            Do::Load(url) => {
                if let Some(w) = crate::get::What::find(&url) {
                    self.load(w)?
                }
            }
            Do::Web(words) => {
                self.close();
                apps::open(Path::new(&format!(
                    "https://www.google.com/search?q={}",
                    bits::web(&words)
                )))
            }
            Do::Forget => {
                if !recent::clear() {
                    self.note("This could not be saved. Is the disk full?".into())
                }
            }
            Do::NoRecent => {
                self.set.recent = false;
                self.set.save();
                self.with_start(|s, _, _| s.forget());
                self.note("Quanta's Settings can show them again.".into())
            }
            Do::Group(_) | Do::Into(..) | Do::Out(_) | Do::Step(..) => {}
            Do::Copy(path) => {
                bits::copy(&path);
                self.note("Path copied.".into())
            }
            Do::Pin(id) => {
                let Some(e) = entry(&id) else { return Ok(true) };
                let was = pins::has(&self.pins, &id);
                if was {
                    self.pins = pins::without(&self.pins, &id)
                } else {
                    self.pins.push(id)
                }
                let saved = bits::save("pins.txt", &self.pins.join("\n"));
                self.note(match saved {
                    Err(_) => "This could not be saved. Is the disk full?".into(),
                    _ if was => format!("{} is off your pinned apps.", e.name),
                    _ => format!("{} is pinned.", e.name),
                })
            }
            Do::Strip(id) => {
                let Some(e) = entry(&id) else { return Ok(true) };
                let saved = self.apps.switch(&self.g, &e.key, &e.name, &e.id);
                self.dirty = true;
                let on = self.apps.pinned(&e.key);
                self.note(match saved {
                    Err(_) => "This could not be saved. Is the disk full?".into(),
                    _ if on => format!("{} is on the strip.", e.name),
                    _ => format!("{} is off the strip.", e.name),
                })
            }
            // In a test nothing may really switch the laptop off.
            _ if std::env::var_os("QUANTA_QUIET").is_some() => self.note(format!("Test: {d:?}")),
            Do::Lock => {
                self.close();
                sys::power(sys::Power::Lock)
            }
            Do::Sleep => {
                self.close();
                sys::power(sys::Power::Sleep)
            }
            Do::Hibernate => {
                self.close();
                sys::power(sys::Power::Hibernate)
            }
            Do::Switch => {
                self.close();
                sys::power(sys::Power::Switch)
            }
            Do::Update => sys::power(sys::Power::Update),
            Do::Restart => sys::power(sys::Power::Restart),
            Do::Off => sys::power(sys::Power::Off),
            Do::SignOut => sys::power(sys::Power::SignOut),
        }
        Ok(true)
    }
    fn run_folders(&mut self, d: Option<folders::Do>) -> Result<()> {
        use folders::Do;
        match d {
            Some(Do::Convert(v)) => self.convert(&v)?,
            Some(Do::Open(p)) => {
                self.close();
                apps::open(Path::new(&p))
            }
            Some(Do::Show(p)) => {
                self.close();
                apps::show_in_folder(&p)
            }
            Some(Do::OpenBin) => {
                self.close();
                apps::open(Path::new("shell:RecycleBinFolder"))
            }
            Some(Do::With(p)) => self.sheet(Box::new(crate::files::With::new(&p)))?,
            Some(Do::About(p)) => self.sheet(Box::new(crate::files::About::new(&p)))?,
            Some(Do::LetGo(root)) => self.let_go(&root),
            Some(Do::Work(p)) => self.work(p),
            Some(Do::Stop) => self.stop_work(),
            _ => {}
        }
        Ok(())
    }
    /// The keyboard in Start and Folders. None: another panel is open.
    fn key_in(&mut self, k: VIRTUAL_KEY, extra: bool) -> Result<Option<bool>> {
        let folders = self.with_folders(|f, _, _| (f.menu.is_some() || f.typing(), f.sel.clone()));
        let busy = match &folders {
            Some(f) => f.0,
            None => match self.with_start(|s, _, _| s.busy()) {
                Some(b) => b,
                None => return Ok(None),
            },
        };
        self.panel_dirty = true;
        let Some(p) = &mut self.panel else {
            return Ok(None);
        };
        let shown = std::mem::replace(&mut p.keys, true);
        if k == VK_TAB && !busy {
            let all: Vec<Act> = ui::view(p.s.hwnd.0 as isize)
                .map(|v| v.items.into_iter().map(|i| i.act).collect())
                .unwrap_or_default();
            // In Start the arrows move among the apps, and Tab among the rest.
            let all: Vec<Act> = all
                .into_iter()
                .filter(|a| folders.is_some() || !matches!(a, Act::Go(_) | Act::Jump(_)))
                .collect();
            let now = match &folders {
                Some(f) => f.1.clone(),
                None => p.focus.clone().or(Some(Act::Search)),
            };
            let n = all.len() as i32;
            if n > 0 {
                let i = all.iter().position(|a| Some(a) == now.as_ref());
                let to = match i {
                    Some(i) if shown || folders.is_none() => i as i32 + if extra { -1 } else { 1 },
                    Some(i) => i as i32,
                    None => 0,
                };
                p.focus = Some(all[to.rem_euclid(n) as usize].clone());
                let to = p.focus.clone();
                self.with_folders(|f, _, _| f.sel = to);
            }
            return Ok(Some(true));
        }
        if folders.is_some() {
            let arrow = matches!(k, VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT);
            // The first arrow key only shows where you are.
            if !(arrow && !shown && !busy) {
                let d = self.with_folders(|f, w, r| f.key(k, extra, w, r)).flatten();
                self.run_folders(d)?
            }
            return Ok(Some(true));
        }
        let button = p.focus.clone().filter(|a| *a != Act::Search && !busy);
        if let (Some(a), VK_RETURN | VK_SPACE) = (&button, k) {
            return self.act(a.clone(), None).map(Some);
        }
        if !busy {
            p.focus = None
        }
        let d = self
            .with_start(|s, kit, r| s.key(k, extra, kit, r))
            .flatten();
        self.search();
        self.run_start(d).map(Some)
    }
    fn show_start(&mut self) -> Result<()> {
        // A new program may have been installed since the last time.
        let to = self.strip.hwnd.0 as isize;
        self.installed = Some(bits::installed(to, ui::NEWS));
        self.finder.ask(names::Ask::Fresh);
        let r = Rect::new(
            74.0,
            12.0,
            start::WIDE.min(self.w - 74.0 - 12.0),
            self.h - 24.0,
        );
        self.window(
            What::Start(Start::new(
                self.turn,
                self.set.recent.then(|| recent::ask(to, ui::NEWS)),
            )),
            r,
            0.0,
            w!("Start"),
            true,
        )?;
        self.docs = Some(Docs::new(to, ui::NEWS));
        Ok(())
    }
    fn show_folders(&mut self) -> Result<()> {
        let r = Rect::new(74.0, 12.0, folders::WIDE, (self.h - 24.0).min(656.0));
        let f = Folders::new(self.set.size, self.set.sort);
        self.window(What::Folders(f), r, 0.0, w!("Folders"), true)
    }
    /// You type in the box for your city.
    fn in_city(&self) -> bool {
        matches!(
            &self.panel,
            Some(Panel {
                what: What::Quick(_),
                closing: None,
                focus: Some(Act::City),
                ..
            })
        )
    }
    fn mute_out(&mut self) {
        if let Some(o) = &self.out {
            if o.muted() {
                o.mute(false);
                if o.level() == 0 {
                    o.set_level(30)
                }
            } else if o.level() == 0 {
                o.set_level(30)
            } else {
                o.mute(true)
            }
            self.listen()
        }
    }
    fn switch_air(&mut self) {
        match self.before.take() {
            None => {
                let old = (self.sys.wifi == Some(true), self.sys.blue == Some(true));
                self.before = Some(old);
                let _ = bits::save(AIR, &format!("{} {}", old.0, old.1));
                self.sys.wifi = self.sys.wifi.map(|_| false);
                self.sys.blue = self.sys.blue.map(|_| false);
                self.sys.net = None;
                self.helper.ask(Ask::Fly(false, false))
            }
            Some((w, b)) => {
                let _ = bits::save(AIR, "");
                self.helper.ask(Ask::Fly(
                    w || self.sys.wifi == Some(true),
                    b || self.sys.blue == Some(true),
                ))
            }
        }
    }
    fn act_quick(&mut self, act: Act) -> Result<bool> {
        if let Act::Town(i) = act {
            if let Some(t) = self.with_quick(|q, _| q.towns.pick(i)) {
                self.typed(t)
            }
            return Ok(true);
        }
        let Some(Panel {
            what: What::Quick(q),
            focus,
            ..
        }) = &mut self.panel
        else {
            return Ok(true);
        };
        self.panel_dirty = true;
        self.dirty = true;
        let ask = |a| self.helper.ask(a);
        let page = |p: &str| apps::open(Path::new(p));
        match act {
            Act::Mute => self.mute_out(),
            Act::List(l) => {
                q.ask = None;
                q.pw.clear();
                q.bad.clear();
                let off = l == WIFI && self.sys.wifi != Some(true)
                    || l == TOOTH && self.sys.blue != Some(true)
                    || l == quick::SPOT && self.sys.spot.as_ref().is_some_and(|s| !s.on);
                if off {
                    return self.act_quick(Act::Flip(l));
                }
                q.list = if q.list == Some(l) { None } else { Some(l) };
                ask(Ask::Look(true))
            }
            Act::Flip(quick::SPOT) => {
                if let Some(s) = &mut self.sys.spot {
                    s.on = !s.on;
                    // Its name and password are what you need next.
                    q.list = s.on.then_some(quick::SPOT);
                    ask(Ask::Spot(s.on))
                }
            }
            Act::Flip(l) => {
                let on = if l == WIFI {
                    &mut self.sys.wifi
                } else {
                    &mut self.sys.blue
                };
                let new = *on != Some(true);
                *on = Some(new);
                if q.list == Some(l) {
                    q.list = None
                }
                ask(if l == WIFI {
                    Ask::Wifi(new)
                } else {
                    Ask::Blue(new)
                })
            }
            Act::Air => self.switch_air(),
            Act::Night => {
                self.night = !self.night && sys::night(true);
                if !self.night {
                    sys::night(false);
                }
            }
            Act::Pick(OUT, i) => {
                if let Some(o) = self.sys.outs.get(i) {
                    ask(Ask::Output(o.id.clone()));
                    let id = o.id.clone();
                    for o in &mut self.sys.outs {
                        o.used = o.id == id
                    }
                    self.out = None;
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_millis(250));
                        sys::tone()
                    });
                }
            }
            Act::Pick(quick::MICS, i) => {
                if let Some(o) = self.sys.mics.get(i) {
                    ask(Ask::Output(o.id.clone()));
                    let id = o.id.clone();
                    for o in &mut self.sys.mics {
                        o.used = o.id == id
                    }
                }
            }
            Act::Pick(quick::SPOT, i) => {
                if let Some(s) = &self.sys.spot {
                    bits::copy(if i == 0 { &s.name } else { &s.key });
                }
            }
            Act::Do(quick::TILE, 0) => {
                let on = self.sys.saver != Some(true);
                self.sys.saver = Some(on);
                ask(Ask::Saver(on))
            }
            Act::Do(quick::TILE, 1) => {
                self.close();
                self.hot(keys::SCREENS)?
            }
            Act::Do(quick::TILE, 2) => {
                self.close();
                self.give_back();
                sys::press(&[VK_LWIN, VK_K])
            }
            Act::Do(quick::TILE, i) => {
                let i = (i - 3).min(2);
                let on = self.sys.helpers[i];
                self.sys.helpers[i] = !on;
                self.close();
                self.give_back();
                crate::switches::flip_helper(i, on)
            }
            Act::Pick(WIFI, _) if self.sys.hidden => page("ms-settings:privacy-location"),
            Act::Pick(WIFI, i) => {
                if let Some(n) = self.sys.nets.get(i).cloned() {
                    if n.used {
                        ask(Ask::Leave)
                    } else if n.known || !n.lock {
                        q.ask = None;
                        ask(Ask::Join(n, String::new()))
                    } else if !n.simple() {
                        page("ms-settings:network-wifi")
                    } else {
                        q.pw.clear();
                        q.bad.clear();
                        let same = q.ask.as_ref() == Some(&n.name);
                        q.ask = (!same).then_some(n.name);
                        *focus = Some(Act::Key)
                    }
                }
            }
            Act::Pick(_, i) => {
                if let Some(d) = self.sys.devices.get(i) {
                    if d.sound {
                        ask(Ask::Sound(d.name.clone(), !d.on))
                    } else {
                        page("ms-settings:bluetooth")
                    }
                }
            }
            Act::Join => {
                if q.pw.chars().count() < 8 {
                    q.bad = "A Wi-Fi password has at least 8 characters.".into()
                } else if let Some(n) = self
                    .sys
                    .nets
                    .iter()
                    .find(|n| Some(&n.name) == q.ask.as_ref())
                    .cloned()
                {
                    self.sys.joining = Some(n.name.clone());
                    ask(Ask::Join(n, std::mem::take(&mut q.pw)));
                    q.ask = None
                }
            }
            Act::Cancel => {
                q.ask = None;
                q.pw.clear();
                q.bad.clear()
            }
            Act::AddDevice => page("ms-settings:bluetooth"),
            Act::Key => *focus = Some(Act::Key),
            Act::Gear => {
                self.auto = setup::starts();
                self.wall = setup::wallpaper();
                *q = Quick::page(Side::Settings, &self.set);
                *focus = Some(Act::Back)
            }
            Act::Whole => {
                self.set.whole = !self.set.whole;
                self.finder.ask(names::Ask::Whole(self.set.whole));
                self.set.save();
            }
            Act::City => *focus = Some(Act::City),
            // On the card it counts when you press Start Quanta.
            Act::Auto if q.side == Side::First => q.auto = !q.auto,
            Act::Auto => {
                setup::start_with_windows(!self.auto);
                self.auto = setup::starts()
            }
            Act::Begin => {
                setup::start_with_windows(q.auto);
                self.set.met = true;
                self.set.save();
                self.close();
                self.give_back()
            }
            Act::Back => {
                *q = Quick::default();
                *focus = Some(Act::Gear)
            }
            Act::AskOff => {
                q.sure = true;
                *focus = Some(Act::Stay)
            }
            Act::Stay => {
                q.sure = false;
                *focus = Some(Act::AskOff)
            }
            Act::Do(k, i) => {
                let set = &mut self.set;
                match k {
                    quick::CARDS => {
                        set.cards = !set.cards;
                        self.mail.ask(crate::notify::Ask::Cards(set.cards))
                    }
                    quick::RECENT => set.recent = !set.recent,
                    quick::LIVE => {
                        set.live[i] = !set.live[i];
                        self.side_new = true
                    }
                    quick::LOCKED => {
                        set.lock = !set.lock;
                        if !set.lock {
                            std::thread::spawn(skin::unlock);
                        }
                    }
                    _ => {
                        set.green = !set.green;
                        if !set.green {
                            std::thread::spawn(skin::unpaint);
                        }
                    }
                }
                self.set.save();
                self.dress()
            }
            Act::TurnOff => {
                skin::unlock();
                skin::unpaint();
                return Ok(false);
            }
            _ => {}
        }
        Ok(true)
    }
    fn key(&mut self, k: VIRTUAL_KEY, extra: bool) -> Result<bool> {
        if let Some(r) = self.key_in(k, extra)? {
            return Ok(r);
        }
        if self.with_tasks(|_, _, _| ()).is_some() {
            let p = self.panel.as_mut().unwrap();
            p.keys = true;
            let focus = p.focus.clone();
            let items = ui::view(p.s.hwnd.0 as isize).map_or(vec![], |v| v.items);
            self.panel_dirty = true;
            let a = self
                .with_tasks(|t, w, _| t.key(k, extra, focus.as_ref(), &items, &w.look()))
                .flatten();
            self.wants();
            return a.map_or(Ok(true), |a| self.act(a, None));
        }
        if self.with_pointer(|_, _, _| ()).is_some() {
            let p = self.panel.as_mut().unwrap();
            p.keys = true;
            let focus = p.focus.clone();
            let items = ui::view(p.s.hwnd.0 as isize).map_or(vec![], |v| v.items);
            self.panel_dirty = true;
            let a = self
                .with_pointer(|p, l, _| p.key(l, k, extra, focus.as_ref(), &items))
                .flatten();
            return a.map_or(Ok(true), |a| self.act(a, None));
        }
        if self
            .with_bar(|b, c, g, r| b.key(g, k, extra, c, r))
            .is_some()
        {
            if let Some(a) = self.with_bar(|b, _, _, _| b.ask.take()).flatten() {
                self.act(a, None)?;
            }
            if let Some((a, by)) = self.with_bar(|b, _, _, _| b.push.take()).flatten() {
                let v = match a {
                    Act::Loud(i) => self.sys.voices.get(i).map(|v| v.v),
                    _ => self.vol,
                };
                if let Some(v) = v {
                    self.set(a, (v as i32 + by).clamp(0, 100) as u8)
                }
            }
            self.bar_load()?;
            if let Some(p) = &mut self.panel {
                p.keys = true
            }
            self.panel_dirty = true;
            return Ok(true);
        }
        if self.in_city() {
            if k == VK_TAB {
                self.with_quick(|q, s| q.towns.reset(s.city.as_ref()));
            } else if let Some(t) = self.with_quick(|q, _| q.towns.key(k, extra)).flatten() {
                self.typed(t);
                return Ok(true);
            } else if k == VK_RETURN || k == VK_SPACE {
                // Nothing to choose: on the card, on to the button.
                if k == VK_RETURN && self.first() {
                    let p = self.panel.as_mut().unwrap();
                    p.focus = Some(Act::Begin);
                    p.keys = true
                }
                self.panel_dirty = true;
                return Ok(true);
            }
        }
        if self.with_spot(|_| ()).is_some() {
            self.panel_dirty = true;
            let p = self.panel.as_mut().unwrap();
            let at = p.focus.clone();
            let name = at == Some(Act::Naming);
            if name && self.with_spot(|s| s.key(k, extra)) == Some(true) || name && k == VK_SPACE {
                return Ok(true);
            }
            if name && k == VK_RETURN {
                return self.act(Act::Make, None);
            }
            if k == VK_LEFT {
                if self.with_spot(Spot::back) == Some(true) {
                    self.run_spot(None)?
                }
                return Ok(true);
            }
            if k == VK_RIGHT {
                if let Some(a) = at.filter(|a| self.with_spot(|s| s.more(a)) == Some(true)) {
                    return self.act(a, None);
                }
                return Ok(true);
            }
        }
        let at = self.panel.as_ref().and_then(|p| p.focus.clone());
        if let Some(w) = self.with_sheet(|s| s.key(k, extra, at.as_ref())).flatten() {
            if let Some(p) = &mut self.panel {
                p.keys = true
            }
            return self.run_sheet(w);
        }
        let Some(p) = &mut self.panel else {
            return Ok(true);
        };
        let Some(v) = ui::view(p.s.hwnd.0 as isize) else {
            return Ok(true);
        };
        self.panel_dirty = true;
        let typing = matches!(&p.what, What::Quick(q) if q.ask.is_some());
        let now = v
            .items
            .iter()
            .position(|i| Some(&i.act) == p.focus.as_ref());
        let kind = now.map(|n| v.items[n].kind.clone());
        let n = v.items.len();
        if n == 0 {
            return Ok(true);
        }
        let side = match k {
            VK_RIGHT => 1,
            VK_LEFT => -1,
            _ => 0,
        };
        if let (Some(Kind::Slider(x)), true) = (&kind, side != 0) {
            let a = p.focus.clone().unwrap();
            self.set(a, (*x as i32 + side * 2).clamp(0, 100) as u8);
            return Ok(true);
        }
        let step = match k {
            VK_TAB if extra => -1,
            VK_TAB | VK_DOWN => 1,
            VK_UP => -1,
            _ if side != 0 && !typing => side,
            _ => 0,
        };
        if step != 0 {
            let to = now.map_or(if step > 0 { 0 } else { n - 1 }, |i| {
                (i as i32 + step).rem_euclid(n as i32) as usize
            });
            p.focus = Some(v.items[to].act.clone());
            p.keys = true;
            crate::access::focused(p.s.hwnd, &v.items[to].act);
            return Ok(true);
        }
        match k {
            VK_BACK if typing => {
                if let What::Quick(q) = &mut p.what {
                    q.pw.pop();
                    q.bad.clear()
                }
            }
            VK_RETURN if typing && !matches!(p.focus, Some(Act::Cancel)) => {
                return self.act(Act::Join, None);
            }
            VK_RETURN | VK_SPACE => {
                if let Some(a) = p.focus.clone().filter(|_| !(typing && k == VK_SPACE)) {
                    if !matches!(kind, Some(Kind::Slider(_)) | None) {
                        return self.act(a, None);
                    }
                }
            }
            _ => {}
        }
        Ok(true)
    }

    // ---- The converter
    /// The teleprompter or the ring is open too, or the keyboard is on the strip.
    fn has_more(&self) -> bool {
        self.walk.is_some()
            || self.notch.holds()
            || self.shoots()
            || matches!(&self.prompter, Some(p) if p.closing.is_none())
            || matches!(&self.ring, Some(r) if r.closing.is_none())
    }
    fn show_ring(&mut self, files: &[String], by: By, at: (i32, i32)) -> Result<()> {
        if self.ring.as_mut().is_some_and(|r| r.busy(at)) {
            return Ok(());
        }
        // The old one goes first: it stops its work and cleans up.
        self.ring = None;
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        let edge = if self.shown { STRIP } else { 0.0 };
        self.ring = Some(Box::new(Ring::new(
            &self.g,
            self.strip.hwnd.0 as isize,
            self.still,
            self.screen,
            self.scale,
            edge,
            at,
            by,
            &files,
        )?));
        Ok(())
    }
    /// From a menu it opens where the mouse is, with the keyboard in the middle.
    fn convert(&mut self, files: &[String]) -> Result<()> {
        let s = self.screen;
        let at = if self.panel.as_ref().is_some_and(|p| p.keys) {
            ((s.left + s.right) / 2, (s.top + s.bottom) / 2)
        } else {
            mouse()
        };
        self.close();
        self.show_ring(files, By::Click, at)
    }
    fn close_ring(&mut self) {
        let Some(r) = &mut self.ring else { return };
        if r.waiting() {
            // Nobody has seen it.
            self.ring = None
        } else if r.closing.is_none() {
            r.closing = Some(Instant::now());
            if unsafe { GetForegroundWindow() } == r.hwnd() {
                self.give_back()
            }
        }
        keys::PANEL.store(self.has_panel() || self.has_more(), SeqCst)
    }
    /// What happens on the ring. Gives the event back when it was meant for something else.
    fn on_ring(&mut self, e: Ev) -> Option<Ev> {
        let Some(r) = self.ring.as_mut() else {
            return Some(e);
        };
        let h = r.hwnd().0 as isize;
        // The stars take no keyboard, so a click there has to be seen here.
        if matches!(e, Ev::Down(w, ..) if w != h) && !r.stays() {
            self.close_ring();
            return Some(e);
        }
        let out = r.on(&e);
        if let Some(v) = r.kept.take() {
            self.close_ring();
            self.keep(&v);
            return None;
        }
        if matches!(e, Ev::Move(w, ..) if w == h) {
            self.at = h
        }
        match out {
            Out::Not => return Some(e),
            Out::Mine => {}
            Out::Close => {
                // Only a new shake or a new visit to the stars brings it back.
                if let Some(s) = &mut self.shake {
                    s.calm_down()
                }
                self.close_ring()
            }
            Out::Open(p) => {
                self.close_ring();
                apps::open(&p)
            }
            Out::Show(p) => {
                self.close_ring();
                apps::show_in_folder(&p.to_string_lossy())
            }
        }
        None
    }
    /// While you drag something in another program: a shake, or holding it over the stars, opens the ring under the mouse.
    fn shaking(&mut self) -> Result<()> {
        let Some(s) = &mut self.shake else {
            return Ok(());
        };
        let now = Instant::now();
        if s.next > now {
            return Ok(());
        }
        s.next = now + Duration::from_millis(10);
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0 {
            // The file arrives a moment after you let go. Until then the window must stay.
            let up = *s.up.get_or_insert(now);
            if now.duration_since(up).as_millis() > 500 {
                self.shake = None;
                self.file_over((i32::MIN / 2, 0));
                if self.ring.as_ref().is_some_and(|r| r.waiting()) {
                    self.ring = None
                }
            }
            return Ok(());
        }
        let (x, y) = mouse();
        self.file_over((x, y));
        let Some(s) = &mut self.shake else {
            return Ok(());
        };
        let shook = s.feed(now, x, (32.0 * self.scale) as i32);
        let under = unsafe { WindowFromPoint(POINT { x, y }) };
        let over = self.skies.first().is_some_and(|k| k.surface.hwnd == under);
        let held = s.stars(over, x, y);
        // shortcut: only on the main screen, like all panels. Follow the mouse when Quanta's panels do.
        let here = x >= self.screen.left
            && x < self.screen.right
            && y >= self.screen.top
            && y < self.screen.bottom;
        if (shook || held) && here && self.ring.as_ref().is_none_or(|r| r.closing.is_some()) {
            s.calm_down();
            self.show_ring(&[], By::Drag, (x, y))?
        }
        Ok(())
    }

    // ---- The small windows
    fn close(&mut self) {
        self.with_start(|s, kit, _| s.keep_name(kit));
        let pill = self.pill_size();
        keys::PANEL.store(self.has_more(), SeqCst);
        if let Some(p) = &mut self.panel {
            if p.closing.is_none() {
                p.closing = Some(Instant::now());
                match &mut p.what {
                    What::Quick(q) => q.pw.clear(),
                    What::Folders(f) => f.keep_name(),
                    What::Clips(b) => {
                        b.keep(&mut self.clips);
                        b.size.to(pill, crate::notch::SHUT)
                    }
                    What::Tasks(_) => self.watch.ask(Order::Close),
                    _ => {}
                }
                self.panel_dirty = true
            }
            ui::pointer(None)
        }
        if self.open && !self.over && self.shown {
            self.hide_at = ms(280)
        }
    }
    fn window(&mut self, what: What, r: Rect, from: f32, name: PCWSTR, keys: bool) -> Result<()> {
        self.drop_panel();
        let (screen, k) = match &what {
            What::Spot(s) => (s.screen, s.scale),
            _ => (self.screen, self.scale),
        };
        let left = if screen == self.screen { STRIP } else { 0.0 };
        let (x, y, w, h) = match &what {
            What::Spot(_) | What::Sheet(_) => {
                let (x, y) = ((r.x - EDGE).max(left), (r.y - EDGE).max(0.0));
                (x, y, r.x - x + r.w + EDGE, r.y - y + r.h + EDGE)
            }
            What::Quick(q) if q.side == Side::First => (
                r.x - EDGE,
                (r.y - EDGE).max(0.0),
                r.w + 2.0 * EDGE,
                r.h + 2.0 * EDGE,
            ),
            What::Quick(_) => (STRIP, 0.0, LEFT + r.w + EDGE, self.h),
            What::Clips(_) => (r.x - EDGE, 0.0, r.w + 2.0 * EDGE, bar::ROOM),
            _ => (
                STRIP,
                (r.y - EDGE).max(0.0),
                LEFT + r.w + EDGE,
                r.h + 2.0 * EDGE,
            ),
        };
        let at = RECT {
            left: screen.left + (x * k) as i32,
            top: screen.top + (y * k) as i32,
            right: screen.left + ((x + w) * k) as i32,
            bottom: (screen.top + ((y + h) * k) as i32).min(screen.bottom),
        };
        let s = Surface::new(
            &self.g,
            if keys || matches!(what, What::Clips(_)) {
                w!("QuantaPanel")
            } else {
                w!("QuantaPeek")
            },
            Some(ui::proc),
            if keys || matches!(what, What::Clips(_)) {
                WS_EX_TOPMOST
            } else {
                WS_EX_TOPMOST | WS_EX_NOACTIVATE
            },
            name,
            at,
            k,
        )?;
        if !keys {
            ui::never_focus(s.hwnd)
        }
        let r = Rect::new(
            r.x - x,
            r.y - at.top as f32 / k + screen.top as f32 / k,
            r.w,
            r.h,
        );
        self.panel = Some(Panel {
            from: from - r.y,
            s,
            what,
            r,
            began: Instant::now(),
            closing: None,
            focus: None,
            keys,
            cut: (0.0, 0.0),
        });
        self.tip.now = None;
        self.peek_at = None;
        self.draw_panel()?;
        let p = self.panel.as_ref().unwrap();
        p.s.show(at.left, at.top);
        if keys {
            self.rest = mouse();
            take_front(p.s.hwnd);
            keys::PANEL.store(true, SeqCst)
        }
        self.follow();
        Ok(())
    }
    fn drop_panel(&mut self) {
        if let Some(p) = self.panel.take() {
            ui::forget(p.s.hwnd);
            self.mail.ask(crate::notify::Ask::Near(false));
            if let What::Tasks(_) = p.what {
                tasks::close_door(p.s.hwnd);
                self.watch.ask(Order::Close);
                self.lost_at = None;
                self.shelf.tidy()
            }
            if matches!(p.what, What::Start(_) | What::Folders(_)) {
                self.docs = None;
                self.shelf.tidy()
            }
            if let What::Clips(_) = p.what {
                tasks::close_door(p.s.hwnd);
                self.clips.forget();
                self.clips.bump();
                self.ghost = None;
                self.shelf.tidy()
            }
            if let What::Peek { thumbs, .. } = &p.what {
                for t in thumbs {
                    let _ = unsafe { DwmUnregisterThumbnail(*t) };
                }
            }
            if self
                .hover
                .as_ref()
                .is_some_and(|h| h.0 == p.s.hwnd.0 as isize)
            {
                self.hover = None
            }
        }
    }
    fn show_quick(&mut self) -> Result<()> {
        self.listen();
        let q = Quick::default();
        let h = q.height(
            &Self::facts(
                &self.sys,
                self.vol,
                self.night,
                self.before.is_some(),
                &self.set,
                self.auto,
                self.wall,
            ),
            self.h - 24.0,
        );
        self.helper.ask(Ask::Look(true));
        self.look_at = Instant::now() + Duration::from_secs(6);
        self.window(
            What::Quick(q),
            Rect::new(74.0, self.h - 12.0 - h, WIDE, h),
            0.0,
            w!("Quick settings"),
            true,
        )
    }
    fn show_tray(&mut self) -> Result<()> {
        let all = tray::icons();
        let (cols, rows) = tray_grid(all.len());
        let w = if all.is_empty() {
            260.0
        } else {
            28.0 + cols as f32 * 52.0 - 6.0
        }
        .max(116.0);
        let h = 61.0 + rows as f32 * 52.0 - 6.0;
        let y = ui::view(self.strip.hwnd.0 as isize)
            .and_then(|v| {
                v.items
                    .iter()
                    .find(|i| i.act == Act::Tray)
                    .map(|i| i.r.mid().1)
            })
            .unwrap_or(self.h - 280.0);
        let top = (y - h / 2.0).clamp(12.0, (self.h - h - 12.0).max(12.0));
        self.window(
            What::Tray(all),
            Rect::new(74.0, top, w, h),
            y,
            w!("Small icons"),
            true,
        )
    }
    /// `keys`: you came by keyboard, so it goes on in the previews.
    /// What the app plays whose previews you see.
    fn song(&self) -> Option<Song> {
        if let Some(Panel {
            what: What::Quick(_),
            ..
        }) = &self.panel
        {
            let all = self.playing.list();
            return all.iter().find(|s| s.on).or(all.first()).cloned();
        }
        let Some(Panel {
            what: What::Peek { key, .. },
            ..
        }) = &self.panel
        else {
            return None;
        };
        let a = self.apps.list.iter().find(|a| a.key == *key)?;
        self.playing
            .list()
            .into_iter()
            .find(|s| s.from(&a.id, &a.key))
    }
    fn peek(&mut self, key: String, y: f32, keys: bool) -> Result<()> {
        // shortcut: no more windows than fit beside each other, scroll them when someone works with more
        let Some(a) = self.apps.list.iter().find(|a| a.key == key) else {
            return Ok(());
        };
        let fit = ((self.w - 74.0 - 40.0) / 186.0) as usize;
        let wins: Vec<_> = a
            .wins
            .iter()
            .take(fit)
            .map(|h| (*h, apps::title(*h)))
            .collect();
        if wins.is_empty() {
            return Ok(());
        }
        let w = 18.0 + wins.len() as f32 * 186.0;
        // An app that plays something gets a row with three buttons.
        self.playing.say(Say::Near);
        let song = self.playing.list().iter().any(|s| s.from(&a.id, &a.key));
        let high = if song { 186.0 + SONG } else { 186.0 };
        let top = (y - 93.0).clamp(12.0, self.h - 12.0 - high);
        let name = a.name.clone();
        self.window(
            What::Peek {
                key,
                y,
                app: name,
                wins,
                thumbs: vec![],
            },
            Rect::new(74.0, top, w, high),
            y,
            w!("Open windows"),
            keys,
        )?;
        if let Some(Panel {
            s,
            what: What::Peek { wins, thumbs, .. },
            focus,
            ..
        }) = &mut self.panel
        {
            *thumbs = wins
                .iter()
                .map(|(h, _)| unsafe { DwmRegisterThumbnail(s.hwnd, *h) }.unwrap_or(0))
                .collect();
            if keys {
                *focus = wins.first().map(|w| Act::Window(w.0.0 as isize))
            }
        }
        self.panel_dirty = true;
        Ok(())
    }

    /// Windows opened or closed: the previews follow, without opening anew.
    fn peek_again(&mut self) {
        let Some(Panel {
            what: What::Peek { key, y, wins, .. },
            closing: None,
            keys,
            ..
        }) = &self.panel
        else {
            return;
        };
        let (key, y, keys) = (key.clone(), *y, *keys);
        let now = self.apps.list.iter().find(|a| a.key == key);
        let now = now.map_or(vec![], |a| a.wins.clone());
        if now.is_empty() {
            return self.close();
        }
        let high = self.panel.as_ref().is_some_and(|p| p.r.h > 190.0);
        if now.len() == wins.len()
            && wins.iter().all(|w| now.contains(&w.0))
            && high == self.song().is_some()
        {
            self.panel_dirty |= high;
            return;
        }
        if self.peek(key, y, keys).is_ok() {
            if let Some(p) = &mut self.panel {
                p.began -= Duration::from_secs(1)
            }
            // It may be smaller now, and the mouse beside it.
            self.unpeek_at = (!keys).then(|| ms(700)).flatten()
        }
    }

    // ---- Drawing
    fn draw(&mut self) -> Result<()> {
        self.look_runs();
        self.fly()?;
        self.draw_prompter()?;
        self.draw_ring()?;
        let gone = self.drawn.elapsed().as_millis() as u64;
        let moved = self.moved.elapsed().as_millis() as u64 >= self.gap().saturating_sub(1);
        if self.starry() && (moved || self.side_new && gone >= self.side_gap())
            || self.calm
                && self.awake
                && (self.side_new || self.beat % 60 == 0 && self.drawn.elapsed().as_secs() > 1)
        {
            // Between two pictures of the background only the cards change.
            let moved = moved || self.calm;
            if !self.calm {
                if moved {
                    self.drift += self.moved.elapsed().as_secs_f32().min(0.15);
                    self.moved = Instant::now()
                }
            }
            let (h, m, _) = sky::clock();
            let hour = self.set.follow.then_some(h as f32 + m as f32 / 60.0);
            self.drawn = Instant::now();
            // While a list turns, the next picture follows at once.
            let turns = self.live.gliding();
            self.side_new = self.live.glide(self.calm);
            let main = self.skies.first().map(|s| s.surface.hwnd.0 as isize);
            let facts = side::Facts {
                now: self.now.as_ref().map(|n| n.0),
                city: self.set.city.is_some(),
                focus: self.mail.look().left(),
                games: &self.games,
                live: &self.live,
                cards: self.set.live,
                hover: (self.hover.as_ref())
                    .filter(|h| Some(h.0) == main)
                    .map(|h| h.1.clone()),
                starts: self.starts.map(|s| s.0),
            };
            for (i, s) in self.skies.iter_mut().enumerate() {
                if self.seen[i] {
                    s.draw(&self.g, self.drift, self.calm, Some(&facts), moved, hour)?;
                    if let Some(items) = s.side.as_mut().and_then(|s| s.items.take()) {
                        ui::show(
                            s.surface.hwnd,
                            View {
                                name: "Quanta".into(),
                                items,
                                scale: s.surface.scale,
                                focus: None,
                            },
                        );
                        // Under a mouse that rests there is another row now.
                        let h = s.surface.hwnd.0 as isize;
                        if turns && self.at == h {
                            let (x, y) = s.surface.mouse();
                            let now = ui::hit(h, x, y).map(|i| (h, i.act));
                            if now != self.hover {
                                self.hover = now;
                                self.side_new = true
                            }
                        }
                    }
                }
            }
            if self.shown && !self.open {
                self.dirty = true
            }
        }
        if self.sliding() || self.slide.0 != self.slide.1 {
            let x = self.place();
            self.strip.slide(x);
            if !self.sliding() {
                self.slide.0 = self.slide.1;
                if !self.shown {
                    self.strip.hide()
                }
            }
        }
        if self.shown && (self.dirty || self.flow.moving || self.spin.is_some()) {
            self.draw_strip()?
        }
        if self.panel.as_ref().is_some_and(|p| {
            p.closing
                .is_some_and(|t| self.still || t.elapsed().as_millis() > p.what.leaves())
        }) {
            self.drop_panel();
            self.follow()
        }
        if self.panel.as_ref().is_some_and(|p| {
            self.panel_dirty
                || self.light.moving
                || p.closing.is_some()
                || p.began.elapsed().as_millis() < 320
                || p.what.moving()
        }) {
            self.draw_panel()?
        }
        self.draw_notch()?;
        self.draw_more()?;
        self.draw_sides()?;
        self.glance()?;
        self.draw_tip()
    }
    fn draw_ring(&mut self) -> Result<()> {
        let Some(r) = &mut self.ring else {
            return Ok(());
        };
        if r.closing
            .is_some_and(|t| self.still || t.elapsed().as_millis() > 110)
        {
            self.ring = None;
            if self.panel.is_none() {
                self.shelf.tidy()
            }
        } else if r.dirty || r.moving() {
            r.draw(&self.shelf, sky::light())?
        }
        Ok(())
    }
    fn draw_tip(&mut self) -> Result<()> {
        let Some((text, y, t)) = self
            .tip
            .now
            .clone()
            .filter(|_| self.shown && self.panel.is_none())
        else {
            if self.tip.shown {
                self.tip.s.hide();
                self.tip.shown = false
            }
            return Ok(());
        };
        if self.tip.shown && t.elapsed().as_millis() > 130 {
            return Ok(());
        }
        let a = if self.still {
            1.0
        } else {
            ease([0.05, 0.7, 0.1, 1.0], t.elapsed().as_secs_f32() / 0.11)
        };
        let k = self.scale;
        self.tip.s.draw(false, |g| {
            let w = (g.width(&text, 13.0, 400) + 26.0).min(470.0);
            let r = Rect::new(5.0 - 5.0 * (1.0 - a), 8.0, w, 34.0);
            g.pill(r, 10.0, (0x1A1D1E, a));
            g.text(
                &text,
                Rect::new(r.x + 13.0, 8.0, w - 26.0, 34.0),
                13.0,
                400,
                Align::Left,
                (INK, a),
            )
        })?;
        self.tip.s.show(
            self.screen.left + (69.0 * k) as i32,
            self.screen.top + ((y - 25.0) * k) as i32,
        );
        self.tip.shown = true;
        Ok(())
    }
    fn draw_strip(&mut self) -> Result<()> {
        let marks = self.marks();
        self.dirty = false;
        self.flow.moving = false;
        let id = self.strip.hwnd.0 as isize;
        let mine = |x: &Option<(isize, Act)>| x.as_ref().filter(|x| x.0 == id).map(|x| x.1.clone());
        let (h, scroll, over) = (self.h, self.scroll, self.over_scroll());
        let mut items = vec![];
        let spin = self.spin.map_or(0.0, |t| {
            ease([0.2, 0.0, 0.0, 1.0], t.elapsed().as_secs_f32() / 0.62)
        });
        if self.spin.is_some_and(|t| t.elapsed().as_millis() > 620) {
            self.spin = None
        }
        let (lang, lang_name) = sys::language_name(sys::language(self.front));
        let battery = sys::battery();
        let sys = &self.sys;
        let air = self.before.is_some() && sys.wifi != Some(true) && !sys.wired;
        let open_folders = matches!(
            self.panel,
            Some(Panel {
                what: What::Folders(_),
                closing: None,
                ..
            })
        );
        let open_quick = matches!(
            self.panel,
            Some(Panel {
                what: What::Quick(_),
                closing: None,
                ..
            })
        );
        let tray_open = matches!(
            self.panel,
            Some(Panel {
                what: What::Tray(_),
                closing: None,
                ..
            })
        );
        let quick = [
            Some(if air {
                "Airplane mode".into()
            } else {
                match (&sys.net, sys.wifi) {
                    _ if sys.wired => "Ethernet".into(),
                    (Some(n), _) => format!("Wi-Fi {n}"),
                    (_, Some(true)) => "Wi-Fi not connected".into(),
                    _ => "Wi-Fi off".into(),
                }
            }),
            self.vol.map(|v| {
                if v > 0 {
                    format!("sound {v}%")
                } else {
                    "sound off".into()
                }
            }),
            battery.map(|b| format!("battery {}%", b.0)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
        let (hour, min, _) = sky::clock();
        let (dust, drift, apps, front, load, vol, mic) = (
            &self.dust,
            self.drift,
            &self.apps,
            self.front,
            &self.load,
            self.vol,
            self.mic_off,
        );
        let prompter = matches!(&self.prompter, Some(p) if p.closing.is_none());
        let [ears, eyes] = &self.sys.using;
        let (heard, seen) = (!ears.is_empty(), !eyes.is_empty());
        let mut mic_says = match mic {
            Some(true) => "Microphone muted",
            Some(false) => "Microphone on",
            None => "No microphone",
        }
        .to_string();
        for (who, what) in [(ears, "microphone"), (eyes, "camera")] {
            if !who.is_empty() {
                let use_ = if who.len() > 1 { "use" } else { "uses" };
                mic_says += &format!(", {} {use_} the {what}", who.join(" and "))
            }
        }
        let (walk, air_now) = (self.walk.clone(), self.now.map(|n| n.0));
        let (held, lit_by, calls) = (self.held(), self.lit().cloned(), self.more.calls.clone());
        let (focus, calm, waits) = {
            let m = self.mail.look();
            (
                m.left(),
                m.quiet == Some(true),
                m.list.iter().any(|n| n.at > self.mail_seen),
            )
        };
        let flow = &mut self.flow;
        let (hover, down) = (mine(&self.hover), mine(&self.down));
        self.strip.draw(false, |g| {
            let bg = 0x08090A; let mut p = Page { g, flow, hover, down, items: vec![], clip: None }; g.fill(Rect::new(0.0, 0.0, STRIP, h), (bg, 1.0)); if let Some(d) = dust { d.draw(g, drift, 1.0) } let row = |y: f32, h: f32| Rect::new(0.0, y, STRIP - 1.0, h);
            p.item(Act::Start, row(7.0, 48.0), "Start", Kind::Button); let (s, c) = (spin * std::f32::consts::TAU).sin_cos(); let k = 1.5 * p.pressed(&Act::Start);
            g.with(windows_numerics::Matrix3x2 { M11: c * k, M12: s * k, M21: -s * k, M22: c * k, M31: 32.0, M32: 31.0 }, || { g.icon("M12.02 17.43A7.7 7.7 0 1 1 17.43 12.02A3.85 3.85 0 0 0 16.2 11.36A5.33 5.33 0 1 0 11.36 16.2A3.85 3.85 0 0 0 12.02 17.43Z", 0.0, 0.0, 20.0, 0.0, (INK, 1.0), true); g.dot(5.03, 5.03, 2.67, (GREEN, 1.0)) });
            let c = (mix(REST, WHITE, p.item(Act::Folders, row(55.0, 44.0), "Folders", Kind::Button).max(open_folders as u8 as f32)), 1.0); let k = 1.2 * p.pressed(&Act::Folders);
            g.at(k, 32.0 - 10.0 * k, 77.0 - 10.0 * k, || { g.frame(Rect::new(2.1, 2.1, 15.8, 15.8), 4.9, 1.4, c); for (x, y) in [(6.1, 6.1), (10.9, 6.1), (6.1, 10.9), (10.9, 10.9)] { g.pill(Rect::new(x, y, 3.0, 3.0), 0.9, c) } });
            g.fill(Rect::new(18.0, 105.0, 28.0, 1.0), (WHITE, 0.14));
            let list = Rect::new(0.0, TOP, STRIP - 1.0, h - TOP - FOOT); p.clip = Some(list); unsafe { g.dc.PushAxisAlignedClip(&list.d2d(), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
            for (i, a) in apps.list.iter().enumerate() {
                let mine = held.as_ref().filter(|h| h.0 == a.key);
                // The others make room for the one in your hand.
                let place = p.flow.at(format!("row{}", a.key), i as f32 * CELL, 160.0);
                let top = mine.map_or(TOP + place - scroll, |h| h.1 - CELL / 2.0);
                let r = row(top, CELL);
                if r.y + CELL < list.y || r.y > list.y + list.h {
                    continue;
                }
                let act = Act::App(a.key.clone());
                let k = p.pressed(&act) * if mine.is_some() { 1.12 } else { 1.0 };
                let says = if a.wins.len() > 1 { format!("{}, {} windows", a.name, a.wins.len()) } else { a.name.clone() };
                let call = a.wins.iter().find_map(|w| calls.get(&(w.0 as isize)));
                let says = if call.is_some() { format!("{says}, wants you") } else { says };
                let lit = p.item(act, r, &says, Kind::Button);
                let lit = if call.is_some() || mine.is_some() || lit_by.as_ref() == Some(&a.key) { 1.0 } else { lit };
                let (x, y) = (32.0, r.y + CELL / 2.0);
                let tall = p.flow.at(format!("tall{}", a.key), if a.wins.contains(&front) || call.is_some() { 16.0 } else { 4.0 }, 180.0);
                let own = start::own(&a.key);
                let on = p.flow.at(format!("dot{}", a.key), (!a.wins.is_empty() || own && prompter) as u8 as f32, 140.0);
                g.pill(Rect::new(6.0, y - tall / 2.0, 4.0, tall), 2.0, (GREEN, on * call.map_or(1.0, more::blink)));
                let b = Rect::new(x - 13.5 * k, y - 13.5 * k, 27.0 * k, 27.0 * k);
                if own {
                    start::own_icon(g, &a.key, x, y, 24.0 * k, mix(REST, WHITE, lit), mix(REST, GREEN, lit))
                } else if let Some(c) = &a.pics {
                    if lit < 1.0 {
                        g.picture(&c.grey, b, 0.86 * (1.0 - lit))
                    }
                    if lit > 0.0 {
                        g.picture(&c.full, b, lit)
                    }
                } else {
                    g.pill(b, 7.0, (WHITE, 0.12));
                    let first = a.name.chars().take(1).collect::<String>().to_uppercase();
                    g.text(&first, b, 14.0, 500, Align::Center, (mix(REST, WHITE, lit), 1.0))
                }
                more::draw_mark(g, &marks[i], b, bg)
            }
            for (on, y, a, b) in [(scroll > 2.0, list.y, 1.0, 0.0), (scroll < over - 2.0, list.y + list.h - 26.0, 0.0, 1.0)] { if on { if let Some(k) = g.linear((0.0, y), (0.0, y + 26.0), &[(0.0, bg, a), (1.0, bg, b)]) { unsafe { g.dc.FillRectangle(&row(y, 26.0).d2d(), &k) } } } }
            unsafe { g.dc.PopAxisAlignedClip() }; p.clip = None; let mut y = h - FOOT + 4.0; g.fill(Rect::new(18.0, y, 28.0, 1.0), (WHITE, 0.14)); y += 5.0;
            let c = p.item(Act::Tray, row(y, 30.0), "Small icons", Kind::Button); let t = ease([0.2, 0.0, 0.0, 1.0], p.flow.at("tray".into(), tray_open as u8 as f32, 180.0)); let (s, k) = (t * std::f32::consts::PI).sin_cos();
            g.with(windows_numerics::Matrix3x2 { M11: k, M12: s, M21: -s, M22: k, M31: 32.0, M32: y + 15.0 }, || g.icon("M7.6 4.8L12.8 10l-5.2 5.2", 0.0, 0.0, 18.0, 1.7, (mix(REST, WHITE, c), 1.0), false)); y += 30.0;
            let off = mic == Some(true); let c = (mix(REST, WHITE, p.item(Act::Mic, row(y, 38.0), &mic_says, Kind::Button)), if mic.is_some() { 1.0 } else { 0.4 }); let m = 22.0 * p.pressed(&Act::Mic); let (mx, c1) = (if seen { 21.0 } else { 32.0 }, c.0);
            g.icon("M10 2.6a2.6 2.6 0 0 1 2.6 2.6v3.8a2.6 2.6 0 0 1-5.2 0V5.2A2.6 2.6 0 0 1 10 2.6zM4.7 9.4a5.3 5.3 0 0 0 10.6 0M10 14.7v2.7", mx, y + 19.0, m, 1.5, c, false); if off { g.icon("M3.4 3.4l13.2 13.2", mx, y + 19.0, m, 4.4, (bg, 1.0), false); g.icon("M3.4 3.4l13.2 13.2", mx, y + 19.0, m, 1.5, (WHITE, 1.0), false) } if heard { g.dot(mx + 8.5, y + 11.0, 2.7, (GREEN, 1.0)) } if seen { g.icon("M5 5.6h5.2a2.4 2.4 0 0 1 2.4 2.4v4a2.4 2.4 0 0 1-2.4 2.4H5A2.4 2.4 0 0 1 2.6 12V8A2.4 2.4 0 0 1 5 5.6zM12.6 8.8l4.6-2.4v7.2l-4.6-2.4", 44.0, y + 19.0, m, 1.5, (c1, 1.0), false); g.dot(54.0, y + 11.0, 2.7, (GREEN, 1.0)) } y += 38.0;
            p.item(Act::Load, row(y, 44.0), &format!("CPU {:.0}%, memory {:.0}%", load.cpu * 100.0, load.mem * 100.0), Kind::Button); for (r, v, c, k) in [(14.5, load.cpu, INK, "cpu"), (9.0, load.mem, 0x8D9492, "mem")] { g.ring(32.0, y + 22.0, r, 2.4, (WHITE, 0.16)); let v = p.flow.at(k.into(), v, 700.0); g.arc(32.0, y + 22.0, r, v, 2.4, (c, 1.0)) } y += 44.0;
            let c = mix(REST, WHITE, p.item(Act::Quick, row(y, 80.0), &quick, Kind::Button).max(open_quick as u8 as f32)); if air { g.icon(PLANE, 32.0, y + 13.0, 21.0, 1.5, (c, 1.0), false) } else if sys.wired { g.icon(CABLE, 32.0, y + 13.0, 21.0, 1.5, (c, 1.0), false) } else { g.icon(WAVE, 32.0, y + 13.0, 21.0, 1.5, (c, if sys.net.is_some() { 1.0 } else { 0.4 }), false); if sys.wifi != Some(true) && sys.net.is_none() { g.icon("M4 4l12 12", 32.0, y + 13.0, 21.0, 1.5, (c, 1.0), false) } }
            g.icon(horn(vol.unwrap_or(0)), 32.0, y + 40.0, 21.0, 1.5, (c, 1.0), false); if let Some(b) = battery { quick::battery(g, 32.0, y + 67.0, 21.0, b.0, (c, 1.0)) } y += 80.0;
            let c = mix(REST, WHITE, p.item(Act::Language, row(y, 32.0), &lang_name, Kind::Button)); g.text(&lang, row(y, 32.0), 13.0, 500, Align::Center, (c, 1.0)); y += 32.0;
            let time = format!("{hour:02}:{min:02}"); let day = air_now.map_or_else(today, |n| format!("{}, {}", today(), n.words())); p.item(Act::Time, row(y, 56.0), &day, Kind::Button);
            // The small line above the time: focus time first, then the weather. Do not disturb puts its moon there.
            let small = match (focus, air_now) {
                (Some((_, min)), _) => format!("{min} min"),
                (_, Some(n)) => format!("{}°", n.warm),
                _ => String::new(),
            };
            let sign = focus.is_some() || calm || air_now.is_some();
            let clock = if sign { row(y + 25.0, 24.0) } else { row(y, 56.0) };
            if sign {
                let gap = if small.is_empty() { 14.0 } else { 18.0 };
                let w = if small.is_empty() { 0.0 } else { g.width(&small, 12.0, 400) };
                let x = 32.0 - (gap + w) / 2.0;
                if let Some((part, _)) = focus {
                    g.ring(x + 7.0, y + 16.0, 5.0, 1.8, (WHITE, 0.2));
                    g.arc(x + 7.0, y + 16.0, 5.0, part, 1.8, (GREEN, 1.0))
                } else {
                    let d = if calm { crate::time::MOON } else { air_now.map_or("", |n| n.icon()) };
                    g.icon(d, x + 7.0, y + 16.0, 14.0, 1.8, (SOFT, 1.0), false)
                }
                g.text(&small, Rect::new(x + gap, y + 7.0, w + 4.0, 18.0), 12.0, 400, Align::Left, (SOFT, 1.0))
            }
            g.text(&time, clock, 15.0, 500, Align::Center, (INK, 1.0));
            if waits { g.dot(clock.x + 56.0, clock.y + clock.h / 2.0 - 6.0, 2.5, (GREEN, 1.0)) }
            let l = p.item(Act::Bare, row(h - 11.0, 11.0), "Free desktop", Kind::Button);
            g.pill(Rect::new(18.0 - 4.0 * l, h - 6.0, 28.0 + 8.0 * l, 2.0), 1.0, (mix(0x565C5A, WHITE, l), 1.0));
            if let Some(i) = p.items.iter().find(|i| Some(&i.act) == walk.as_ref()) { g.frame(Rect::new(11.0, i.r.y + 1.0, 42.0, i.r.h - 2.0), 11.0, 2.0, (INK, 1.0)) } g.fill(Rect::new(STRIP - 1.0, 0.0, 1.0, h), (WHITE, 0.1)); items = p.items;
        })?;
        ui::show(
            self.strip.hwnd,
            View {
                name: "Taskbar".into(),
                items,
                scale: self.scale,
                focus: self.walk.clone(),
            },
        );
        Ok(())
    }
    fn draw_panel(&mut self) -> Result<()> {
        self.panel_dirty = false;
        self.light.moving = false;
        let facts = Self::facts(
            &self.sys,
            self.vol,
            self.night,
            self.before.is_some(),
            &self.set,
            self.auto,
            self.wall,
        );
        let song = self.song();
        let own = self.more.load.borrow().as_ref().and_then(|l| l.row());
        let runs = self.notch.runs;
        let most = self.h - 24.0;
        let Some(p) = &mut self.panel else {
            return Ok(());
        };
        let sees = crate::notch::Sees {
            runs,
            what: if let What::Clips(b) = &p.what { b.what } else { 0 },
            drawer: &self.drawer,
            fast: own.as_ref().map_or(0, |o| o.fast) + self.drawer.fast,
            line: if let What::Clips(b) = &p.what { !b.link_line.is_empty() } else { false },
            own,
            voices: &self.sys.voices,
            vol: self.vol,
            dues: &self.dues.all,
            icons: &self.shelf,
        };
        let id = p.s.hwnd.0 as isize;
        let mine = |x: &Option<(isize, Act)>| x.as_ref().filter(|x| x.0 == id).map(|x| x.1.clone());
        let (hover, down) = (mine(&self.hover), mine(&self.down));
        if let What::Folders(f) = &p.what {
            p.focus = f.sel.clone()
        }
        if let What::Clips(b) = &mut p.what {
            // In a text box the caret says enough.
            p.focus = b.sel.clone().filter(|a| !b.types() && *a != Act::Search);
            let all = p.s.size().0;
            let (w, h) = crate::notch::room(b.page, &sees, (bar::WIDE, bar::TALL));
            let w = w.min(all - 2.0 * EDGE);
            p.r = Rect::new((all - w) / 2.0, 0.0, w, h);
            if p.closing.is_none() {
                b.size.to((w, h), if self.still { 0.0 } else { crate::notch::GROW })
            }
            let most = b.size.most();
            let cut = if b.menu_open() {
                (all, bar::ROOM)
            } else {
                (most.0 + 2.0 * EDGE, most.1 + EDGE)
            };
            if p.cut != cut {
                p.cut = cut;
                let x = |v: f32| (v * self.scale) as i32;
                let (l, r) = (x((all - cut.0) / 2.0), x((all + cut.0) / 2.0));
                unsafe {
                    SetWindowRgn(p.s.hwnd, Some(CreateRectRgn(l, 0, r, x(cut.1))), false)
                };
            }
        }
        if let What::Spot(s) = &p.what {
            p.r.h = s.height(&self.set)
        }
        if let What::Quick(q) = &mut p.what
            && q.side != Side::First
        {
            q.song = song.clone();
            let h = q.height(&facts, most);
            q.scroll(0.0, &facts, most);
            if h != p.r.h || p.r.y == 0.0 {
                p.r.y = self.h - 12.0 - h;
                p.r.h = h;
                let k = self.scale;
                unsafe {
                    SetWindowRgn(
                        p.s.hwnd,
                        Some(CreateRectRgn(0, ((p.r.y - EDGE) * k) as i32, p.s.w, p.s.h)),
                        false,
                    )
                };
            }
        }
        let (r, t, light, focus, still) = (
            p.r,
            p.began.elapsed().as_secs_f32() * 1000.0,
            sky::light(),
            p.focus.clone().filter(|_| p.keys),
            self.still,
        );
        let slides = matches!(p.what, What::Clips(_));
        let sheet = matches!(p.what, What::Sheet(_));
        let gone = p
            .closing
            .filter(|_| !slides)
            .map_or(1.0, |c| 1.0 - (c.elapsed().as_secs_f32() / 0.11).min(1.0));
        let shuts = p.closing.map_or(0.0, |c| (c.elapsed().as_secs_f32() / 0.11).min(1.0));
        // Panels that grow out of their button: the middle of the circle, how wide it gets, and in how many milliseconds.
        let circle = match &p.what {
            What::Quick(q) if q.side == Side::First => None,
            What::Quick(_) => Some((r.h - 126.0, 30.0, 870.0, 240.0)),
            What::Start(_) => Some((19.0, 44.0, 1076.0, 270.0)),
            What::Folders(_) => Some((65.0, 44.0, 856.0, 250.0)),
            What::Tasks(_) => Some((r.h - 188.0, 44.0, 1120.0, 270.0)),
            What::Pointer(_) => Some((r.h * 0.45, 44.0, 1076.0, 270.0)),
            _ => None,
        };
        let kit = Kit {
            shelf: &self.shelf,
            apps: &self.entries,
            pins: &self.pins,
            strip: &self.apps,
        };
        let typing = p.focus == Some(Act::City);
        let grows = match &p.what {
            What::Spot(_) => (r.x, r.y),
            What::Quick(_) => r.mid(),
            _ => (r.x - 10.0, r.y + p.from),
        };
        let set = &self.set;
        let (what, flow, album) = (&mut p.what, &mut self.light, &mut self.album);
        let (clips, watch, look) = (&self.clips, &self.watch, &self.look);
        let (mut items, mut name) = (vec![], String::new());
        let open = if still || slides {
            1.0
        } else {
            ease([0.05, 0.7, 0.1, 1.0], t / 180.0)
        };
        p.s.draw(false, |g| {
            g.fade(gone, || {
                let mut page = Page {
                    g,
                    flow,
                    hover,
                    down,
                    items: vec![],
                    clip: None,
                };
                let mut body = |page: &mut Page| {
                    if !slides {
                        g.panel(r, 20.0, light)
                    }
                    match &mut *what {
                        What::Start(s) => {
                            name = "Start".into();
                            s.paint(page, &kit, r)
                        }
                        What::Folders(f) => {
                            name = "Folders".into();
                            f.paint(page, kit.shelf, r)
                        }
                        What::Quick(q) => {
                            name = match q.side {
                                Side::Main => "Quick settings",
                                Side::Settings => "Settings",
                                Side::First => "Welcome to Quanta",
                            }
                            .into();
                            q.paint(page, &facts, r, typing)
                        }
                        What::Spot(s) => {
                            name = "Desktop".into();
                            s.paint(page, r, set)
                        }
                        What::Clips(b) => {
                            name = "Quanta tools".into();
                            b.paint(page, clips, kit.shelf, r, focus.is_some(), &sees, shuts)
                        }
                        What::Tasks(t) => {
                            name = "Task manager".into();
                            t.paint(page, kit.shelf, r, focus.as_ref(), &watch.look())
                        }
                        What::Pointer(q) => {
                            name = "Pointer".into();
                            q.paint(page, r, look)
                        }
                        What::Sheet(s) => {
                            name = s.name();
                            s.paint(page, r, &kit)
                        }
                        What::Tray(all) => {
                            name = "Small icons".into();
                            g.text(
                                if all.is_empty() {
                                    "No small icons yet"
                                } else {
                                    "Small icons"
                                },
                                Rect::new(r.x + 20.0, r.y + 14.0, r.w - 30.0, 22.0),
                                14.0,
                                500,
                                Align::Left,
                                (INK, 1.0),
                            );
                            let (cols, _) = tray_grid(all.len());
                            for (i, k) in all.iter().enumerate() {
                                let b = Rect::new(
                                    r.x + 14.0 + (i % cols) as f32 * 52.0,
                                    r.y + 47.0 + (i / cols) as f32 * 52.0,
                                    46.0,
                                    46.0,
                                );
                                let act = Act::Small(k.hwnd, k.id);
                                let s = 12.0 * page.pressed(&act);
                                let l = page.item(
                                    act,
                                    b,
                                    if k.tip.is_empty() {
                                        "Program without a name"
                                    } else {
                                        &k.tip
                                    },
                                    Kind::Button,
                                );
                                page.light(b, 12.0, l);
                                let (x, y) = b.mid();
                                if let Some(c) = album.of(g, k) {
                                    let b = Rect::new(x - s, y - s, 2.0 * s, 2.0 * s);
                                    g.picture(&c.grey, b, 0.86 * (1.0 - l));
                                    g.picture(&c.full, b, l)
                                }
                            }
                        }
                        What::Peek { app, wins, .. } => {
                            name = format!("{app} windows");
                            g.text(
                                app,
                                Rect::new(r.x + 18.0, r.y + 14.0, 142.0, 20.0),
                                14.0,
                                500,
                                Align::Left,
                                (INK, 1.0),
                            );
                            for (i, (h, title)) in wins.iter().enumerate() {
                                let b = Rect::new(
                                    r.x + 14.0 + i as f32 * 186.0,
                                    r.y + 44.0,
                                    176.0,
                                    121.0,
                                );
                                let l =
                                    page.item(Act::Window(h.0 as isize), b, title, Kind::Button);
                                // Windows draws the preview above everything, so the X stands over it.
                                let act = Act::CloseIt(h.0 as isize);
                                let x = Rect::new(b.x + 149.0, r.y + 10.0, 28.0, 28.0);
                                let k = page.pressed(&act);
                                let c = page.item(act, x, &format!("Close {title}"), Kind::Button);
                                page.light(x, 9.0, c * 1.6);
                                let (cx, cy) = x.mid();
                                g.icon(
                                    "M5 5l10 10M15 5L5 15",
                                    cx,
                                    cy,
                                    15.0 * k,
                                    1.8,
                                    (mix(REST, WHITE, c), 1.0),
                                    false,
                                );
                                let m = Rect::new(b.x, b.y, 176.0, 98.0);
                                g.pill(m, 10.0, (0x16191A, 1.0));
                                g.frame(m, 10.0, 1.0, (WHITE, 0.14 + 0.46 * l));
                                g.text(
                                    title,
                                    Rect::new(b.x + 4.0, b.y + 105.0, 168.0, 16.0),
                                    12.0,
                                    400,
                                    Align::Left,
                                    (SOFT, 1.0),
                                )
                            }
                            if let Some(s) = &song {
                                more::draw_song(page, s, r)
                            }
                        }
                    }
                    // A text field shows its caret.
                    if let Some(i) = focus.as_ref().and_then(|f| {
                        page.items
                            .iter()
                            .find(|i| i.act == *f && !(sheet && f == &Act::Search))
                    }) {
                        for (o, c) in [(2.0, PANEL), (4.0, INK)] {
                            g.frame(
                                Rect::new(i.r.x - o, i.r.y - o, i.r.w + 2.0 * o, i.r.h + 2.0 * o),
                                11.0 + o,
                                2.0,
                                (c, 1.0),
                            )
                        }
                    }
                };
                if let Some((y, small, more, ms)) = circle {
                    if still || t >= ms {
                        body(&mut page)
                    } else {
                        g.through_circle(
                            r.x - 42.0,
                            r.y + y,
                            small + more * ease([0.3, 0.55, 0.3, 1.0], t / ms),
                            || body(&mut page),
                        )
                    }
                } else if open >= 1.0 {
                    body(&mut page)
                } else {
                    let k = 0.9 + 0.1 * open;
                    let (ox, oy) = grows;
                    g.fade(open, || {
                        g.at(k, ox - ox * k, oy - oy * k, || body(&mut page))
                    })
                }
                items = page.items;
            })
        })?;
        if let What::Peek { wins, thumbs, .. } = &p.what {
            let k = p.s.scale;
            for (i, (t, _)) in thumbs.iter().zip(wins).enumerate() {
                if *t == 0 {
                    continue;
                }
                unsafe {
                    let s = DwmQueryThumbnailSourceSize(*t).unwrap_or(SIZE { cx: 16, cy: 9 });
                    let (bw, bh) = (172.0, 94.0);
                    let f = (bw / s.cx.max(1) as f32).min(bh / s.cy.max(1) as f32);
                    let (w, h) = (s.cx as f32 * f, s.cy as f32 * f);
                    let (x, y) = (
                        r.x + 16.0 + i as f32 * 186.0 + (bw - w) / 2.0,
                        r.y + 46.0 + (bh - h) / 2.0,
                    );
                    let _ = DwmUpdateThumbnailProperties(
                        *t,
                        &DWM_THUMBNAIL_PROPERTIES {
                            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                            rcDestination: RECT {
                                left: (x * k) as i32,
                                top: (y * k) as i32,
                                right: ((x + w) * k) as i32,
                                bottom: ((y + h) * k) as i32,
                            },
                            opacity: (255.0 * open * gone) as u8,
                            fVisible: TRUE,
                            ..Default::default()
                        },
                    );
                }
            }
        }
        let at = p.focus.clone().or_else(|| match &p.what {
            What::Start(s) => s.cur().or(Some(Act::Search)),
            _ => None,
        });
        self.wake_at = match &p.what {
            What::Start(s) => s.wake(),
            What::Folders(f) => f.wake(),
            What::Clips(b) => b.wake(),
            What::Tasks(t) => t.wake(),
            What::Quick(q) if typing => Some(q.towns.blink()),
            What::Spot(s) => s.blink(),
            What::Sheet(s) => s.wake(),
            _ => None,
        };
        let was = ui::view(id).and_then(|v| v.focus);
        ui::show(
            p.s.hwnd,
            View {
                name,
                items,
                scale: p.s.scale,
                focus: at.clone(),
            },
        );
        if let Some(a) = at.filter(|a| was.as_ref() != Some(a) && (circle.is_some() || slides)) {
            crate::access::focused(p.s.hwnd, &a)
        }
        Ok(())
    }
}
impl What {
    fn moving(&self) -> bool {
        match self {
            What::Start(s) => s.moving(),
            What::Folders(f) => f.moving(),
            What::Clips(b) => b.moving(),
            What::Tasks(t) => t.moving(),
            What::Pointer(p) => p.moving(),
            What::Sheet(s) => s.moving(),
            _ => false,
        }
    }
    /// How long it takes to go, in milliseconds.
    fn leaves(&self) -> u128 {
        if matches!(self, What::Clips(_)) {
            170
        } else {
            110
        }
    }
}
impl Ghost {
    fn offset(&self) -> (i32, i32) {
        let f = |v: f32| ((v + ROUND) * self.s.scale) as i32;
        (f(self.hold.0), f(self.hold.1))
    }
}
/// The teleprompter hangs above the screen and slides down from there. False: without movement.
fn slide_down(
    still: bool,
    began: Instant,
    closing: Option<Instant>,
    high: f32,
    f: impl Fn(f32),
) -> bool {
    if still {
        return false;
    }
    let ms = |t: Instant| t.elapsed().as_secs_f32() * 1000.0;
    let down = ease([0.05, 0.7, 0.1, 1.0], ms(began) / 260.0);
    let up = closing.map_or(0.0, |t| ease([0.3, 0.0, 1.0, 1.0], ms(t) / 170.0));
    f(-(high + EDGE) * (1.0 - down * (1.0 - up)));
    true
}
impl Prompt {
    fn moving(&self) -> bool {
        self.closing.is_some() || self.began.elapsed().as_millis() < 290 || self.p.moving()
    }
    /// The box in its window: always around the same middle, with room for its shadow.
    fn r(&self) -> Rect {
        let (w, (most, h)) = (self.p.wide(), prompt::ROOM);
        Rect::new(EDGE + (most - w) / 2.0, EDGE, w, h)
    }
    fn px(&self, v: f32) -> i32 {
        (v * self.s.scale).round() as i32
    }
    /// The place on the screen of a place in the window.
    fn out(&self, x: f32, y: f32) -> (i32, i32) {
        let ((mid, top), _) = self.at;
        (mid - self.s.w / 2 + self.px(x), top + self.px(y - EDGE))
    }
    fn stand(&self, to: (i32, i32), pull: f32) -> ((i32, i32), bool) {
        let size = (self.px(self.p.wide()), self.px(self.p.room()));
        stand(screen_at(to), to, size, self.px(pull))
    }
    /// You move it. `home`: right under the webcam, where it also goes back to when the screen changes.
    fn carry(&mut self, to: (i32, i32), home: (i32, i32), pull: f32) {
        let at = self.stand(to, pull).0;
        self.p.place = (at != home).then_some(at);
        self.dirty = true
    }
    /// Puts the window where the box belongs, now that it has this size.
    fn place(&mut self, home: (i32, i32)) {
        let (r, at) = (self.r(), self.stand(self.p.place.unwrap_or(home), 0.0));
        let cut = RECT {
            left: self.px(r.x - EDGE),
            // What hangs from the top must not show on a screen above it.
            top: if at.1 { self.px(EDGE) } else { 0 },
            right: self.px(r.x + r.w + EDGE),
            bottom: self.px(self.p.room() + 2.0 * EDGE),
        };
        if cut != self.cut {
            self.cut = cut;
            let part = unsafe { CreateRectRgn(cut.left, cut.top, cut.right, cut.bottom) };
            unsafe { SetWindowRgn(self.s.hwnd, Some(part), false) };
        }
        if at != self.at {
            self.at = at;
            let (x, y) = self.out(0.0, 0.0);
            self.s.show(x, y)
        }
    }
}
fn home(screen: &RECT) -> (i32, i32) {
    ((screen.left + screen.right) / 2, screen.top)
}
/// The screen at this place, or the nearest one.
fn screen_at((x, y): (i32, i32)) -> RECT {
    let mut i = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(m, &mut i);
    }
    i.rcMonitor
}
/// Where a box of this size goes when you want the middle of its top edge at `to`, and whether it hangs from the top there. It never leaves the screen. The top and the middle of the screen pull it in from `pull`.
fn stand(m: RECT, to: (i32, i32), (w, h): (i32, i32), pull: i32) -> ((i32, i32), bool) {
    let mid = (m.left + m.right) / 2;
    let x = if (to.0 - mid).abs() <= pull {
        mid
    } else {
        to.0
    };
    let left = m.left + w / 2;
    let x = x.min(m.right - w / 2).max(left);
    let y = to.1.min(m.bottom - h).max(m.top);
    let hangs = y - m.top <= pull;
    ((x, if hangs { m.top } else { y }), hangs)
}
/// How many small icons stand beside each other, and in how many rows.
fn tray_grid(n: usize) -> (usize, usize) {
    (n.clamp(1, 6), n.div_ceil(6))
}
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub fn today() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let d = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    format!(
        "{}, {} {}",
        d[t.wDayOfWeek as usize % 7],
        t.wDay,
        MONTHS[(t.wMonth as usize + 11) % 12]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(l: i32, t: i32, x: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: x,
            bottom: b,
        }
    }
    #[test]
    fn a_place_on_the_screen() {
        let m = r(1920, 0, 3840, 1080);
        let at = |x, y, pull| stand(m, (x, y), (550, 210), pull);
        // Near the top and near the middle it goes to both. Without a pull it stays where you put it.
        assert_eq!(at(2890, 20, 22), ((2880, 0), true));
        assert_eq!(at(2890, 20, 0), ((2890, 20), false));
        // It never leaves the screen, also when it is bigger than the screen.
        assert_eq!(at(0, -50, 0), ((2195, 0), true));
        assert_eq!(at(9999, 9999, 0), ((3565, 870), false));
        assert_eq!(stand(m, (2500, 500), (2000, 1200), 0), ((2920, 0), true));
        assert_eq!(home(&m), (2880, 0))
    }
    #[test]
    fn a_film_or_only_a_big_window() {
        let s = r(0, 0, 1920, 1080);
        let (plain, titled) = (WS_POPUP.0, WS_OVERLAPPEDWINDOW.0);
        assert!(fills(&s, &s, plain));
        assert!(fills(&r(-1, -1, 1921, 1081), &s, plain));
        // Some store apps keep their title bar in the style while a film fills the screen.
        assert!(fills(&s, &s, titled));
        // Pulled over the edges by hand, like the Claude window here.
        assert!(!fills(&r(-1, 0, 1926, 1082), &s, titled));
        assert!(!fills(&s, &s, titled | WS_MAXIMIZE.0));
        assert!(!fills(&r(0, 0, 1920, 1040), &s, plain));
    }
    #[test]
    fn seeing_the_stars() {
        let s = r(0, 0, 1920, 1080);
        assert!(!covered(&s, &[]));
        assert!(covered(&s, &[r(0, 0, 1920, 1080)]));
        assert!(covered(&s, &[r(0, 0, 960, 1080), r(960, 0, 1920, 1080)]));
        assert!(!covered(&s, &[r(0, 0, 960, 1080), r(1100, 0, 1920, 1080)]));
        assert!(!meets(&s, &r(1920, 0, 3840, 1080)));
    }
    #[test]
    fn grid() {
        assert_eq!(
            [0, 1, 6, 7, 13].map(tray_grid),
            [(1, 0), (1, 1), (6, 1), (6, 2), (6, 3)]
        )
    }
}
