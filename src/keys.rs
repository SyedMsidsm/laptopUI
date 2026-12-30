//! The keys Quanta answers instead of Windows: the Windows key alone, Alt+Tab, the ones in `wanted`, Ctrl+Shift+Esc, and Esc while a panel is open. Everything else passes untouched.
//! This has its own thread, so slow drawing can never hold up the keyboard. When Quanta ends, Windows drops it by itself.
use crate::safety::pid;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering::SeqCst};
use windows::Win32::{
    Foundation::*,
    System::Threading::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub const START: usize = 1;
pub const ESCAPE: usize = 2;
/// Win+V.
pub const CLIP: usize = 3;
/// Ctrl+Shift+Esc.
pub const TASKS: usize = 4;
/// Win+T, as on the Windows taskbar.
pub const WALK: usize = 5;
/// Alt+Tab and what you do in it.
pub const NEXT: usize = 6;
pub const PREV: usize = 7;
pub const WEST: usize = 8;
pub const EAST: usize = 9;
pub const UP: usize = 10;
pub const DOWN: usize = 11;
/// You let go of Alt, or pressed Enter.
pub const GO: usize = 12;
pub const DROP: usize = 13;
pub const SHUT: usize = 14;
/// Win+Tab.
pub const VIEW: usize = 16;
pub const RUN: usize = 17;
pub const EMOJI: usize = 18;
pub const SHOT: usize = 19;
pub const EXPERT: usize = 20;
pub const SNAP: usize = 21;
pub const TIME: usize = 22;
pub const QUICK: usize = 23;
pub const LOUD: usize = 24;
pub const LESS: usize = 25;
pub const MUTE: usize = 26;
pub const SCREENS: usize = 27;
/// The window "Quanta voice" changed something.
pub const TUNED: usize = 29;
/// Win+Q goes down: Quanta listens. And it goes up again.
pub const TALK: usize = 15;
pub const HUSH: usize = 28;
/// Win+1 to 9 and 0, and the same with Shift.
pub const NUMBER: usize = 30;
pub const AGAIN: usize = 40;
/// Not a key: the screen got brighter or darker. This number and how bright, 0 to 100.
pub const BRIGHT: usize = 1000;
/// Our own key presses carry this, so they are let through.
const MARK: usize = 0x5155_414E;
/// A key no keyboard has. It tells Windows that the Windows key was not pressed alone.
const DUMMY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

static TELL: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicIsize = AtomicIsize::new(0);
/// True while a panel is open.
pub static PANEL: AtomicBool = AtomicBool::new(false);
/// While you carry something into another program. Esc turns it off, and that stops the drag.
pub static CARRY: AtomicBool = AtomicBool::new(false);
/// The letter you hold with the Windows key to talk.
pub static LETTER: AtomicU8 = AtomicU8::new(b'Q');
static ALONE: AtomicBool = AtomicBool::new(false);
static EATEN: AtomicBool = AtomicBool::new(false);
/// Keys that went down here. Windows must not hear them go up either.
static TAKEN: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// A film or a game fills the screen: then the new keys stay with Windows.
pub static FULL: AtomicBool = AtomicBool::new(false);
/// Alt+Tab. 0: closed, 1: open while you hold Alt, 2: stays open, after Ctrl+Alt+Tab.
pub static FLIP: AtomicU8 = AtomicU8::new(0);

fn input(k: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut f = KEYBD_EVENT_FLAGS(0);
    if up {
        f |= KEYEVENTF_KEYUP
    }
    if matches!(k, VK_LWIN | VK_RWIN) {
        f |= KEYEVENTF_EXTENDEDKEY
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: k,
                wScan: unsafe { MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_VSC) } as u16,
                dwFlags: f,
                time: 0,
                dwExtraInfo: MARK,
            },
        },
    }
}
fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) < 0 }
}
fn tell(what: usize) {
    let _ = unsafe {
        PostMessageW(
            Some(HWND(TELL.load(SeqCst) as *mut _)),
            MESSAGE.load(SeqCst) as u32,
            WPARAM(what),
            LPARAM(0),
        )
    };
}
/// You hold the Windows key now. What Quanta types for you would mean something else.
pub fn held() -> bool {
    down(VK_LWIN) || down(VK_RWIN)
}
/// Windows never sees the keys taken here, so without this it would think that the Windows key or Alt was pressed alone.
pub fn dummy() {
    let both = [input(DUMMY, false), input(DUMMY, true)];
    unsafe { SendInput(&both, size_of::<INPUT>() as i32) };
}
/// What a key means for Quanta, together with the keys that are held.
fn wanted(k: VIRTUAL_KEY) -> Option<usize> {
    let win = down(VK_LWIN) || down(VK_RWIN);
    let more = [VK_CONTROL, VK_MENU].into_iter().any(down);
    meant(k, win, down(VK_SHIFT), more, FULL.load(SeqCst))
}
fn meant(k: VIRTUAL_KEY, win: bool, shift: bool, more: bool, full: bool) -> Option<usize> {
    if more {
        return None;
    }
    Some(match (win, shift, k) {
        (true, false, VK_V) => CLIP,
        (true, false, VK_T) => WALK,
        _ if full => return None,
        (_, _, VK_VOLUME_UP) => LOUD,
        (_, _, VK_VOLUME_DOWN) => LESS,
        (_, _, VK_VOLUME_MUTE) => MUTE,
        (true, true, VK_S) | (false, false, VK_SNAPSHOT) => SHOT,
        (true, _, VIRTUAL_KEY(0x30..=0x39)) => {
            let n = (k.0 as usize - VK_0.0 as usize + 9) % 10;
            n + if shift { AGAIN } else { NUMBER }
        }
        (true, false, VK_TAB) => VIEW,
        (true, false, VK_R) => RUN,
        (true, false, VK_OEM_PERIOD | VK_OEM_1) => EMOJI,
        (true, false, VK_X) => EXPERT,
        (true, false, VK_Z) => SNAP,
        (true, false, VK_N) => TIME,
        (true, false, VK_A) => QUICK,
        (true, false, VK_P) => SCREENS,
        (true, false, VIRTUAL_KEY(c)) if c == LETTER.load(SeqCst) as u16 => TALK,
        _ => return None,
    })
}
/// Can you talk with this letter? Windows or Quanta already uses the others.
pub fn free(c: char) -> bool {
    matches!(c, 'B' | 'C' | 'F' | 'J' | 'O' | 'Q' | 'W' | 'Y')
}
/// Alt+Tab. True: this key belongs to it.
fn flip(k: VIRTUAL_KEY, up: bool) -> bool {
    let mode = FLIP.load(SeqCst);
    if up {
        if mode == 1 && matches!(k, VK_MENU | VK_LMENU | VK_RMENU) {
            FLIP.store(0, SeqCst);
            tell(GO)
        }
        return false;
    }
    let win = down(VK_LWIN) || down(VK_RWIN);
    let open = mode == 0 && k == VK_TAB && down(VK_MENU) && !win && !FULL.load(SeqCst);
    if open {
        FLIP.store(if down(VK_CONTROL) { 2 } else { 1 }, SeqCst)
    } else if mode == 0 || win {
        return false;
    }
    let what = match k {
        VK_TAB if down(VK_SHIFT) => PREV,
        VK_TAB => NEXT,
        VK_LEFT => WEST,
        VK_RIGHT => EAST,
        VK_UP => UP,
        VK_DOWN => DOWN,
        VK_RETURN | VK_SPACE => GO,
        VK_ESCAPE => DROP,
        VK_DELETE => SHUT,
        _ => return false,
    };
    if matches!(what, GO | DROP) {
        FLIP.store(0, SeqCst)
    }
    dummy();
    tell(what);
    true
}
/// True: Windows must not see this key.
fn key(k: VIRTUAL_KEY, up: bool) -> bool {
    if matches!(k, VK_LWIN | VK_RWIN) {
        if !up {
            if !down(VK_LWIN) && !down(VK_RWIN) {
                ALONE.store(true, SeqCst)
            }
            return false;
        }
        if !ALONE.swap(false, SeqCst) {
            return false;
        }
        // The key goes up after the dummy key, so Windows' Start stays closed. If sending fails, the real one passes: it never sticks.
        let all = [input(DUMMY, false), input(DUMMY, true), input(k, true)];
        let sent = unsafe { SendInput(&all, size_of::<INPUT>() as i32) } == 3;
        if sent {
            tell(START)
        }
        return sent;
    }
    if !up {
        ALONE.store(false, SeqCst)
    }
    let taken = &TAKEN[k.0 as usize & 255];
    if up && taken.swap(false, SeqCst) {
        if k.0 == LETTER.load(SeqCst) as u16 {
            tell(HUSH)
        }
        return true;
    }
    if flip(k, up) {
        taken.store(!up, SeqCst);
        return true;
    }
    if !up {
        let what = wanted(k);
        let first = !taken.load(SeqCst);
        if let (Some(w), true) = (what, first || matches!(k, VK_VOLUME_UP | VK_VOLUME_DOWN)) {
            taken.store(true, SeqCst);
            if [VK_LWIN, VK_RWIN].into_iter().any(down) {
                dummy()
            }
            tell(w)
        }
        if taken.load(SeqCst) {
            return true;
        }
    }
    if k != VK_ESCAPE {
        return false;
    }
    if up {
        return EATEN.swap(false, SeqCst);
    }
    if down(VK_CONTROL) && down(VK_SHIFT) && ![VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down) {
        // Held down it comes again and again, but opens only once.
        if !EATEN.swap(true, SeqCst) {
            tell(TASKS)
        }
        return true;
    }
    if CARRY.swap(false, SeqCst) {
        EATEN.store(true, SeqCst);
        // Windows asks again whether to go on only when the mouse moves.
        let mut i = INPUT::default();
        i.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE;
        unsafe { SendInput(&[i], size_of::<INPUT>() as i32) };
        return true;
    }
    // Another program on a laptop may eat Esc before windows see it. While a panel is open, Quanta looks first.
    if PANEL.load(SeqCst) && pid(unsafe { GetForegroundWindow() }) == std::process::id() {
        EATEN.store(true, SeqCst);
        tell(ESCAPE);
        return true;
    }
    false
}
unsafe extern "system" fn hook(code: i32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        let k = &*(b.0 as *const KBDLLHOOKSTRUCT);
        if code == HC_ACTION as i32
            && k.dwExtraInfo != MARK
            && key(VIRTUAL_KEY(k.vkCode as u16), k.flags.contains(LLKHF_UP))
        {
            return LRESULT(1);
        }
        CallNextHookEx(None, code, a, b)
    }
}
/// `window` gets `message` with one of the numbers above.
pub fn catch(window: HWND, message: u32) {
    TELL.store(window.0 as isize, SeqCst);
    MESSAGE.store(message as isize, SeqCst);
    std::thread::spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0).is_err() {
            return;
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_keys_mean() {
        let win = |k, shift| meant(k, true, shift, false, false);
        assert_eq!(win(VK_V, false), Some(CLIP));
        assert_eq!((win(VK_1, false), win(VK_0, false)), (Some(30), Some(39)));
        assert_eq!(win(VK_9, true), Some(48));
        assert_eq!((win(VK_S, true), win(VK_S, false)), (Some(SHOT), None));
        assert_eq!((win(VK_Q, false), win(VK_Q, true)), (Some(TALK), None));
        // Without the Windows key a letter is a letter, and a game keeps its keys.
        assert_eq!(meant(VK_R, false, false, false, false), None);
        assert_eq!(meant(VK_R, true, false, false, true), None);
        assert_eq!(meant(VK_R, true, false, true, false), None);
        assert_eq!(meant(VK_V, true, false, false, true), Some(CLIP));
        assert_eq!(meant(VK_VOLUME_UP, false, false, false, false), Some(LOUD));
    }
}
