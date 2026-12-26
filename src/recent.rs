//! The files you opened last, from Windows' own list. "Clear" only hides them here: Windows' list stays as it is.
use crate::{apps::wide, bits};
use std::{
    path::Path,
    sync::mpsc::{Receiver, channel},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::PostMessageW},
    },
    core::*,
};

pub const SHOWN: usize = 4;
/// What was opened before this moment stays hidden.
const FILE: &str = "recent.txt";
pub fn clear() -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    bits::save(FILE, &now.as_secs().to_string()).is_ok()
}
fn target(link: &Path) -> Option<String> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(link), STGM_READ)
            .ok()?;
        let mut b = [0u16; 1024];
        l.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
        Some(wide(&b))
    }
}
fn list() -> Vec<(String, String)> {
    let since = bits::load(FILE)
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0);
    let since = UNIX_EPOCH + Duration::from_secs(since);
    let dir = Path::new(&std::env::var_os("APPDATA").unwrap_or_default())
        .join("Microsoft\\Windows\\Recent");
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "lnk"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|e| e.0 > since)
        .collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out: Vec<(String, String)> = vec![];
    for (_, l) in all.into_iter().take(60) {
        // A network that does not answer would hold everything up.
        let Some(f) = target(&l).filter(|f| !f.starts_with("\\\\") && Path::new(f).is_file())
        else {
            continue;
        };
        if !out.iter().any(|o| o.0.eq_ignore_ascii_case(&f)) {
            let name = bits::file_name(&f);
            out.push((f, name))
        }
        if out.len() == SHOWN {
            break;
        }
    }
    out
}
pub fn ask(tell: isize, message: u32) -> Receiver<Vec<(String, String)>> {
    let (to, r) = channel();
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if to.send(list()).is_ok() {
            let _ = PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0));
        }
    });
    r
}
