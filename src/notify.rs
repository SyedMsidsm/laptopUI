//! What waits in Windows' list of notifications, do not disturb, and focus time. All on a thread of its own.
use crate::bits;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard, mpsc::*},
    thread,
    time::{Duration, Instant},
};
use windows::{
    UI::Notifications::{Management::*, *},
    Win32::{
        self,
        Foundation::*,
        System::{Com::*, Registry::*},
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::*,
};

#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub id: u32,
    pub app: String,
    /// What Windows calls the app.
    pub key: String,
    pub title: String,
    pub text: String,
    /// In steps of 100 nanoseconds, as Windows counts.
    pub at: i64,
}
#[derive(Default, Clone)]
pub struct State {
    /// You switched all notifications off in Windows.
    pub off: bool,
    /// Windows lets Quanta read them.
    pub may: bool,
    pub list: Vec<New>,
    /// Do not disturb. None: Windows does not say.
    pub quiet: Option<bool>,
    /// Focus time: when it ends, and how long it is.
    pub focus: Option<(Instant, Duration)>,
    /// They came just now, for the small cards.
    pub fresh: Vec<New>,
}
impl State {
    /// How much of the focus time is left, 0 to 1, and the minutes.
    pub fn left(&self) -> Option<(f32, u64)> {
        let (end, all) = self.focus?;
        let left = end.saturating_duration_since(Instant::now());
        Some((
            left.as_secs_f32() / all.as_secs_f32(),
            left.as_secs().div_ceil(60),
        ))
    }
}
pub enum Ask {
    /// The panel is open, or not.
    Near(bool),
    Remove(u32),
    Clear,
    Quiet(bool),
    /// Minutes. 0: stop.
    Focus(u64),
    /// Quanta shows its own small cards, or not.
    Cards(bool),
}
pub struct Mail {
    ask: Sender<Ask>,
    state: Arc<Mutex<State>>,
}
impl Mail {
    pub fn new(tell: isize, message: u32, cards: bool) -> Mail {
        let (ask, asked) = channel();
        let state = Arc::new(Mutex::new(State::default()));
        let mine = state.clone();
        thread::spawn(move || work(asked, mine, tell, message, cards));
        Mail { ask, state }
    }
    pub fn ask(&self, a: Ask) {
        let _ = self.ask.send(a);
    }
    pub fn look(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn share(&self) -> Arc<Mutex<State>> {
        self.state.clone()
    }
}

/// Windows has no official way to switch do not disturb. This is what its own button uses.
#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuiet: IUnknown {
    fn get(&self, profile: *mut PWSTR) -> HRESULT;
    fn set(&self, profile: PCWSTR) -> HRESULT;
}
const LOUD: &str = "Microsoft.QuietHoursProfile.Unrestricted";
const CALM: &str = "Microsoft.QuietHoursProfile.PriorityOnly";
fn door() -> Result<IQuiet> {
    let id = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
    unsafe { CoCreateInstance(&id, None, CLSCTX_LOCAL_SERVER) }
}
fn quiet() -> Option<bool> {
    profile().map(|p| p != LOUD)
}
fn profile() -> Option<String> {
    unsafe {
        let mut p = PWSTR::null();
        door().ok()?.get(&mut p).ok().ok()?;
        let s = p.to_string().ok()?;
        CoTaskMemFree(Some(p.0.cast()));
        Some(s)
    }
}
fn set_quiet(on: bool) -> bool {
    let p = HSTRING::from(if on { CALM } else { LOUD });
    door().is_ok_and(|d| unsafe { d.set(PCWSTR(p.as_ptr())) }.is_ok())
}
/// Quanta changed do not disturb, and this is how it was before: for a focus time, or for its own cards.
const NOTE: &str = "quiet.txt";
fn note() -> std::path::PathBuf {
    crate::safety::mine().join(NOTE)
}
/// When Quanta ends, do not disturb is as you left it.
pub fn restore() {
    if let Some(old) = bits::load(NOTE) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        // "Alarms only" is never Quanta's doing: you chose it meanwhile, so it stays. Later, when Windows is not ready.
        let back = match profile() {
            Some(p) if p != CALM => true,
            Some(_) => set_quiet(old.trim() == "on"),
            None => false,
        };
        if back {
            let _ = std::fs::remove_file(note());
        }
    }
}
fn switched_off() -> bool {
    let (mut v, mut n) = (1u32, 4u32);
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\PushNotifications"),
            w!("ToastEnabled"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut v).cast()),
            Some(&mut n),
        );
    }
    v == 0
}
fn read(l: &UserNotificationListener) -> Result<Vec<New>> {
    let all = l.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    let mut v = vec![];
    for n in all {
        let one = || -> Result<New> {
            let (info, b) = (
                n.AppInfo()?,
                n.Notification()?
                    .Visual()?
                    .GetBinding(&KnownNotificationBindings::ToastGeneric()?)?,
            );
            let mut t = b
                .GetTextElements()?
                .into_iter()
                .filter_map(|t| t.Text().ok());
            let title = t.next().unwrap_or_default().to_string();
            Ok(New {
                id: n.Id()?,
                app: info.DisplayInfo()?.DisplayName()?.to_string(),
                key: info.AppUserModelId()?.to_string(),
                title,
                text: t.map(|t| t.to_string()).collect::<Vec<_>>().join("\n"),
                at: n.CreationTime()?.UniversalTime,
            })
        };
        // An app that was just removed: the others still count.
        v.extend(one())
    }
    Ok(v)
}
/// Tests bring their own: a file with a line for each, id, app, key, title, text and minutes ago.
fn made() -> Option<Vec<New>> {
    let t = std::fs::read_to_string(std::env::var_os("QUANTA_MAIL")?).ok()?;
    let f = unsafe { Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let now = (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64;
    let one = |l: &str| match l.split('\t').collect::<Vec<_>>()[..] {
        [id, app, key, title, text, ago] => Some(New {
            id: id.parse().ok()?,
            app: app.into(),
            key: key.into(),
            title: title.into(),
            text: text.into(),
            at: now - now % 600_000_000 - ago.trim().parse::<i64>().ok()? * 600_000_000,
        }),
        _ => None,
    };
    Some(t.lines().filter_map(one).collect())
}
/// Sorted by app, the app with the newest one first.
pub fn sort(v: &mut [New]) {
    let newest = |k: &str, v: &[New]| v.iter().filter(|n| n.key == k).map(|n| n.at).max();
    let all = v.to_vec();
    v.sort_by_key(|n| {
        (
            std::cmp::Reverse(newest(&n.key, &all)),
            n.key.clone(),
            -n.at,
        )
    })
}
fn work(asked: Receiver<Ask>, state: Arc<Mutex<State>>, tell: isize, message: u32, cards: bool) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let post = || {
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
    };
    let lock = || state.lock().unwrap_or_else(|e| e.into_inner());
    let l = UserNotificationListener::Current().ok();
    let may = l.as_ref().is_some_and(|l| {
        let ok = |s| s == UserNotificationListenerAccessStatus::Allowed;
        l.GetAccessStatus().is_ok_and(ok)
            || l.RequestAccessAsync().and_then(|a| a.join()).is_ok_and(ok)
    });
    // In a test Windows' own switch stays as it is.
    let test = std::env::var_os("QUANTA_QUIET").is_some();
    let may = may || test && made().is_some();
    // It ended without cleaning up the last time.
    restore();
    let (mut near, mut cards) = (false, cards);
    // What you want. With Quanta's own cards, Windows itself is quiet all the time.
    let mut want = quiet();
    let mut told = want;
    let mut seen: Option<HashSet<u32>> = None;
    let mut ended = false;
    loop {
        let off = switched_off() && !(test && made().is_some());
        let focus = lock().focus;
        if focus.is_some_and(|f| f.0 <= Instant::now()) {
            lock().focus = None;
            ended = true
        }
        let focus = lock().focus.is_some();
        // What Windows should have now, and whether that is only Quanta's doing.
        let own = cards && may && !off;
        if let Some(w) = want.filter(|_| !test) {
            let to = w || focus || own;
            if to != w && bits::load(NOTE).is_none() {
                let _ = bits::save(NOTE, if w { "on" } else { "off" });
            }
            if told != Some(to) && set_quiet(to) {
                told = Some(to);
                if to == w {
                    let _ = std::fs::remove_file(note());
                }
            }
        }
        let now = match &l {
            _ if test && made().is_some() => made(),
            Some(l) if may => read(l).ok(),
            _ => Some(vec![]),
        };
        // Windows did not answer: what was there still counts, or all of it would look new the next time.
        let answered = now.is_some();
        let mut list = now.unwrap_or_else(|| lock().list.clone());
        sort(&mut list);
        let ids: HashSet<u32> = list.iter().map(|n| n.id).collect();
        let mut fresh: Vec<New> = match &seen {
            Some(s) if own && want != Some(true) && !focus => list
                .iter()
                .filter(|n| !s.contains(&n.id))
                .cloned()
                .collect(),
            _ => vec![],
        };
        if answered {
            seen = Some(ids)
        }
        if std::mem::take(&mut ended) {
            fresh.push(New {
                id: 0,
                app: "Quanta".into(),
                key: String::new(),
                title: "Your focus time is over.".into(),
                text: "Take a short break.".into(),
                at: 0,
            })
        }
        let mut s = lock();
        let same = s.list == list && s.quiet == want && s.off == off && s.may == may;
        s.off = off;
        s.may = may;
        s.quiet = want;
        s.list = list;
        let new = !fresh.is_empty();
        s.fresh.extend(fresh);
        let end = s
            .focus
            .map(|f| f.0.saturating_duration_since(Instant::now()));
        drop(s);
        if !same || new {
            post()
        }
        // The list answers in a few milliseconds. Switched off, there is nothing new to see.
        let mut wait = Duration::from_secs(if near {
            1
        } else if off || !may {
            60
        } else {
            4
        });
        if let Some(e) = end {
            wait = wait.min(e + Duration::from_millis(20))
        }
        match asked.recv_timeout(wait) {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(_) => {}
            Ok(a) => match a {
                Ask::Near(on) => {
                    near = on;
                    // You may have switched it in Windows meanwhile.
                    if on && !focus && !own {
                        want = quiet().or(want);
                        told = want
                    }
                }
                Ask::Cards(on) => cards = on,
                Ask::Remove(id) => {
                    let _ = l.as_ref().map(|l| l.RemoveNotification(id));
                }
                Ask::Clear => {
                    let _ = l.as_ref().map(UserNotificationListener::ClearNotifications);
                }
                Ask::Quiet(on) => want = want.map(|_| on),
                Ask::Focus(min) => {
                    let d = Duration::from_secs(min * 60);
                    lock().focus = (min > 0).then(|| (Instant::now() + d, d));
                    post()
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn by_app() {
        let n = |id, key: &str, at| New {
            id,
            app: String::new(),
            key: key.into(),
            title: String::new(),
            text: String::new(),
            at,
        };
        let mut v = vec![n(1, "a", 10), n(2, "b", 30), n(3, "a", 40), n(4, "b", 35)];
        sort(&mut v);
        assert_eq!(v.iter().map(|n| n.id).collect::<Vec<_>>(), [3, 1, 4, 2]);
    }
}
