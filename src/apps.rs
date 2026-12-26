//! The programs on the strip: what you pinned to the Windows taskbar, then everything else that is open.
use crate::{gfx::Gfx, safety::pid};
use std::{collections::HashMap, env, path::PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::ID2D1Bitmap, Dwm::*, Gdi::*},
        Storage::{
            EnhancedStorage::{
                PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand,
                PKEY_AppUserModel_RelaunchDisplayNameResource,
                PKEY_AppUserModel_RelaunchIconResource, PKEY_Link_TargetParsingPath,
            },
            FileSystem::*,
        },
        System::{Com::*, Registry::*, Threading::*},
        UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            Shell::{PropertiesSystem::*, *},
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

pub struct Pics {
    pub grey: ID2D1Bitmap,
    pub full: ID2D1Bitmap,
}
pub struct App {
    pub key: String,
    pub name: String,
    pub pin: Option<PathBuf>,
    pub wins: Vec<HWND>,
    pub pics: Option<Pics>,
    /// Empty: Windows did not say.
    pub id: String,
    /// What starts it, when the program alone is not enough. See `open`.
    pub again: String,
}
#[derive(Clone)]
struct Known {
    pid: u32,
    key: String,
    name: String,
    look: Look,
    /// What Windows calls it. Its own menu entries and recent files are kept under this name.
    id: String,
    again: String,
}
/// Where the picture of a program comes from.
#[derive(Clone)]
enum Look {
    Shell(String),
    Window(isize),
    /// A file with an icon in it, and which one.
    Icon(String, i32),
}
#[derive(Default)]
pub struct Apps {
    pub list: Vec<App>,
    known: HashMap<isize, Known>,
    /// Put on the strip from Start: key, name, what to open.
    more: Vec<[String; 3]>,
    /// Pinned to the Windows taskbar, but taken off the strip.
    less: Vec<String>,
    /// Your own order, by key.
    order: Vec<String>,
}

/// Between a program, what it gets on its line, and its icon.
pub const PART: char = '\u{1f}';
pub fn wide(p: &[u16]) -> String {
    String::from_utf16_lossy(&p[..p.iter().position(|c| *c == 0).unwrap_or(p.len())])
}
fn taken(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0.cast())) };
    s
}
pub fn program(p: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p) else {
            return String::new();
        };
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n)
            .is_ok();
        let _ = CloseHandle(h);
        if ok { wide(&b) } else { String::new() }
    }
}
fn app_id(s: &IPropertyStore) -> String {
    unsafe {
        s.GetValue(&PKEY_AppUserModel_ID)
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}
pub fn title(h: HWND) -> String {
    let mut b = [0u16; 300];
    unsafe { GetWindowTextW(h, &mut b) };
    wide(&b)
}
pub fn class(h: HWND) -> String {
    let mut b = [0u16; 100];
    unsafe { GetClassNameW(h, &mut b) };
    wide(&b)
}
fn stem(p: &str) -> String {
    PathBuf::from(p)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The name a program gives itself, like "Google Chrome" for chrome.exe.
pub fn describe(exe: &str) -> String {
    unsafe {
        let f = HSTRING::from(exe);
        let n = GetFileVersionInfoSizeW(&f, None);
        let mut b = vec![0u8; n as usize];
        let (mut p, mut l) = (std::ptr::null_mut(), 0u32);
        if n > 0
            && GetFileVersionInfoW(&f, None, n, b.as_mut_ptr().cast()).is_ok()
            && VerQueryValueW(
                b.as_ptr().cast(),
                w!("\\VarFileInfo\\Translation"),
                &mut p,
                &mut l,
            )
            .as_bool()
            && l >= 4
        {
            let t = *(p as *const [u16; 2]);
            let q = HSTRING::from(format!(
                "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
                t[0], t[1]
            ));
            if VerQueryValueW(b.as_ptr().cast(), &q, &mut p, &mut l).as_bool() && l > 1 {
                let s = wide(std::slice::from_raw_parts(p as *const u16, l as usize));
                if !s.trim().is_empty() {
                    return s.trim().into();
                }
            }
        }
        stem(exe)
    }
}
fn shell_name(what: &str) -> Option<String> {
    unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(what), None)
            .ok()?
            .GetDisplayName(SIGDN_NORMALDISPLAY)
            .ok()
            .map(taken)
    }
}

/// The windows you would see in Alt+Tab, front first.
pub fn windows() -> Vec<HWND> {
    listed(0)
}
/// Those on your other desktops.
pub fn elsewhere() -> Vec<HWND> {
    listed(DWM_CLOAKED_SHELL)
}
fn listed(want: u32) -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let mut cloak = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloak).cast(), 4);
            let own = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            let app = ex & WS_EX_APPWINDOW.0 != 0;
            let want = &mut *(l.0 as *mut (u32, Vec<HWND>));
            if IsWindowVisible(h).as_bool()
                && cloak == want.0
                && (app || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0 && !own)
                && GetWindowTextLengthW(h) > 0
                && !matches!(
                    class(h).as_str(),
                    "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow"
                )
            {
                want.1.push(h)
            }
            TRUE
        }
    }
    let mut to = (want, vec![]);
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut to as isize)) };
    let (me, mut v) = (std::process::id(), to.1);
    v.retain(|h| pid(*h) != me);
    v
}
/// The program behind a window. Some apps from the store live in a window of Windows.
pub fn owner(h: HWND) -> u32 {
    if class(h) != "ApplicationFrameWindow" {
        return pid(h);
    }
    let inner = unsafe { FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) };
    inner.map_or(0, pid)
}
/// Chrome, Edge and Brave name the account in their window's id. The first account has the plain name, like the pin.
fn account(id: &str) -> bool {
    id.split_once(".UserData.")
        .is_some_and(|x| x.1 != "Default")
}
fn learn(h: HWND) -> Known {
    unsafe {
        let p = pid(h);
        let exe = program(p);
        let store = SHGetPropertyStoreForWindow::<IPropertyStore>(h).ok();
        let id = store.as_ref().map(app_id).unwrap_or_default();
        let ask = |k| {
            let v = store.as_ref().and_then(|s| s.GetValue(k).ok());
            v.map(|v| v.to_string()).unwrap_or_default()
        };
        if account(&id) {
            let icon = ask(&PKEY_AppUserModel_RelaunchIconResource);
            let (file, n) = icon.rsplit_once(',').unwrap_or((&icon, "0"));
            let line = ask(&PKEY_AppUserModel_RelaunchCommand);
            let args = line
                .trim_start()
                .strip_prefix('"')
                .and_then(|l| l.split_once('"'));
            let again = args.map(|a| format!("{}{PART}{}{PART}{file}", a.0, a.1.trim()));
            let look = if std::path::Path::new(file).is_file() {
                Look::Icon(file.into(), n.trim().parse().unwrap_or(0))
            } else {
                Look::Window(h.0 as isize)
            };
            let name = ask(&PKEY_AppUserModel_RelaunchDisplayNameResource);
            return Known {
                pid: p,
                name: if name.is_empty() || name.starts_with('@') {
                    describe(&exe)
                } else {
                    name
                },
                key: id.to_lowercase(),
                look,
                id,
                again: again.unwrap_or_default(),
            };
        }
        if id.contains('!') {
            let at = format!("shell:AppsFolder\\{id}");
            return Known {
                pid: p,
                name: shell_name(&at).unwrap_or_else(|| title(h)),
                key: id.to_lowercase(),
                look: Look::Shell(at),
                id,
                again: String::new(),
            };
        }
        // A web page installed as an app has its own id and its own icon.
        if id.contains("_crx_") {
            return Known {
                pid: p,
                name: title(h),
                key: id.to_lowercase(),
                look: Look::Window(h.0 as isize),
                id,
                again: String::new(),
            };
        }
        if exe.is_empty() {
            return Known {
                pid: p,
                name: title(h),
                key: format!("pid{p}"),
                look: Look::Window(h.0 as isize),
                id,
                again: String::new(),
            };
        }
        Known {
            pid: p,
            name: describe(&exe),
            key: exe.to_lowercase(),
            look: Look::Shell(exe),
            id,
            again: String::new(),
        }
    }
}

/// Where a copy comes from: the program you use, or a helper of it.
pub fn source(owner: HWND) -> String {
    let front = unsafe { GetForegroundWindow() };
    let p = pid(owner);
    if p != 0 && p != pid(front) {
        return program(p);
    }
    match learn(front).look {
        Look::Shell(s) => s,
        _ => program(pid(front)),
    }
}

/// Your pins, in your order. Only read, never changed.
fn pins() -> Vec<(PathBuf, String, String, Look, String)> {
    unsafe {
        let dir = PathBuf::from(env::var_os("APPDATA").unwrap_or_default())
            .join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
        let mut order = vec![0u8; 1 << 17];
        let mut n = order.len() as u32;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Taskband"),
            w!("Favorites"),
            RRF_RT_REG_BINARY,
            None,
            Some(order.as_mut_ptr().cast()),
            Some(&mut n),
        )
        .is_err()
        {
            n = 0
        }
        order.truncate(n as usize);
        let place = |name: &str| {
            let u: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            order
                .windows(u.len())
                .position(|w| w == u)
                .unwrap_or(usize::MAX)
        };
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
            .collect();
        all.sort_by_key(|p| place(&p.file_name().unwrap_or_default().to_string_lossy()));
        all.into_iter()
            .filter_map(|p| {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
                link.cast::<IPersistFile>()
                    .ok()?
                    .Load(&HSTRING::from(p.as_path()), STGM_READ)
                    .ok()?;
                let mut b = [0u16; 1024];
                let _ = link.GetPath(&mut b, std::ptr::null_mut(), 0);
                let id = link
                    .cast::<IPropertyStore>()
                    .map(|s| app_id(&s))
                    .unwrap_or_default();
                let name = stem(&p.to_string_lossy());
                let mut exe = wide(&b);
                if exe.is_empty() && !id.contains('!') {
                    exe = format!("{}\\explorer.exe", env::var("WINDIR").unwrap_or_default())
                }
                let (key, look) = if id.contains('!') {
                    (
                        id.to_lowercase(),
                        Look::Shell(format!("shell:AppsFolder\\{id}")),
                    )
                } else if id.contains("_crx_") {
                    (id.to_lowercase(), Look::Shell(p.to_string_lossy().into()))
                } else {
                    (exe.to_lowercase(), Look::Shell(exe))
                };
                Some((p, name, key, look, id))
            })
            .collect()
    }
}

impl Apps {
    pub fn load(&mut self, g: &Gfx) {
        self.more.clear();
        self.less.clear();
        self.order.clear();
        for l in crate::bits::load("strip.txt").unwrap_or_default().lines() {
            match l.split('\t').collect::<Vec<_>>()[..] {
                ["+", k, n, o] => self.more.push([k, n, o].map(String::from)),
                ["-", k] => self.less.push(k.into()),
                ["=", k] => self.order.push(k.into()),
                _ => {}
            }
        }
        let mut all = pins();
        all.retain(|p| !self.less.contains(&p.2));
        for [key, name, open] in &self.more {
            if !all.iter().any(|p| p.2 == *key) {
                let look = if crate::start::own(key) {
                    Look::Window(0)
                } else if let Some((_, icon)) = open.rsplit_once(PART) {
                    Look::Icon(icon.into(), 0)
                } else {
                    Look::Shell(open.clone())
                };
                all.push((open.into(), name.clone(), key.clone(), look, String::new()))
            }
        }
        // Quanta's own teleprompter stands on the strip too, until you take it off.
        let own = crate::start::OWN_PROMPTER;
        if !all.iter().any(|p| p.2 == own) && !self.less.iter().any(|k| k == own) {
            all.push((
                own.into(),
                "Teleprompter".into(),
                own.into(),
                Look::Window(0),
                String::new(),
            ))
        }
        all.sort_by_key(|p| self.place(&p.2));
        self.list = all
            .into_iter()
            .map(|(p, name, key, look, id)| App {
                pics: pictures(g, &look),
                id,
                again: String::new(),
                key,
                name,
                pin: Some(p),
                wins: vec![],
            })
            .collect();
    }
    pub fn pinned(&self, key: &str) -> bool {
        self.list.iter().any(|a| a.key == key && a.pin.is_some())
    }
    pub fn running(&self, key: &str) -> bool {
        self.list.iter().any(|a| a.key == key && !a.wins.is_empty())
    }
    /// Puts an app on the strip or takes it off. Your Windows taskbar stays as it is.
    pub fn switch(&mut self, g: &Gfx, key: &str, name: &str, open: &str) -> std::io::Result<()> {
        if self.pinned(key) {
            self.more.retain(|m| m[0] != key);
            self.less.push(key.into())
        } else {
            self.less.retain(|k| k != key);
            self.more.push([key, name, open].map(String::from))
        }
        let r = self.save();
        self.load(g);
        self.refresh(g, &windows());
        r
    }
    fn save(&self) -> std::io::Result<()> {
        let mut s = String::new();
        for [k, n, o] in &self.more {
            s += &format!("+\t{k}\t{n}\t{o}\n")
        }
        for k in &self.less {
            s += &format!("-\t{k}\n")
        }
        for k in &self.order {
            s += &format!("=\t{k}\n")
        }
        crate::bits::save("strip.txt", &s)
    }
    fn place(&self, key: &str) -> usize {
        let at = self.order.iter().position(|k| k == key);
        at.unwrap_or(usize::MAX)
    }
    /// You moved a logo. The others make room.
    pub fn shift(&mut self, from: usize, to: usize) {
        if from < self.list.len() && to < self.list.len() {
            let a = self.list.remove(from);
            self.list.insert(to, a)
        }
    }
    /// Your order stays, also for apps that are closed right now.
    pub fn keep_order(&mut self) -> std::io::Result<()> {
        self.order = reorder(&self.order, self.list.iter().map(|a| a.key.as_str()));
        self.save()
    }
    /// Looks at what is open. True: the strip must be drawn again.
    pub fn refresh(&mut self, g: &Gfx, open: &[HWND]) -> bool {
        self.known
            .retain(|h, k| open.iter().any(|o| o.0 as isize == *h && pid(*o) == k.pid));
        let mut now: Vec<(Known, Vec<HWND>)> = vec![];
        for &h in open {
            let k = match self.known.get(&(h.0 as isize)) {
                Some(k) => k.clone(),
                None => {
                    let k = learn(h);
                    if !k.key.ends_with("applicationframehost.exe") {
                        self.known.insert(h.0 as isize, k.clone());
                    }
                    k
                }
            };
            match now.iter_mut().find(|x| x.0.key == k.key) {
                Some(x) => x.1.push(h),
                None => now.push((k, vec![h])),
            }
        }
        let mut new = false;
        for a in &mut self.list {
            let w = now
                .iter()
                .position(|x| x.0.key == a.key)
                .map(|i| {
                    let (k, w) = now.swap_remove(i);
                    a.again = k.again;
                    if !k.id.is_empty() {
                        a.id = k.id
                    }
                    w
                })
                .unwrap_or_default();
            new |= w.len() != a.wins.len();
            a.wins = w
        }
        let n = self.list.len();
        self.list.retain(|a| a.pin.is_some() || !a.wins.is_empty());
        new |= n != self.list.len();
        for (k, w) in now {
            new = true;
            // Where you put it the last time it was open.
            let place = self.place(&k.key);
            let at = (self.list.iter()).position(|a| place < self.place(&a.key));
            let a = App {
                pics: pictures(g, &k.look),
                key: k.key,
                name: k.name,
                pin: None,
                wins: w,
                id: k.id,
                again: k.again,
            };
            self.list.insert(at.unwrap_or(self.list.len()), a)
        }
        new
    }
}

/// `now`: what stands on the strip, in its new order. What is not there keeps its place behind the one it followed.
fn reorder<'a>(old: &[String], now: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<String> = now.map(String::from).collect();
    for (i, k) in old.iter().enumerate() {
        if !v.contains(k) {
            let before = old[..i]
                .iter()
                .rev()
                .find_map(|b| v.iter().position(|x| x == b));
            v.insert(before.map_or(0, |b| b + 1), k.clone())
        }
    }
    v
}

/// Grey at rest, as on the design page: no colour, softer, a little lighter.
pub fn grey(px: &[u8]) -> Vec<u8> {
    px.chunks_exact(4)
        .flat_map(|p| {
            let a = p[3] as f32;
            if a == 0.0 {
                return [0; 4];
            }
            let l = (0.0722 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.2126 * p[2] as f32) / a;
            let v = (((l - 0.5) * 0.72 + 0.5) * 1.2).clamp(0.0, 1.0);
            let v = (v * a) as u8;
            [v, v, v, p[3]]
        })
        .collect()
}
pub fn both(g: &Gfx, px: &[u8], w: u32, h: u32) -> Option<Pics> {
    Some(Pics {
        grey: g.bitmap(&grey(px), w, h)?,
        full: g.bitmap(px, w, h)?,
    })
}
const SIDE: i32 = 64;
/// The picture Windows shows for an app or a file. A file that is gone still gets the picture of its type.
pub fn shell_pixels(what: &str) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let what = what.trim_end_matches('\\');
        let b =
            SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&HSTRING::from(what), None)
                .and_then(|f| f.GetImage(SIZE { cx: SIDE, cy: SIDE }, SIIGBF_ICONONLY));
        if let Ok(b) = b {
            let r = pixels(b);
            let _ = DeleteObject(b.into());
            return r;
        }
        if what.starts_with("shell:") {
            return None;
        }
        let mut i = SHFILEINFOW::default();
        SHGetFileInfoW(
            &HSTRING::from(what),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut i),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
        );
        let px = icon_pixels(i.hIcon, 32);
        let _ = DestroyIcon(i.hIcon);
        Some((px?, 32, 32))
    }
}
/// What is in a file, as a small picture. None: Windows has none for it.
pub fn thumbnail(file: &str) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f =
            SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&HSTRING::from(file), None)
                .ok()?;
        let b = f
            .GetImage(SIZE { cx: 320, cy: 320 }, SIIGBF_THUMBNAILONLY)
            .ok()?;
        let r = pixels(b);
        let _ = DeleteObject(b.into());
        let (mut px, w, h) = r?;
        // Photos come without saying that they are solid.
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255)
        }
        Some((px, w, h))
    }
}
fn inside(place: PCWSTR) -> Result<Vec<IShellItem>> {
    unsafe {
        let f: IShellItem = SHCreateItemFromParsingName(place, None)?;
        let e: IEnumShellItems = f.BindToHandler(None, &BHID_EnumItems)?;
        let mut v = vec![];
        loop {
            let mut one = [None];
            if e.Next(&mut one, None).is_err() {
                break;
            }
            let [Some(i)] = one else { break };
            v.push(i)
        }
        Ok(v)
    }
}
/// Windows' own list of small jobs, like "Uninstall a program".
const JOBS: PCWSTR = w!("shell:::{ED7BA470-8E54-465E-825C-99712043E01C}");
/// Stands before the name of such a job. Windows does not read their addresses back, so they are found by name.
pub const JOB: &str = "job:";
fn job_name(i: &IShellItem) -> String {
    unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY).map(taken).unwrap_or_default() }
}
pub fn jobs() -> Vec<String> {
    inside(JOBS).unwrap_or_default().iter().map(job_name).collect()
}
fn do_job(name: &str) -> Result<()> {
    let all = inside(JOBS)?;
    let Some(i) = all.iter().find(|i| job_name(i) == name) else {
        return Ok(());
    };
    unsafe {
        let id = SHGetIDListFromObject(i)?;
        let r = ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_INVOKEIDLIST,
            lpIDList: id.cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        });
        CoTaskMemFree(Some(id.cast()));
        r
    }
}
/// Everything Windows lists as an app: id, name, and the program itself when there is one.
pub fn folder_of_apps() -> Vec<(String, String, String)> {
    let all = || unsafe {
        let mut v = vec![];
        for i in inside(w!("shell:AppsFolder"))? {
            let text = |k| i.GetDisplayName(k).map(taken).unwrap_or_default();
            let target = i
                .cast::<IShellItem2>()
                .and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath))
                .map(taken)
                .unwrap_or_default();
            v.push((
                text(SIGDN_PARENTRELATIVEPARSING),
                text(SIGDN_NORMALDISPLAY),
                target,
            ))
        }
        Ok::<_, Error>(v)
    };
    all().unwrap_or_default()
}
fn pictures(g: &Gfx, l: &Look) -> Option<Pics> {
    unsafe {
        match l {
            Look::Icon(f, n) => {
                let mut i = HICON::default();
                let f = HSTRING::from(f.as_str());
                SHDefExtractIconW(&f, *n, 0, Some(&mut i), None, SIDE as u32)
                    .ok()
                    .ok()?;
                let px = icon_pixels(i, SIDE);
                let _ = DestroyIcon(i);
                both(g, &px?, SIDE as u32, SIDE as u32)
            }
            Look::Shell(p) => {
                let (px, w, h) = shell_pixels(p)?;
                both(g, &px, w, h)
            }
            Look::Window(h) => {
                let h = HWND(*h as *mut _);
                let mut r = 0;
                SendMessageTimeoutW(
                    h,
                    WM_GETICON,
                    WPARAM(ICON_BIG as usize),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    200,
                    Some(&mut r),
                );
                if r == 0 {
                    r = GetClassLongPtrW(h, GCLP_HICON)
                }
                if r == 0 {
                    return None;
                }
                both(
                    g,
                    &icon_pixels(HICON(r as *mut _), SIDE)?,
                    SIDE as u32,
                    SIDE as u32,
                )
            }
        }
    }
}
fn info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: 40,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}
fn pixels(b: HBITMAP) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut o = BITMAP::default();
        if GetObjectW(
            b.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut o).cast()),
        ) == 0
        {
            return None;
        }
        let mut px = vec![0u8; (o.bmWidth * o.bmHeight * 4) as usize];
        let dc = GetDC(None);
        GetDIBits(
            dc,
            b,
            0,
            o.bmHeight as u32,
            Some(px.as_mut_ptr().cast()),
            &mut info(o.bmWidth, o.bmHeight),
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        Some((px, o.bmWidth as u32, o.bmHeight as u32))
    }
}
/// The pixels of a classic icon. Very old ones have no see-through part, only a black and white mask.
pub fn icon_pixels(i: HICON, side: i32) -> Option<Vec<u8>> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let b = CreateDIBSection(
            Some(dc),
            &info(side, side),
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        );
        let Ok(b) = b else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old = SelectObject(dc, b.into());
        let n = (side * side * 4) as usize;
        let shot = |f| {
            std::ptr::write_bytes(bits.cast::<u8>(), 0, n);
            let ok = DrawIconEx(dc, 0, 0, i, side, side, 0, None, f).is_ok();
            let _ = GdiFlush();
            ok.then(|| std::slice::from_raw_parts(bits.cast::<u8>(), n).to_vec())
        };
        let mut px = shot(DI_NORMAL);
        if let Some(p) = px.as_mut() {
            if p.chunks_exact(4).all(|c| c[3] == 0) {
                if let Some(m) = shot(DI_MASK) {
                    for (c, m) in p.chunks_exact_mut(4).zip(m.chunks_exact(4)) {
                        c[3] = if m[0] == 0 { 255 } else { 0 };
                        if c[3] == 0 {
                            c[..3].fill(0)
                        }
                    }
                }
            }
        }
        SelectObject(dc, old);
        let _ = DeleteObject(b.into());
        let _ = DeleteDC(dc);
        px
    }
}

/// Asks a window to close, as its own X does.
pub fn close(h: HWND) {
    unsafe {
        // It may come to the front to ask whether to save.
        let _ = AllowSetForegroundWindow(pid(h));
        // While it waits for an answer in another window, or when Windows does not let us, you have to see it.
        if !IsWindowEnabled(h).as_bool()
            || PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)).is_err()
        {
            front(h)
        }
    }
}
/// The windows Windows draws its own signs in, but also bigger things.
pub const SIGN: &str = "XamlExplorerHostIslandWindow";
/// Windows' own sign for volume and brightness: a small window in the lower middle of the screen. It hides until the next key.
/// Over a film or a game it stays, because Quanta's sign does not come there.
pub fn hide_sign(h: HWND) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        let small = r.right - r.left < 700 && r.bottom - r.top < 240;
        if small && !crate::keys::FULL.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = ShowWindowAsync(h, SW_HIDE);
        }
    }
}
/// Ends a program, but never one that Windows itself needs.
pub fn end(p: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            p,
        ) {
            let mut vital = TRUE;
            let _ = IsProcessCritical(h, &mut vital);
            if !vital.as_bool() {
                let _ = TerminateProcess(h, 1);
            }
            let _ = CloseHandle(h);
        }
    }
}
/// Brings a window to the front, also when it was put away.
pub fn front(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        crate::desk::take_front(h)
    }
}
/// Where a window is, or where it will be when it comes back.
pub fn stands(h: HWND) -> RECT {
    unsafe {
        let mut p = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if IsIconic(h).as_bool() && GetWindowPlacement(h, &mut p).is_ok() {
            if !p.flags.contains(WPF_RESTORETOMAXIMIZED) {
                return p.rcNormalPosition;
            }
            let mut m = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
            return m.rcWork;
        }
        let mut r = RECT::default();
        let n = size_of::<RECT>() as u32;
        let ok = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), n);
        if ok.is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
        r
    }
}
/// How wide and how high it is.
pub fn extent(h: HWND) -> (f32, f32) {
    let r = stands(h);
    (
        (r.right - r.left).max(1) as f32,
        (r.bottom - r.top).max(1) as f32,
    )
}
/// The name Windows shows for a file, in your language.
pub fn shown_name(file: &str) -> String {
    let mut i = SHFILEINFOW::default();
    let n = size_of::<SHFILEINFOW>() as u32;
    unsafe {
        SHGetFileInfoW(
            &HSTRING::from(file),
            Default::default(),
            Some(&mut i),
            n,
            SHGFI_DISPLAYNAME,
        )
    };
    wide(&i.szDisplayName)
}
/// Types words into the window that has the keyboard.
pub fn type_in(t: &str) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let one = |c: u16, f| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: c,
                dwFlags: KEYEVENTF_UNICODE | f,
                ..Default::default()
            },
        },
    };
    let all: Vec<INPUT> = t
        .encode_utf16()
        .flat_map(|c| [one(c, KEYBD_EVENT_FLAGS(0)), one(c, KEYEVENTF_KEYUP)])
        .collect();
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}
pub fn open(what: &std::path::Path) {
    if let Some(name) = what.to_str().and_then(|w| w.strip_prefix(JOB)) {
        let name = name.to_string();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let _ = do_job(&name);
        });
        return;
    }
    match what.to_string_lossy().split(PART).collect::<Vec<_>>()[..] {
        [file, args, ..] => run(file, args, ""),
        _ => start(what, w!("open")),
    }
}
/// Opens a program with something on its line, in a folder.
pub fn run(file: &str, args: &str, place: &str) {
    let all = [file, args, place].map(HSTRING::from);
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let p = |i: usize| {
            if all[i].is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(all[i].as_ptr())
            }
        };
        let _ = ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_DOENVSUBST,
            lpFile: p(0),
            lpParameters: p(1),
            lpDirectory: p(2),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        });
    });
}
/// On a thread of its own, because Windows may ask something first. `how`: "runas" is as administrator.
pub fn start(what: &std::path::Path, how: PCWSTR) {
    let (what, how) = (what.to_path_buf(), how.0 as usize);
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let place = what
            .parent()
            .filter(|p| p.is_absolute())
            .map(HSTRING::from)
            .unwrap_or_default();
        let file = HSTRING::from(what.as_path());
        let _ = ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(how as *const u16),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: if place.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(place.as_ptr())
            },
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        });
    });
}
/// Opens the folder of a file and marks the file.
pub fn show_in_folder(what: &str) {
    let what = HSTRING::from(what);
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut id = std::ptr::null_mut();
        if SHParseDisplayName(&what, None, &mut id, 0, None).is_ok() {
            let _ = SHOpenFolderAndSelectItems(id, None, 0);
            CoTaskMemFree(Some(id.cast()))
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn accounts_and_order() {
        use super::*;
        assert!(account("Chrome.UserData.Profile1") && account("MSEdge.UserData.Profile2"));
        assert!(!account("Chrome") && !account("Chrome.UserData.Default"));
        let old: Vec<String> = ["a", "x", "b", "y", "c"].map(String::from).into();
        // x and y are closed now. They stay behind a and b.
        let new = reorder(&old, ["c", "a", "b", "d"].into_iter());
        assert_eq!(new.join(""), "caxbyd");
        assert_eq!(reorder(&["x".into()], ["a"].into_iter()).join(""), "xa");
    }
    #[test]
    fn grey_keeps_shape() {
        let p = super::grey(&[0, 0, 0, 0, 0, 0, 255, 255, 100, 100, 100, 100]);
        assert_eq!(&p[..4], &[0; 4]);
        assert!(p[4] == p[5] && p[5] == p[6] && p[7] == 255);
        assert!(p[8] <= p[11]);
    }
}
