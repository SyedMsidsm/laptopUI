//! The small icons of programs that run in the background. They ask for the first "Shell_TrayWnd" window: that is ours, and we pass everything on to Windows.
use crate::{
    apps::{Pics, both, icon_pixels, wide},
    gfx::Gfx,
    safety::{bars, pid},
};
use std::{cell::RefCell, collections::HashMap};
use windows::{
    Win32::{
        Foundation::*,
        System::DataExchange::COPYDATASTRUCT,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

#[derive(Clone, Default)]
pub struct Icon {
    pub hwnd: u32,
    pub id: u32,
    pub tip: String,
    pub icon: isize,
    call: u32,
    version: u32,
    hidden: bool,
    pub round: u32,
}
/// What a program shows on its button in the taskbar: how far a download is, and a small sign.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Mark {
    /// 0 to 1. Nothing when there is no bar.
    pub done: Option<f32>,
    pub icon: isize,
    pub round: u32,
}
/// The messages behind ITaskbarList3, as Windows' own taskbar gets them.
const DONE: u32 = WM_USER + 64;
const STATE: u32 = WM_USER + 65;
const SIGN: u32 = WM_USER + 79;
fn note(m: &mut Mark, what: u32, v: isize, copy: impl Fn(isize) -> isize, free: impl Fn(isize)) {
    match what {
        DONE => m.done = Some((v as f32 / 65534.0).clamp(0.0, 1.0)),
        // Without a known length the bar stands a third full.
        STATE => {
            m.done = match v {
                0 => None,
                1 => Some(0.33),
                _ => m.done.or(Some(0.0)),
            }
        }
        _ => {
            free(m.icon);
            m.icon = if v == 0 { 0 } else { copy(v) };
            m.round += 1
        }
    }
}
unsafe extern "system" fn band(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        if !(WM_USER..0xC000).contains(&m) {
            return DefWindowProcW(h, m, a, b);
        }
        if matches!(m, DONE | STATE | SIGN) {
            TRAY.with_borrow_mut(|t| {
                let e = t.marks.entry(a.0 as isize).or_default();
                note(
                    e,
                    m,
                    b.0,
                    |i| CopyIcon(HICON(i as *mut _)).map_or(0, |i| i.0 as isize),
                    |i| {
                        if i != 0 {
                            let _ = DestroyIcon(HICON(i as *mut _));
                        }
                    },
                );
                t.changed = true
            })
        }
        let mut r = 0;
        if let Some((_, real)) = crate::safety::band() {
            SendMessageTimeoutW(real, m, a, b, SMTO_ABORTIFHUNG, 1000, Some(&mut r));
        }
        LRESULT(r as isize)
    }
}
/// The marks of an app's windows together: the bar that is furthest behind, and the first sign.
pub fn mark(wins: &[HWND]) -> Mark {
    TRAY.with_borrow(|t| {
        let all = || wins.iter().filter_map(|h| t.marks.get(&(h.0 as isize)));
        let sign = all().find(|m| m.icon != 0).copied().unwrap_or_default();
        Mark {
            done: all().filter_map(|m| m.done).reduce(f32::min),
            ..sign
        }
    })
}
#[derive(Default)]
struct Tray {
    marks: HashMap<isize, Mark>,
    all: Vec<Icon>,
    changed: bool,
}
thread_local! { static TRAY: RefCell<Tray> = RefCell::default(); }
const SIDE: i32 = 32;

/// One message of Shell_NotifyIcon: a mark, the action, then NOTIFYICONDATA with 32-bit handles.
fn learn(d: &[u8], all: &mut Vec<Icon>, copy: impl Fn(u32) -> isize, free: impl Fn(isize)) {
    let n = |o: usize| {
        d.get(o..o + 4)
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    if n(0) != 0x3475_3423 {
        return;
    }
    let (act, hwnd, id, flags) = (
        NOTIFY_ICON_MESSAGE(n(4)),
        n(12),
        n(16),
        NOTIFY_ICON_DATA_FLAGS(n(20)),
    );
    let at = all.iter().position(|i| (i.hwnd, i.id) == (hwnd, id));
    if act == NIM_DELETE {
        if let Some(k) = at {
            free(all.remove(k).icon)
        }
        return;
    }
    if act == NIM_SETVERSION {
        if let Some(k) = at {
            all[k].version = n(808)
        }
        return;
    }
    if act != NIM_ADD && act != NIM_MODIFY {
        return;
    }
    let k = at.unwrap_or_else(|| {
        all.push(Icon {
            hwnd,
            id,
            ..Default::default()
        });
        all.len() - 1
    });
    let i = &mut all[k];
    if flags.contains(NIF_MESSAGE) {
        i.call = n(24)
    }
    if flags.contains(NIF_ICON) {
        let c = copy(n(28));
        if c != 0 {
            free(i.icon);
            i.icon = c;
            i.round += 1
        }
    }
    if flags.contains(NIF_TIP) {
        let u: Vec<u16> = d
            .get(32..288)
            .unwrap_or(&[])
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        i.tip = wide(&u).replace(['\r', '\n'], " ")
    }
    if flags.contains(NIF_STATE) && n(292) & NIS_HIDDEN.0 != 0 {
        i.hidden = n(288) & NIS_HIDDEN.0 != 0
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        if m != WM_COPYDATA {
            return DefWindowProcW(h, m, a, b);
        }
        let c = &*(b.0 as *const COPYDATASTRUCT);
        if c.dwData == 1 && !c.lpData.is_null() {
            let d = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
            TRAY.with_borrow_mut(|t| {
                learn(
                    d,
                    &mut t.all,
                    |i| CopyIcon(HICON(i as usize as *mut _)).map_or(0, |i| i.0 as isize),
                    |i| {
                        if i != 0 {
                            let _ = DestroyIcon(HICON(i as *mut _));
                        }
                    },
                );
                t.changed = true
            })
        }
        // Windows hears everything too: its messages keep working, and its own tray is complete when Quanta is off.
        let mut r = 0;
        if let Some(t) = bars().first() {
            SendMessageTimeoutW(*t, m, a, b, SMTO_ABORTIFHUNG, 2000, Some(&mut r));
        }
        LRESULT(r as isize)
    }
}
/// Stands in for the taskbar's tray and asks every program to show its icon again.
pub fn begin() -> Result<HWND> {
    unsafe {
        let class = w!("Shell_TrayWnd");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            lpszClassName: class,
            ..Default::default()
        });
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?;
        // Programs look for this child to show their downloads and signs.
        let class = w!("QuantaBand");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(band),
            lpszClassName: class,
            ..Default::default()
        });
        if let Ok(b) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            None,
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(h),
            None,
            None,
            None,
        ) {
            let _ = SetPropW(h, w!("TaskbandHWND"), Some(HANDLE(b.0)));
        }
        lead(h);
        first(h);
        let _ = SendNotifyMessageW(
            HWND_BROADCAST,
            RegisterWindowMessageW(w!("TaskbarCreated")),
            WPARAM(0),
            LPARAM(0),
        );
        Ok(h)
    }
}
/// Windows' taskbar can lie above ours, so it has to name our part too.
pub fn lead(h: HWND) {
    let b = HWND(unsafe { GetPropW(h, w!("TaskbandHWND")) }.0);
    if !b.is_invalid() {
        crate::safety::lead(Some(b))
    }
}
pub fn first(h: HWND) {
    let _ = unsafe {
        SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
}
fn window(i: u32) -> HWND {
    HWND(i as i32 as isize as *mut _)
}
fn there(h: HWND) -> bool {
    unsafe { IsWindow(Some(h)) }.as_bool()
}
/// The icons to show. Programs that ended without a word are dropped.
pub fn icons() -> Vec<Icon> {
    TRAY.with_borrow_mut(|t| {
        // `free` gives false, so what it gets goes from the list too.
        let free = |i: isize| {
            if i != 0 {
                let _ = unsafe { DestroyIcon(HICON(i as *mut _)) };
            }
            false
        };
        t.all.retain(|i| there(window(i.hwnd)) || free(i.icon));
        t.marks
            .retain(|h, m| there(HWND(*h as *mut _)) || free(m.icon));
        t.all
            .iter()
            .filter(|i| !i.hidden && i.icon != 0)
            .cloned()
            .collect()
    })
}
pub fn changed() -> bool {
    TRAY.with_borrow_mut(|t| std::mem::take(&mut t.changed))
}
/// Passes a click on. The program may come to the front for it, or its menu would not close again.
pub fn click(i: &Icon, right: bool, x: i32, y: i32) {
    unsafe {
        let h = window(i.hwnd);
        let _ = AllowSetForegroundWindow(pid(h));
        let at = ((y as u16 as u32) << 16 | x as u16 as u32) as usize;
        let send = |m: u32| {
            let (a, b) = if i.version >= 4 {
                (at, (i.id << 16 | m) as isize)
            } else {
                (i.id as usize, m as isize)
            };
            let _ = SendNotifyMessageW(h, i.call, WPARAM(a), LPARAM(b));
        };
        if right {
            send(WM_RBUTTONDOWN);
            send(WM_RBUTTONUP);
            if i.version >= 3 {
                send(WM_CONTEXTMENU)
            }
        } else {
            send(WM_LBUTTONDOWN);
            send(WM_LBUTTONUP);
            if i.version >= 3 {
                send(NIN_SELECT)
            }
        }
    }
}
/// Pictures for the icons, drawn again only when a program changed its icon.
#[derive(Default)]
pub struct Album(HashMap<(u32, u32), (u32, Option<Pics>)>);
impl Album {
    /// The small sign of a program's button.
    pub fn sign(&mut self, g: &Gfx, h: isize, m: &Mark) -> Option<&Pics> {
        let i = Icon {
            hwnd: h as u32,
            id: u32::MAX,
            icon: m.icon,
            round: m.round,
            ..Default::default()
        };
        self.of(g, &i)
    }
    pub fn of(&mut self, g: &Gfx, i: &Icon) -> Option<&Pics> {
        if !self.0.contains_key(&(i.hwnd, i.id)) {
            self.0.retain(|k, _| there(window(k.0)))
        }
        let e = self.0.entry((i.hwnd, i.id)).or_insert((0, None));
        if e.0 != i.round {
            *e = (
                i.round,
                icon_pixels(HICON(i.icon as *mut _), SIDE)
                    .and_then(|p| both(g, &p, SIDE as u32, SIDE as u32)),
            )
        }
        e.1.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn say(act: u32, flags: u32) -> Vec<u8> {
        let mut d = vec![0u8; 960];
        let mut put = |o: usize, v: u32| d[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x3475_3423);
        put(4, act);
        put(12, 7);
        put(16, 1);
        put(20, flags);
        put(24, 0x500);
        put(28, 99);
        put(808, 4);
        d[32] = b'A';
        d
    }
    #[test]
    fn download() {
        let mut m = Mark::default();
        let mut go = |what, v| {
            note(&mut m, what, v, |i| i + 1, |_| ());
            (m.done.map(|d| (d * 100.0) as i32), m.icon)
        };
        assert_eq!(go(STATE, 2), (Some(0), 0));
        assert_eq!(go(DONE, 32767), (Some(50), 0));
        assert_eq!(go(STATE, 8), (Some(50), 0));
        assert_eq!(go(SIGN, 7), (Some(50), 8));
        assert_eq!((go(STATE, 0), go(SIGN, 0)), ((None, 8), (None, 0)));
    }
    #[test]
    fn icon_life() {
        let mut all = vec![];
        let mut go = |d: &[u8]| {
            learn(d, &mut all, |i| i as isize, |_| ());
            all.clone()
        };
        let a = go(&say(0, 7));
        assert_eq!(
            (a.len(), a[0].call, a[0].icon, a[0].tip.as_str()),
            (1, 0x500, 99, "A")
        );
        assert_eq!(go(&say(4, 0))[0].version, 4);
        assert_eq!(go(&say(1, 2)).len(), 1);
        assert!(go(&say(2, 0)).is_empty());
        assert!(go(&[1, 2, 3]).is_empty());
    }
}
