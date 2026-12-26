//! Several desktops. Windows says which there are; what its own keys can't do goes through a door that Windows does not promise to keep.
use std::{ffi::c_void, thread};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Registry::*},
        UI::Shell::{Common::IObjectArray, *},
    },
    core::*,
};

const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops";
#[derive(Clone, PartialEq, Debug)]
pub struct Space {
    pub id: GUID,
    pub name: String,
    pub here: bool,
}
fn bytes(key: &str, name: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Vec<u8> {
    let (mut b, mut n) = (vec![0u8; 4096], 4096u32);
    let to = Some(b.as_mut_ptr().cast());
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            name,
            kind,
            None,
            to,
            Some(&mut n),
        )
    };
    b.truncate(if r == ERROR_SUCCESS { n as usize } else { 0 });
    b
}
fn ids(b: &[u8]) -> Vec<GUID> {
    let one = |c: &[u8]| {
        let n = |i: usize| u16::from_le_bytes([c[i], c[i + 1]]);
        let d = u32::from_le_bytes(c[..4].try_into().unwrap());
        GUID::from_values(d, n(4), n(6), c[8..16].try_into().unwrap())
    };
    b.chunks_exact(16).map(one).collect()
}
/// Your desktops, in order. With only one, Windows may not write it down.
pub fn list() -> Vec<Space> {
    let all = ids(&bytes(KEY, w!("VirtualDesktopIDs"), RRF_RT_REG_BINARY));
    let now = ids(&bytes(KEY, w!("CurrentVirtualDesktop"), RRF_RT_REG_BINARY));
    let name = |i: usize, id: &GUID| {
        let b = bytes(
            &format!("{KEY}\\Desktops\\{{{id:?}}}"),
            w!("Name"),
            RRF_RT_REG_SZ,
        );
        let u: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = crate::apps::wide(&u);
        if s.is_empty() {
            format!("Desktop {}", i + 1)
        } else {
            s
        }
    };
    let mut v: Vec<Space> = (all.iter().enumerate())
        .map(|(i, id)| Space {
            id: *id,
            name: name(i, id),
            here: now.first() == Some(id),
        })
        .collect();
    if v.is_empty() {
        v.push(Space {
            id: GUID::zeroed(),
            name: "Desktop 1".into(),
            here: true,
        })
    }
    if !v.iter().any(|s| s.here) {
        v[0].here = true
    }
    v
}
/// On which desktop a window is.
pub fn of(all: &[HWND]) -> Vec<GUID> {
    let m = unsafe {
        CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL)
    };
    let one = |h: &HWND| unsafe { m.as_ref().ok()?.GetWindowDesktopId(*h).ok() };
    all.iter().map(|h| one(h).unwrap_or_default()).collect()
}

#[interface("3F07F4BE-B107-441A-AF0F-39D82529072C")]
unsafe trait IDesk: IUnknown {
    fn shows(&self, view: *mut c_void, out: *mut u32) -> HRESULT;
    fn id(&self, out: *mut GUID) -> HRESULT;
}
#[interface("53F5CA0B-158F-4124-900C-057158060B27")]
unsafe trait IDesks: IUnknown {
    fn count(&self, out: *mut u32) -> HRESULT;
    fn bring(&self, view: *mut c_void, desk: *mut c_void) -> HRESULT;
    fn may_bring(&self, view: *mut c_void, out: *mut u32) -> HRESULT;
    fn current(&self, out: *mut Option<IDesk>) -> HRESULT;
    fn all(&self, out: *mut Option<IObjectArray>) -> HRESULT;
    fn beside(&self, desk: *mut c_void, way: i32, out: *mut Option<IDesk>) -> HRESULT;
    fn go(&self, desk: *mut c_void) -> HRESULT;
    fn go_with(&self, desk: *mut c_void) -> HRESULT;
    fn make(&self, out: *mut Option<IDesk>) -> HRESULT;
    fn shift(&self, desk: *mut c_void, to: i32) -> HRESULT;
    fn remove(&self, desk: *mut c_void, instead: *mut c_void) -> HRESULT;
}
#[interface("1841C6D7-4F9D-42C0-AF41-8747538F10E5")]
unsafe trait IViews: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn of(&self, h: HWND, out: *mut Option<IUnknown>) -> HRESULT;
}
fn service<T: Interface>(id: u128) -> Result<T> {
    unsafe {
        let shell = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
        let s: IServiceProvider = CoCreateInstance(&shell, None, CLSCTX_LOCAL_SERVER)?;
        s.QueryService::<T>(&GUID::from_u128(id))
    }
}
fn desks() -> Result<IDesks> {
    service(0xC5E0CDCA_7B6E_41B2_9FC4_D93975CC467B)
}
fn find(d: &IDesks, id: &GUID) -> Result<IDesk> {
    unsafe {
        let mut a = None;
        d.all(&mut a).ok()?;
        let a = a.ok_or_else(Error::empty)?;
        for i in 0..a.GetCount()? {
            let (k, mut g) = (a.GetAt::<IDesk>(i)?, GUID::zeroed());
            if k.id(&mut g).is_ok() && g == *id {
                return Ok(k);
            }
        }
    }
    Err(Error::empty())
}
pub enum Way {
    Go(GUID),
    Make,
    Remove(GUID),
    Bring(isize, GUID),
}
fn walk(w: &Way) -> Result<()> {
    unsafe {
        let d = desks()?;
        match w {
            Way::Go(id) => d.go(find(&d, id)?.as_raw()).ok(),
            Way::Make => d.make(&mut None).ok(),
            Way::Remove(id) => {
                let all = list();
                let at = all.iter().position(|s| s.id == *id).unwrap_or(0);
                // Its windows go to the one before it, as in Windows.
                let to = all
                    .get(if at == 0 { 1 } else { at - 1 })
                    .ok_or_else(Error::empty)?;
                d.remove(find(&d, id)?.as_raw(), find(&d, &to.id)?.as_raw())
                    .ok()
            }
            Way::Bring(h, id) => {
                let mut v = None;
                service::<IViews>(IViews::IID.to_u128())?
                    .of(HWND(*h as *mut _), &mut v)
                    .ok()?;
                let v = v.ok_or_else(Error::empty)?;
                d.bring(v.as_raw(), find(&d, id)?.as_raw()).ok()
            }
        }
    }
}
/// `tell` hears when it is done. If the door is gone after an update of Windows, Windows' own keys do what they can.
pub fn go(w: Way, tell: isize, message: u32) {
    use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::PostMessageW};
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if walk(&w).is_err() {
            match &w {
                Way::Make => crate::sys::press(&[VK_LWIN, VK_LCONTROL, VK_D]),
                Way::Go(id) => {
                    let all = list();
                    let at = |f: &dyn Fn(&Space) -> bool| all.iter().position(f).unwrap_or(0);
                    let (now, to) = (at(&|s| s.here), at(&|s| s.id == *id));
                    let k = if to > now { VK_RIGHT } else { VK_LEFT };
                    for _ in 0..now.abs_diff(to) {
                        crate::sys::press(&[VK_LWIN, VK_LCONTROL, k]);
                        thread::sleep(std::time::Duration::from_millis(120))
                    }
                }
                _ => {}
            }
        }
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_ids() {
        let b: Vec<u8> = (1..=20).collect();
        assert_eq!(
            ids(&b),
            [GUID::from_u128(0x04030201_0605_0807_090a_0b0c0d0e0f10)]
        );
        let v = list();
        assert!(!v.is_empty() && v.iter().filter(|s| s.here).count() == 1);
        assert!(v.iter().all(|s| !s.name.is_empty()))
    }
}
