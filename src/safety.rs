//! The Windows taskbar: hide it while Quanta runs, and always bring it back.
//! The guard is a second, tiny Quanta. It waits for the desktop to end, however that happens, and then restores.
use std::{
    env, fs,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Registry::*, Threading::*},
        UI::{Accessibility::*, Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

/// The desktop ends with this when the graphics card was reset or the screens changed: the guard starts it again and the taskbar stays hidden.
pub const AGAIN: i32 = 75;
pub const STRIP_CLASS: PCWSTR = w!("QuantaStrip");

pub fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
fn explorer() -> u32 {
    pid(unsafe { GetShellWindow() })
}
/// Where Quanta keeps everything it writes.
pub fn home() -> PathBuf {
    let d = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_else(|| env::temp_dir().into()))
        .join("Quanta");
    let _ = fs::create_dir_all(&d);
    d
}
/// What is yours alone: choices, copies and scripts. Tests put it somewhere else.
pub fn mine() -> PathBuf {
    env::var_os("QUANTA_MINE").map_or_else(home, PathBuf::from)
}
fn saved() -> PathBuf {
    home().join("taskbar.txt")
}

/// Windows' taskbar and the part of it that programs send their downloads and signs to.
pub fn band() -> Option<(HWND, HWND)> {
    let bar = *bars().first()?;
    let child = |h, c| unsafe { FindWindowExW(Some(h), None, c, None) }.ok();
    Some((
        bar,
        child(child(bar, w!("ReBarWindow32"))?, w!("MSTaskSwWClass"))?,
    ))
}
/// Programs ask the taskbar where to send them. None: Windows' own part again.
pub fn lead(to: Option<HWND>) {
    if let Some((bar, own)) = band() {
        let to = to.unwrap_or(own);
        let _ = unsafe { SetPropW(bar, w!("TaskbandHWND"), Some(HANDLE(to.0))) };
    }
}
/// Windows' own taskbars, one per screen. Quanta's stand-in has the same class, so only Explorer's count.
pub fn bars() -> Vec<HWND> {
    // Not EnumWindows: once Start was open, Windows keeps its taskbar in a layer that EnumWindows does not list.
    let ex = explorer();
    let theirs = |h| match ex {
        // While Explorer starts, its taskbar is there before its desktop is.
        0 => crate::apps::program(pid(h))
            .to_lowercase()
            .ends_with("\\explorer.exe"),
        _ => pid(h) == ex,
    };
    let mut out = vec![];
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let (mut last, mut found, mut tries) = (None, vec![], 0);
        loop {
            match unsafe { FindWindowExW(None, last, class, None) } {
                Ok(h) if !h.is_invalid() => {
                    if theirs(h) {
                        found.push(h)
                    }
                    last = Some(h)
                }
                // The window we stood on closed meanwhile: begin again.
                Err(e) if e.code() == ERROR_INVALID_WINDOW_HANDLE.to_hresult() && tries < 20 => {
                    tries += 1;
                    last = None;
                    found.clear()
                }
                _ => break,
            }
        }
        out.extend(found)
    }
    out
}
/// Windows' own desktop and its taskbar are one program. This says that it is gone.
pub fn missing() -> bool {
    unsafe { GetShellWindow() }.is_invalid() && bars().is_empty()
}
/// Starts them again when they are gone, and waits until they are there.
/// Only one Quanta does it at a time: a second start would open a folder window instead.
pub fn bring_shell() {
    let there = || !unsafe { GetShellWindow() }.is_invalid() && !bars().is_empty();
    unsafe {
        // While you sign out they must stay away. And in a test they would belong to the test.
        let no = GetSystemMetrics(SM_SHUTTINGDOWN) != 0 || env::var_os("QUANTA_QUIET").is_some();
        if no || !missing() {
            return;
        }
        let Ok(one) = CreateMutexW(None, false, w!("Local\\QuantaShell")) else {
            return;
        };
        if matches!(
            WaitForSingleObject(one, 20_000),
            WAIT_OBJECT_0 | WAIT_ABANDONED
        ) {
            let exe = PathBuf::from(env::var_os("WINDIR").unwrap_or_default()).join("explorer.exe");
            if missing() && Command::new(exe).spawn().is_ok() {
                let t = Instant::now();
                while !there() && t.elapsed().as_secs() < 15 {
                    sleep(Duration::from_millis(100))
                }
            }
            let _ = ReleaseMutex(one);
        }
        let _ = CloseHandle(one);
    }
}
fn show(on: bool) {
    for h in bars() {
        let _ = unsafe { ShowWindowAsync(h, if on { SW_SHOWNA } else { SW_HIDE }) };
    }
}
pub fn visible() -> bool {
    let b = bars();
    !b.is_empty() && b.iter().all(|h| unsafe { IsWindowVisible(*h) }.as_bool())
}
fn data() -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    }
}
fn state() -> u32 {
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data()) as u32 }
}
fn set_state(s: u32) {
    if state() != s {
        let mut d = data();
        d.hWnd = bars().first().copied().unwrap_or_default();
        d.lParam = LPARAM(s as isize);
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
    }
}

/// Explorer's own note of how you set the taskbar. It writes it late, but reads it when it starts.
fn noted() -> Option<u32> {
    let mut b = [0u8; 64];
    let mut n = b.len() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StuckRects3"),
            w!("Settings"),
            RRF_RT_REG_BINARY,
            None,
            Some(b.as_mut_ptr().cast()),
            Some(&mut n),
        )
    }
    .is_ok()
    .then_some(b[8] as u32 & ABS_AUTOHIDE)
    .filter(|_| n > 8)
}
fn old() -> Option<u32> {
    fs::read_to_string(saved()).ok()?.trim().parse().ok()
}
/// Written before anything changes. An old file means the last run never restored, so it stays the truth.
fn save(bar: HWND) -> bool {
    // An Explorer that has only just started may not know yet how you set its taskbar.
    let new = crate::watch::age(pid(bar)).is_some_and(|a| a.as_secs() < 60);
    let now = || new.then(noted).flatten().unwrap_or_else(state);
    old().is_some() || fs::write(saved(), now().to_string()).is_ok()
}
pub fn restore() {
    crate::cursor::restore();
    crate::notify::restore();
    crate::switches::saver_back();
    bring_shell();
    let (f, old) = (saved(), old());
    let back = || visible() && old.is_none_or(|s| state() == s);
    let t = Instant::now();
    loop {
        if let Some(s) = old {
            set_state(s)
        }
        show(true);
        sleep(Duration::from_millis(30));
        if back() || t.elapsed().as_secs() >= 5 {
            break;
        }
    }
    lead(None);
    if back() {
        let _ = fs::remove_file(f);
    }
}

unsafe extern "system" fn shown(
    _: HWINEVENTHOOK,
    _: u32,
    h: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object == 0 && bars().contains(&h) {
        let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
    }
}
/// Hides the taskbar and keeps it hidden. Again after Explorer started anew.
/// False: there is none yet, or Explorer is still busy with it. At sign-in Quanta is there first.
pub fn hide(hook: &mut HWINEVENTHOOK) -> bool {
    let Some(bar) = bars().first().copied() else {
        return false;
    };
    let ready = unsafe {
        if !hook.is_invalid() {
            let _ = UnhookWinEvent(*hook);
        }
        *hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(shown),
            pid(bar),
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        show(false);
        SendMessageTimeoutW(
            bar,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            20,
            None,
        )
        .0 != 0
    };
    // Not saved, for example on a full disk: then only what needs no note to come back.
    if ready && save(bar) {
        set_state(ABS_AUTOHIDE)
    }
    ready
}

fn start(args: &[&str]) -> std::io::Result<Child> {
    Command::new(env::current_exe()?)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
}
fn open(p: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<HANDLE> {
    unsafe { OpenProcess(rights, false, p) }.ok()
}

/// True while the desktop answers. A desktop that hangs is as bad as one that is gone.
fn answers(desktop: u32) -> bool {
    unsafe {
        let mut last = None;
        while let Ok(h) = FindWindowExW(None, last, STRIP_CLASS, None) {
            if h.is_invalid() {
                break;
            }
            if pid(h) == desktop {
                return SendMessageTimeoutW(
                    h,
                    WM_NULL,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_BLOCK,
                    4000,
                    None,
                )
                .0 != 0;
            }
            last = Some(h)
        }
        true
    }
}
/// Waits until the desktop ends, and gives its exit code.
fn attend(desktop: u32) -> i32 {
    unsafe {
        let Some(h) = open(
            desktop,
            PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
        ) else {
            return 1;
        };
        let mut deaf = 0;
        while WaitForSingleObject(h, 5000) == WAIT_TIMEOUT {
            deaf = if answers(desktop) { 0 } else { deaf + 1 };
            if deaf == 3 {
                let _ = TerminateProcess(h, 1);
            }
        }
        let mut code = 1;
        let _ = GetExitCodeProcess(h, &mut code);
        let _ = CloseHandle(h);
        code as i32
    }
}
fn care(mut desktop: u32) {
    let mut short = 0;
    loop {
        let began = Instant::now();
        let code = attend(desktop);
        short = if began.elapsed().as_secs() < 15 {
            short + 1
        } else {
            0
        };
        if code == AGAIN && short < 4 {
            // At sign-in the screens may still be changing.
            sleep(Duration::from_millis(500 * short));
            if let Ok(c) = start(&["desktop", &std::process::id().to_string()]) {
                desktop = c.id();
                continue;
            }
        }
        restore();
        if code != 0 && env::var_os("QUANTA_QUIET").is_none() {
            unsafe {
                MessageBoxW(
                    None,
                    w!(
                        "Quanta stopped by itself. Your Windows taskbar is back.\n\nOpen Quanta again whenever you like."
                    ),
                    w!("Quanta"),
                    MB_OK | MB_ICONINFORMATION,
                )
            };
        }
        return;
    }
}
/// What you start: the guard. It starts the desktop, and stays.
pub fn guard() {
    if running() {
        return;
    }
    match start(&["desktop", &std::process::id().to_string()]) {
        Ok(c) => care(c.id()),
        Err(_) => restore(),
    }
}
/// A new guard for a desktop that lost its first one.
pub fn guard_for(desktop: u32) {
    care(desktop)
}
/// In the desktop: if the guard dies, a new one takes over.
pub fn keep_guarded(guard: u32) {
    std::thread::spawn(move || {
        let mut g = guard;
        loop {
            let t = Instant::now();
            if let Some(h) = open(g, PROCESS_SYNCHRONIZE) {
                unsafe {
                    WaitForSingleObject(h, INFINITE);
                    let _ = CloseHandle(h);
                }
            }
            // One that ends at once must not start hundreds of others.
            if t.elapsed().as_secs() < 1 {
                sleep(Duration::from_secs(1))
            }
            match start(&["guard", &std::process::id().to_string()]) {
                Ok(c) => g = c.id(),
                Err(_) => sleep(Duration::from_secs(1)),
            }
        }
    });
}

/// In the helper: ends it when the desktop ends.
pub fn end_with(desktop: u32) {
    std::thread::spawn(move || {
        if let Some(h) = open(desktop, PROCESS_SYNCHRONIZE) {
            unsafe { WaitForSingleObject(h, INFINITE) };
        }
        std::process::exit(1)
    });
}

const NAME: PCWSTR = w!("Local\\QuantaDesktop");
const OFF: PCWSTR = w!("Local\\QuantaOff");
pub fn running() -> bool {
    unsafe {
        OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, NAME)
            .map(|h| {
                let _ = CloseHandle(h);
            })
            .is_ok()
    }
}
/// The desktop holds the name while it lives, and listens for the off signal. None: another Quanta already runs.
pub fn claim() -> Option<HANDLE> {
    unsafe {
        CreateMutexW(None, true, NAME).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return None;
        }
        CreateEventW(None, false, false, OFF).ok()
    }
}
/// `quanta off`: the same as the off switch, for when you cannot reach it.
pub fn off() {
    crate::skin::unlock();
    crate::skin::unpaint();
    let told = unsafe {
        OpenEventW(EVENT_MODIFY_STATE, false, OFF)
            .map(|h| {
                let _ = SetEvent(h);
                let _ = CloseHandle(h);
            })
            .is_ok()
    };
    let t = Instant::now();
    // It may have to start Windows' own desktop first.
    while told && running() && t.elapsed().as_secs() < 25 {
        sleep(Duration::from_millis(50))
    }
    if !running() {
        restore()
    }
}
