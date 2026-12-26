//! The deeper pages of the task manager: what starts with Windows, single processes, and services.
use crate::{
    apps,
    bits::Text,
    find::{self, Query},
    gfx::*,
    sheet::{Sheet, Want},
    start::Kit,
    ui::*,
    watch::{self, Proc},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::*,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Registry::*, Services::*, Threading::*},
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::SW_HIDE},
    },
    core::*,
};

pub const NAMES: [&str; 3] = ["Start-up apps", "Processes", "Services"];
const ROW: u8 = 1;
const YES: u8 = 2;
const NO: u8 = 3;
const WIDE: f32 = 600.0;
const TOP: f32 = 118.0;

// ---- What starts with Windows
#[derive(Clone, PartialEq, Debug)]
enum Place {
    /// For you alone or for all people, and the list where Windows keeps whether it may start.
    List(bool, &'static str),
    /// An app from the store, by its key.
    Store(String),
}
#[derive(Clone, PartialEq, Debug)]
struct App {
    place: Place,
    /// Its name in that list.
    key: String,
    name: String,
    /// The program, for its picture.
    file: String,
    on: bool,
    /// Your workplace or Windows decided it.
    fixed: bool,
}
const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN32: &str = "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const MAY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";
const STORE: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";
fn root(all: bool) -> HKEY {
    if all {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    }
}
pub struct Key(HKEY);
impl Key {
    pub fn open(root: HKEY, path: &str) -> Option<Key> {
        let mut h = HKEY::default();
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut h) }
            .is_ok()
            .then_some(Key(h))
    }
    pub fn values(&self) -> Vec<(String, Vec<u8>)> {
        let mut v = vec![];
        for i in 0.. {
            let (mut name, mut n) = (vec![0u16; 16384], 16384);
            let (mut b, mut size) = (vec![0u8; 8192], 8192);
            let r = unsafe {
                RegEnumValueW(
                    self.0,
                    i,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut n,
                    None,
                    None,
                    Some(b.as_mut_ptr()),
                    Some(&mut size),
                )
            };
            if r == ERROR_MORE_DATA {
                continue;
            }
            if r.is_err() {
                break;
            }
            b.truncate(size as usize);
            v.push((String::from_utf16_lossy(&name[..n as usize]), b))
        }
        v
    }
    pub fn keys(&self) -> Vec<String> {
        let mut v = vec![];
        for i in 0.. {
            let (mut name, mut n) = ([0u16; 256], 256);
            if unsafe {
                RegEnumKeyExW(
                    self.0,
                    i,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut n,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .is_err()
            {
                break;
            }
            v.push(String::from_utf16_lossy(&name[..n as usize]))
        }
        v
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}
fn words(b: &[u8]) -> String {
    apps::wide(
        &b.chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect::<Vec<_>>(),
    )
}
/// Windows writes an odd first number when it may not start. Nothing written: it may.
fn may(b: Option<&Vec<u8>>) -> bool {
    b.and_then(|b| b.first()).is_none_or(|b| b & 1 == 0)
}
fn starts() -> Vec<App> {
    let list = |all: bool, name: &str| -> HashMap<String, Vec<u8>> {
        Key::open(root(all), &format!("{MAY}\\{name}"))
            .map_or(HashMap::new(), |k| k.values().into_iter().collect())
    };
    let mut v = vec![];
    for (all, path, name) in [
        (false, RUN, "Run"),
        (true, RUN, "Run"),
        (true, RUN32, "Run32"),
    ] {
        let on = list(all, name);
        for (key, b) in Key::open(root(all), path).map_or(vec![], |k| k.values()) {
            let line = words(&b);
            if key.is_empty() || line.trim().is_empty() {
                continue;
            }
            let there = |f: &str| Path::new(f).is_absolute() && Path::new(f).is_file();
            let file = crate::run::cut(&crate::run::full(&line), there).0;
            let said = apps::describe(&file);
            let name_ = if said.is_empty() { key.clone() } else { said };
            v.push(App {
                place: Place::List(all, name),
                on: may(on.get(&key)),
                name: name_,
                key,
                file,
                fixed: false,
            })
        }
    }
    for (all, id) in [(false, &FOLDERID_Startup), (true, &FOLDERID_CommonStartup)] {
        let on = list(all, "StartupFolder");
        let dir = unsafe {
            SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_or(PathBuf::new(), |p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0.cast()));
                s.into()
            })
        };
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let key = f.file_name().to_string_lossy().into_owned();
            if key.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let file = f.path().to_string_lossy().into_owned();
            v.push(App {
                place: Place::List(all, "StartupFolder"),
                on: may(on.get(&key)),
                name: apps::shown_name(&file),
                key,
                file,
                fixed: false,
            })
        }
    }
    for app in Key::open(HKEY_CURRENT_USER, STORE).map_or(vec![], |k| k.keys()) {
        let path = format!("{STORE}\\{app}");
        for task in Key::open(HKEY_CURRENT_USER, &path).map_or(vec![], |k| k.keys()) {
            let path = format!("{path}\\{task}");
            let all = Key::open(HKEY_CURRENT_USER, &path).map_or(vec![], |k| k.values());
            let Some(s) = all
                .iter()
                .find(|x| x.0 == "State")
                .and_then(|x| x.1.first())
            else {
                continue;
            };
            v.push(App {
                place: Place::Store(path),
                key: app.clone(),
                name: String::new(),
                file: String::new(),
                on: matches!(s, 2 | 4),
                fixed: *s > 2,
            })
        }
    }
    v
}
/// 12 numbers: on or off, and since when it is off.
fn mark(on: bool) -> [u8; 12] {
    let mut b = [0; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
        b[4..8].copy_from_slice(&t.dwLowDateTime.to_le_bytes());
        b[8..].copy_from_slice(&t.dwHighDateTime.to_le_bytes())
    }
    b
}
/// A name inside quotes on a command line. None: it could mean something else there.
fn quoted(s: &str) -> Option<String> {
    (!s.contains(['"', '\0', '\n']) && !s.ends_with('\\') && !s.is_empty())
        .then(|| format!("\"{s}\""))
}
/// Windows asks you first. Nothing happens when you say no.
fn as_admin(tool: &str, args: String) {
    let file = format!(
        "{}\\System32\\{tool}",
        std::env::var("SystemRoot").unwrap_or("C:\\Windows".into())
    );
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let (file, args) = (HSTRING::from(file), HSTRING::from(args));
        let _ = ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        });
    });
}
/// None: it is done. Or what to tell you.
fn switch(a: &App, on: bool) -> Option<&'static str> {
    const NO: &str = "Windows did not let Quanta change this one.";
    let put = |path: &str, name: &str, kind: REG_VALUE_TYPE, b: &[u8]| unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(path),
            &HSTRING::from(name),
            kind.0,
            Some(b.as_ptr().cast()),
            b.len() as u32,
        )
        .is_ok()
    };
    match &a.place {
        _ if a.fixed => Some("This is set by your workplace or by Windows."),
        Place::Store(path) => {
            let state: u32 = if on { 2 } else { 1 };
            let ok = put(path, "State", REG_DWORD, &state.to_le_bytes());
            // Else Windows asks the app again whether it may.
            put(
                path,
                "UserEnabledStartupOnce",
                REG_DWORD,
                &1u32.to_le_bytes(),
            );
            (!ok).then_some(NO)
        }
        Place::List(false, list) => {
            (!put(&format!("{MAY}\\{list}"), &a.key, REG_BINARY, &mark(on))).then_some(NO)
        }
        Place::List(true, list) => {
            let Some(key) = quoted(&a.key) else {
                return Some(NO);
            };
            let hex: String = mark(on).iter().map(|b| format!("{b:02X}")).collect();
            as_admin(
                "reg.exe",
                format!("add \"HKLM\\{MAY}\\{list}\" /v {key} /t REG_BINARY /d {hex} /f"),
            );
            Some("It starts for everyone on this laptop, so Windows asks you first.")
        }
    }
}

// ---- Services
#[derive(Clone, PartialEq, Debug)]
struct Service {
    key: String,
    name: String,
    state: u32,
    stops: bool,
}
fn services() -> Vec<Service> {
    unsafe {
        let Ok(m) = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) else {
            return vec![];
        };
        let (mut b, mut need, mut n) = (vec![0u64; 1 << 15], 0, 0);
        let (mut v, mut next) = (vec![], 0);
        loop {
            // Windows takes no more than 256 KB at once. The rest comes with the next question.
            let bytes = std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<u8>(), b.len() * 8);
            let r = EnumServicesStatusExW(
                m,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(bytes),
                &mut need,
                &mut n,
                Some(&mut next),
                None,
            );
            let more = r
                .as_ref()
                .is_err_and(|e| e.code() == ERROR_MORE_DATA.to_hresult());
            if r.is_err() && !more {
                break;
            }
            for s in std::slice::from_raw_parts(
                b.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                n as usize,
            ) {
                let p = &s.ServiceStatusProcess;
                v.push(Service {
                    key: s.lpServiceName.to_string().unwrap_or_default(),
                    name: s.lpDisplayName.to_string().unwrap_or_default(),
                    state: p.dwCurrentState.0,
                    stops: p.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
                })
            }
            if !more || n == 0 {
                break;
            }
        }
        let _ = CloseServiceHandle(m);
        v.sort_by_key(|s| s.name.to_lowercase());
        v
    }
}

// ---- Processes
#[derive(Clone)]
struct One {
    p: Proc,
    file: String,
    cpu: f32,
}
/// Ends exactly this one, never another that got its number since.
fn end(p: &Proc) -> &'static str {
    unsafe {
        let Ok(h) = OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            p.pid,
        ) else {
            return "Windows did not let Quanta end this one.";
        };
        // When Windows does not say, it is one that must stay.
        let mut critical = TRUE;
        let _ = IsProcessCritical(h, &mut critical);
        let same = watch::birth(h) == p.born;
        let out = if !same {
            "It has already ended."
        } else if critical.as_bool() {
            "Windows would stop without this one, so Quanta leaves it."
        } else if TerminateProcess(h, 1).is_ok() {
            "Ended."
        } else {
            "Windows did not let Quanta end this one."
        };
        let _ = CloseHandle(h);
        out
    }
}

enum Data {
    Starts(Vec<App>),
    Procs(Vec<Proc>, HashMap<u32, String>),
    Services(Vec<Service>),
}
fn read(page: usize, known: Vec<u32>) -> Receiver<Data> {
    let (to, from) = channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _ = to.send(match page {
            0 => Data::Starts(starts()),
            1 => {
                let all = watch::procs();
                let new = all.iter().map(|p| p.pid).filter(|p| !known.contains(p));
                let files = new.map(|p| (p, apps::program(p))).collect();
                Data::Procs(all, files)
            }
            _ => Data::Services(services()),
        });
    });
    from
}
pub struct Deep {
    page: usize,
    text: Text,
    starts: Vec<App>,
    procs: Vec<One>,
    files: HashMap<u32, String>,
    services: Vec<Service>,
    asked: Option<Receiver<Data>>,
    next: Instant,
    read: Instant,
    ready: bool,
    /// The row that asks whether you are sure.
    sure: Option<usize>,
    note: Option<(&'static str, Instant)>,
    /// The numbers of the rows you see, from top to bottom.
    rows: Vec<usize>,
    scroll: f32,
    view: f32,
}
struct Line {
    id: usize,
    name: String,
    sub: String,
    file: String,
    right: [String; 2],
    /// What a press does. Empty: nothing.
    does: &'static str,
    on: Option<bool>,
}
impl Deep {
    pub fn new(page: usize) -> Deep {
        let now = Instant::now();
        Deep {
            page: page.min(2),
            text: Text::empty(60),
            starts: vec![],
            procs: vec![],
            files: HashMap::new(),
            services: vec![],
            asked: Some(read(page, vec![])),
            next: now,
            read: now,
            ready: false,
            sure: None,
            note: None,
            rows: vec![],
            scroll: 0.0,
            view: 400.0,
        }
    }
    fn hear(&mut self) {
        let now = Instant::now();
        if let Some(d) = self.asked.as_ref().and_then(|r| r.try_recv().ok()) {
            self.asked = None;
            self.next = now + Duration::from_millis(2000);
            match d {
                Data::Starts(v) => self.starts = v,
                Data::Services(v) => self.services = v,
                Data::Procs(v, f) => {
                    self.files.retain(|p, _| v.iter().any(|x| x.pid == *p));
                    self.files.extend(f);
                    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
                    // Windows counts in steps of 100 nanoseconds.
                    let all = self.read.elapsed().as_secs_f32().max(0.1) * 1e7 * cores;
                    let old: HashMap<(u32, u64), u64> = self
                        .procs
                        .iter()
                        .map(|o| ((o.p.pid, o.p.born), o.p.cpu))
                        .collect();
                    self.procs = v
                        .into_iter()
                        .filter(|p| p.pid != 0)
                        .map(|p| One {
                            cpu: old
                                .get(&(p.pid, p.born))
                                .map_or(0.0, |c| p.cpu.saturating_sub(*c) as f32 / all * 100.0),
                            file: self.files.get(&p.pid).cloned().unwrap_or_default(),
                            p,
                        })
                        .collect();
                    self.procs.sort_by_key(|o| std::cmp::Reverse(o.p.mem));
                    self.read = now
                }
            }
            self.ready = true
        }
        if self.asked.is_none() && self.next <= now {
            self.asked = Some(read(self.page, self.files.keys().copied().collect()))
        }
        self.note.take_if(|n| n.1 <= now);
    }
    fn lines(&self, kit: &Kit) -> Vec<Line> {
        let q = Query::new(&self.text.s);
        let fits = |a: &str, b: &str| {
            q.len() == 0 || find::score(&find::fold(&format!("{a} {b}")), &q) > 0
        };
        let mut v: Vec<Line> = match self.page {
            0 => (self.starts.iter().enumerate())
                .filter_map(|(id, a)| {
                    let (mut name, mut file, mut sub) =
                        (a.name.clone(), a.file.clone(), String::new());
                    if let Place::Store(_) = a.place {
                        // An app that is not in Start is a part of Windows, or gone.
                        let e = kit.apps.iter().find(|e| e.id.contains(&a.key))?;
                        (name, file) = (e.name.clone(), e.id.clone())
                    }
                    if matches!(a.place, Place::List(true, _)) {
                        sub = "For everyone, Windows asks you first".into()
                    }
                    Some(Line {
                        id,
                        name,
                        sub,
                        file,
                        right: Default::default(),
                        does: if a.fixed { "" } else { "Switch" },
                        on: Some(a.on),
                    })
                })
                .collect(),
            1 => (self.procs.iter())
                .map(|o| {
                    let mb = o.p.mem as f32 / 1048576.0;
                    let mem = if mb < 995.0 {
                        format!("{mb:.0} MB")
                    } else {
                        format!("{:.1} GB", mb / 1024.0)
                    };
                    let cpu = if o.cpu < 0.05 {
                        "0%".into()
                    } else {
                        format!("{:.1}%", o.cpu)
                    };
                    let own = o.p.pid == std::process::id();
                    let sub = if own {
                        "Quanta itself".into()
                    } else {
                        format!("Number {}", o.p.pid)
                    };
                    let does = if o.file.is_empty() || own { "" } else { "End" };
                    Line {
                        id: o.p.pid as usize,
                        name: o.p.name.clone(),
                        sub,
                        file: o.file.clone(),
                        right: [cpu, mem],
                        does,
                        on: None,
                    }
                })
                .collect(),
            _ => (self.services.iter().enumerate())
                .map(|(id, s)| {
                    let (now, does) = match s.state {
                        1 => ("Stopped", "Start"),
                        4 => ("Running", if s.stops { "Stop" } else { "" }),
                        2 => ("Starting", ""),
                        3 => ("Stopping", ""),
                        _ => ("Paused", ""),
                    };
                    Line {
                        id,
                        name: s.name.clone(),
                        sub: s.key.clone(),
                        file: String::new(),
                        right: [String::new(), now.into()],
                        does,
                        on: None,
                    }
                })
                .collect(),
        };
        v.retain(|l| fits(&l.name, &l.sub));
        if self.page == 0 {
            v.sort_by_key(|l| l.name.to_lowercase())
        }
        v
    }
    fn say(&mut self, t: &'static str) {
        self.note = Some((t, Instant::now() + Duration::from_secs(6)));
        // Shows the change soon.
        self.next = Instant::now() + Duration::from_millis(300)
    }
    fn high(&self, id: usize) -> f32 {
        if self.sure == Some(id) { 62.0 } else { 46.0 }
    }
    fn most(&self) -> f32 {
        (self.rows.iter().map(|r| self.high(*r)).sum::<f32>() + 14.0 - self.view).max(0.0)
    }
    /// The main thing of a row.
    fn press_row(&mut self, id: usize) {
        match self.page {
            0 => {
                let Some(a) = self.starts.get_mut(id) else {
                    return;
                };
                let on = !a.on;
                let said = switch(a, on);
                if said.is_none() {
                    a.on = on
                }
                self.say(said.unwrap_or(if on {
                    "It starts with Windows."
                } else {
                    "It does not start with Windows any more."
                }))
            }
            1 => {
                if self.procs.iter().any(|o| {
                    o.p.pid as usize == id && !o.file.is_empty() && o.p.pid != std::process::id()
                }) {
                    self.sure = Some(id)
                }
            }
            _ => match self.services.get(id) {
                Some(s) if s.state == 1 => self.service("start", id),
                Some(s) if s.state == 4 && s.stops => self.sure = Some(id),
                _ => {}
            },
        }
    }
    fn service(&mut self, what: &str, id: usize) {
        if let Some(k) = quoted(&self.services[id].key) {
            as_admin("sc.exe", format!("{what} {k}"));
            self.say("Windows asks you first.")
        }
    }
}
impl Sheet for Deep {
    fn name(&self) -> String {
        NAMES[self.page].into()
    }
    fn place(&self, _: f32, h: f32) -> Rect {
        let t = (h - 24.0).min(760.0);
        Rect::new(74.0, h - 12.0 - t, WIDE, t)
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Search)
    }
    fn wake(&self) -> Option<Instant> {
        let soon = if self.asked.is_some() {
            Instant::now() + Duration::from_millis(60)
        } else {
            self.next
        };
        Some(soon.min(self.text.blink()))
    }
    fn char(&mut self, c: char) {
        self.text.put(&c.to_string());
        self.sure = None;
        self.scroll = 0.0
    }
    fn wheel(&mut self, n: f32) {
        self.scroll = (self.scroll + n).clamp(0.0, self.most())
    }
    fn back(&mut self) -> bool {
        if self.sure.take().is_some() {
            return true;
        }
        let was = !self.text.s.is_empty();
        self.text = Text::empty(60);
        was
    }
    fn press(&mut self, g: &Gfx, hit: Option<&Item>, x: f32, _: f32) {
        if let Some(i) = hit.filter(|i| i.act == Act::Search) {
            self.text.press(g, i.r, 14.0, 400, x)
        }
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        match *a {
            Act::Back => return vec![Want::Gone, Want::Key(crate::keys::TASKS)],
            Act::Do(ROW, id) => {
                self.press_row(id);
                if self.sure == Some(id) {
                    return vec![Want::Focus(Act::Do(NO, id))];
                }
            }
            Act::Do(NO, id) => {
                self.sure = None;
                return vec![Want::Focus(Act::Do(ROW, id))];
            }
            Act::Do(YES, id) if self.sure == Some(id) => {
                self.sure = None;
                if self.page == 2 {
                    self.service("stop", id)
                } else if let Some(o) = self.procs.iter().find(|o| o.p.pid as usize == id) {
                    let t = end(&o.p);
                    self.say(t)
                }
            }
            _ => {}
        }
        vec![]
    }
    fn key(&mut self, k: VIRTUAL_KEY, extra: bool, at: Option<&Act>) -> Option<Vec<Want>> {
        let now = match at {
            Some(Act::Do(ROW, id)) => self.rows.iter().position(|r| r == id),
            _ => None,
        };
        let last = self.rows.len().checked_sub(1);
        let to = match (k, now, last) {
            (VK_UP, Some(0), _) => return Some(vec![Want::Focus(Act::Search)]),
            (VK_UP, Some(i), _) => i - 1,
            (VK_DOWN, i, Some(n)) if i.is_some() || at == Some(&Act::Search) => {
                i.map_or(0, |i| (i + 1).min(n))
            }
            (VK_NEXT, _, Some(n)) => (now.unwrap_or(0) + 10).min(n),
            (VK_PRIOR, Some(i), _) => i.saturating_sub(10),
            (VK_RETURN | VK_SPACE | VK_TAB, ..) if at != Some(&Act::Search) || k == VK_TAB => {
                return None;
            }
            (VK_SPACE | VK_RETURN, ..) => return Some(vec![]),
            _ => {
                let old = self.text.s.clone();
                let mine = self.text.key(k, extra);
                if self.text.s != old {
                    self.scroll = 0.0
                }
                return mine.then(|| vec![Want::Focus(Act::Search)]);
            }
        };
        let y: f32 = self.rows[..to].iter().map(|r| self.high(*r)).sum();
        self.scroll = self
            .scroll
            .clamp((y + 62.0 - self.view).max(0.0), y.max(0.0))
            .min(self.most());
        Some(vec![Want::Focus(Act::Do(ROW, self.rows[to]))])
    }
    fn paint(&mut self, p: &mut Page, r: Rect, kit: &Kit) {
        self.hear();
        let g = p.g;
        let c = p.round_button(
            Act::Back,
            r.x + 16.0,
            r.y + 16.0,
            "Back to the task manager",
        );
        g.icon(
            "M12.4 4.8L7.2 10l5.2 5.2",
            r.x + 36.0,
            r.y + 36.0,
            20.0,
            1.6,
            (c, 1.0),
            false,
        );
        g.text(
            NAMES[self.page],
            Rect::new(r.x + 62.0, r.y, 300.0, 72.0),
            20.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        let lines = self.lines(kit);
        self.rows = lines.iter().map(|l| l.id).collect();
        self.sure.take_if(|s| !lines.iter().any(|l| l.id == *s));
        let said = match &self.note {
            Some(n) => n.0.into(),
            None if !self.ready => "Reading…".into(),
            None => match self.page {
                0 => format!(
                    "{} of {} start",
                    lines.iter().filter(|l| l.on == Some(true)).count(),
                    lines.len()
                ),
                1 => format!("{} run now", lines.len()),
                _ => format!(
                    "{} of {} run",
                    lines.iter().filter(|l| l.right[1] == "Running").count(),
                    lines.len()
                ),
            },
        };
        g.text(
            &said,
            Rect::new(r.x + 190.0, r.y, r.w - 190.0 - 31.0, 72.0),
            13.0,
            400,
            Align::Right,
            (DIM, 1.0),
        );
        let b = Rect::new(r.x + 19.0, r.y + 68.0, r.w - 38.0, 40.0);
        let l = p.item(Act::Search, b, "Search in this list", Kind::Text);
        g.pill(b, 12.0, (0x1B1F20, 1.0));
        g.frame(b, 12.0, 1.0, (WHITE, 0.16 + 0.1 * l));
        let f = Rect::new(b.x + 13.0, b.y, b.w - 26.0, b.h);
        if self.text.s.is_empty() {
            g.text(
                "Search in this list",
                f,
                14.0,
                400,
                Align::Left,
                (REST, 1.0),
            )
        }
        self.text.paint(g, f, 14.0, 400, true, GREEN);
        let v = Rect::new(r.x, r.y + TOP, r.w, r.h - TOP - 1.0);
        self.view = v.h;
        self.scroll = self.scroll.min(self.most());
        if lines.is_empty() && self.ready {
            g.text(
                "Nothing here has this name.",
                Rect::new(r.x + 31.0, v.y, 400.0, 30.0),
                13.5,
                400,
                Align::Left,
                (DIM, 1.0),
            )
        }
        p.clip = Some(v);
        g.clip(v, || {
            let mut y = v.y - self.scroll;
            for l in &lines {
                let b = Rect::new(r.x + 19.0, y, r.w - 38.0, self.high(l.id));
                y += b.h;
                if b.y + b.h >= v.y && b.y <= v.y + v.h {
                    self.line(p, kit, l, b)
                }
            }
        });
        p.clip = None;
        g.fade_ends(
            Rect::new(v.x + 1.0, v.y, v.w - 2.0, v.h),
            self.scroll > 2.0,
            self.scroll < self.most() - 2.0,
            PANEL,
        )
    }
}
impl Deep {
    fn line(&self, p: &mut Page, kit: &Kit, l: &Line, b: Rect) {
        let g = p.g;
        let (right, x) = (
            b.x + b.w - 12.0,
            if self.page == 2 {
                b.x + 12.0
            } else {
                b.x + 50.0
            },
        );
        let sure = self.sure == Some(l.id);
        let row = Act::Do(ROW, l.id);
        let kind = l.on.map_or(Kind::Button, Kind::Switch);
        let lit = if sure {
            1.0
        } else {
            let says = format!("{}, {} {} {}", l.name, l.sub, l.right[0], l.right[1]);
            p.item(row.clone(), b, says.trim_end(), kind)
        };
        p.light(b, 12.0, lit);
        if self.page < 2 {
            let file = if l.file.is_empty() {
                "C:\\Windows\\System32\\svchost.exe"
            } else {
                &l.file
            };
            kit.shelf.draw(
                g,
                file,
                &l.name,
                Rect::new(b.x + 12.0, b.y + (b.h - 24.0) / 2.0, 24.0, 24.0),
                lit,
            )
        }
        if sure {
            let (why, go) = if self.page == 1 {
                ("What it has not saved is lost.", "End it")
            } else {
                ("Something may need it until you start it again.", "Stop it")
            };
            let (w1, w2) = (
                g.width("Cancel", 13.5, 500) + 24.0,
                g.width(go, 13.5, 500) + 24.0,
            );
            let yes = Rect::new(right - w2, b.y + 15.0, w2, 32.0);
            let no = Rect::new(yes.x - 6.0 - w1, b.y + 15.0, w1, 32.0);
            let w = no.x - 8.0 - x;
            g.text(
                &l.name,
                Rect::new(x, b.y + 12.0, w, 18.0),
                13.5,
                400,
                Align::Left,
                (WHITE, 1.0),
            );
            g.text(
                why,
                Rect::new(x, b.y + 32.0, w, 17.0),
                12.5,
                400,
                Align::Left,
                (SOFT, 1.0),
            );
            p.button(Act::Do(NO, l.id), no, "Cancel", false);
            p.button(Act::Do(YES, l.id), yes, go, true);
            return;
        }
        let mut end = right;
        let hot = p.hover.as_ref() == Some(&row) && !l.does.is_empty();
        if let Some(on) = l.on {
            // The whole row is the switch. This is only its picture.
            let s = Rect::new(right - 44.0, b.y + b.h / 2.0 - 13.0, 44.0, 26.0);
            g.pill(s, 13.0, (WHITE, if on { 0.28 } else { 0.14 }));
            let c = if on { GREEN } else { 0x949B99 };
            g.dot(
                if on { s.x + 31.0 } else { s.x + 13.0 },
                s.y + 13.0,
                9.0,
                (c, if l.does.is_empty() { 0.5 } else { 1.0 }),
            );
            end = s.x - 12.0
        } else if hot {
            let w = g.width(l.does, 13.5, 500) + 24.0;
            let e = Rect::new(right - w, b.y + 7.0, w, 32.0);
            g.pill(e, 10.0, (WHITE, 0.16));
            g.text(l.does, e, 13.5, 500, Align::Center, (WHITE, 1.0));
            end = e.x - 12.0
        } else {
            for t in l.right.iter().rev().filter(|t| !t.is_empty()) {
                g.text(
                    t,
                    Rect::new(end - 80.0, b.y, 80.0, b.h),
                    13.0,
                    400,
                    Align::Right,
                    (SOFT, 1.0),
                );
                end -= 80.0
            }
        }
        let room = end - 12.0 - x;
        let nw = (g.width(&l.name, 13.5, 400) + 1.0).min(room);
        g.text(
            &l.name,
            Rect::new(x, b.y, nw, b.h),
            13.5,
            400,
            Align::Left,
            (mix(SOFT, WHITE, lit), 1.0),
        );
        if room - nw > 60.0 {
            g.text(
                &l.sub,
                Rect::new(x + nw + 10.0, b.y, room - nw - 10.0, b.h),
                12.5,
                400,
                Align::Left,
                (REST, 1.0),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marks_and_names() {
        assert!(may(None) && may(Some(&mark(true).to_vec())) && !may(Some(&mark(false).to_vec())));
        assert_eq!(quoted("My app"), Some("\"My app\"".into()));
        assert!(quoted("a\" /d x").is_none() && quoted("a\\").is_none() && quoted("").is_none())
    }
    #[test]
    fn reads_this_laptop() {
        // Only reads.
        assert!(services().iter().any(|s| s.state == 4));
        let me = watch::procs()
            .into_iter()
            .find(|p| p.pid == std::process::id())
            .unwrap();
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, me.pid) }.unwrap();
        assert_eq!(watch::birth(h), me.born);
        println!(
            "{:?}",
            starts().iter().map(|a| (&a.name, a.on)).collect::<Vec<_>>()
        )
    }
    #[test]
    fn ends_only_the_right_process() {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let p = watch::procs()
            .into_iter()
            .find(|p| p.pid == c.id())
            .unwrap();
        let mut other = p.clone();
        other.born += 1;
        assert_eq!(end(&other), "It has already ended.");
        assert!(c.try_wait().unwrap().is_none());
        assert_eq!(end(&p), "Ended.");
        c.wait().unwrap();
    }
}
