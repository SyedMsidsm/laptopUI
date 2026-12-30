//! Real files: copy, move, rename, "Open with", "About this file", and the drives. Nothing here ever writes over a file: a second one of the same name gets a number.
use crate::{bits, clips, gfx::*, sheet::*, start::Kit, ui::*};
use std::{
    cell::RefCell,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        mpsc::*,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{Com::*, WindowsProgramming::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

// ---- What Windows says while it works
#[derive(Default)]
struct Notes {
    /// In the Recycle Bin now.
    bin: RefCell<Vec<IShellItem>>,
    /// Where it was, and where it is.
    went: RefCell<Vec<(String, String)>>,
}
#[implement(IFileOperationProgressSink)]
struct Watch(Rc<Notes>, Work);
fn path_of(i: Ref<IShellItem>) -> Option<String> {
    unsafe {
        let p = i.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}
impl Watch {
    fn went(&self, was: Ref<IShellItem>, r: HRESULT, now: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(a), Some(b)) = (r.is_ok(), path_of(was), path_of(now)) {
            self.0.went.borrow_mut().push((a, b))
        }
        Ok(())
    }
    fn go(&self) -> Result<()> {
        if self.1.stop.load(SeqCst) {
            Err(E_ABORT.into())
        } else {
            Ok(())
        }
    }
}
#[rustfmt::skip]
impl IFileOperationProgressSink_Impl for Watch_Impl {
    fn StartOperations(&self) -> Result<()> { Ok(()) }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> { Ok(()) }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { self.go() }
    fn PostMoveItem(&self, _: u32, was: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, r: HRESULT, now: Ref<IShellItem>) -> Result<()> { self.went(was, r, now) }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { self.go() }
    fn PostCopyItem(&self, _: u32, was: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, r: HRESULT, now: Ref<IShellItem>) -> Result<()> { self.went(was, r, now) }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, new: Ref<IShellItem>) -> Result<()> { self.0.bin.borrow_mut().extend(new.cloned()); Ok(()) }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn UpdateProgress(&self, all: u32, now: u32) -> Result<()> { self.1.part.store(now * 100 / all.max(1), SeqCst); self.go() }
    fn ResetTimer(&self) -> Result<()> { Ok(()) }
    fn PauseTimer(&self) -> Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> Result<()> { Ok(()) }
}
fn item(p: &str) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(p), None) }
}
/// Moves files to the Recycle Bin. Gives where they are now, to bring them back. Windows warns by itself when a place has no bin.
/// A file that cannot go stays where it is: look which ones are still there.
pub fn recycle(paths: &[String], owner: HWND) -> Result<Vec<IShellItem>> {
    unsafe {
        let o: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        o.SetOwnerWindow(owner)?;
        o.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT)?;
        let new = Rc::new(Notes::default());
        let w: IFileOperationProgressSink = Watch(new.clone(), Work::default()).into();
        for p in paths {
            if let Ok(i) = item(p) {
                o.DeleteItem(&i, &w)?
            }
        }
        // One that is in use must not hide where the others went.
        let _ = o.PerformOperations();
        Ok(new.bin.take())
    }
}

/// The files that are selected in this window of File Explorer.
// shortcut: a File Explorer that hangs holds up Quanta too, ask in a thread of its own when that ever happens
pub fn selected(h: HWND) -> Vec<String> {
    use windows::Win32::System::{Com::IServiceProvider, Variant::VARIANT};
    let of = |d: windows::Win32::System::Com::IDispatch| -> Result<Vec<String>> {
        unsafe {
            let w: IWebBrowserApp = d.cast()?;
            if w.HWND()?.0 as isize != h.0 as isize {
                return Ok(vec![]);
            }
            let s: IServiceProvider = d.cast()?;
            let b: IShellBrowser = s.QueryService(&SID_STopLevelBrowser)?;
            let v = b.QueryActiveShellView()?;
            // Each tab is a window of its own. You mean the one you see.
            if !IsWindowVisible(v.GetWindow()?).as_bool() {
                return Ok(vec![]);
            }
            let v: IFolderView = v.cast()?;
            let a: IShellItemArray = v.Items(SVGIO_SELECTION)?;
            let one = |i| {
                let n = a.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let t = n.to_string().ok();
                CoTaskMemFree(Some(n.0.cast()));
                t
            };
            Ok((0..a.GetCount()?).filter_map(one).collect())
        }
    };
    let all = || -> Result<Vec<String>> {
        unsafe {
            let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
            let each = (0..all.Count()?).filter_map(|i| all.Item(&VARIANT::from(i)).ok());
            Ok(each.filter_map(|d| of(d).ok()).find(|v| !v.is_empty()).unwrap_or_default())
        }
    };
    all().unwrap_or_default()
}

// ---- Copy and move
/// One file on its way: from, into which folder, and its name there. An empty name keeps the old one.
pub type Way = (String, String, String);
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub ways: Vec<Way>,
    /// The old ones do not stay.
    pub cut: bool,
    pub why: Why,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// Into this group of the Folders panel, if there is one.
    Paste(Option<u32>),
    /// You took a move back.
    Back,
    /// Dropped on the stars.
    Keep,
}
#[derive(Clone, Default)]
pub struct Work {
    /// Of 100.
    part: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
}
pub struct Job {
    pub plan: Plan,
    work: Work,
    end: Receiver<Vec<(String, String)>>,
    pub began: Instant,
}
impl Job {
    pub fn new(plan: Plan, tell: isize, message: u32) -> Job {
        let (say, end) = channel();
        let work = Work::default();
        let (p, w) = (plan.clone(), work.clone());
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let _ = say.send(carry(&p, w).unwrap_or_default());
            let _ =
                unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
        });
        Job {
            plan,
            work,
            end,
            began: Instant::now(),
        }
    }
    pub fn part(&self) -> u32 {
        self.work.part.load(SeqCst).min(100)
    }
    /// What is not done yet stays where it was.
    pub fn stop(&self) {
        self.work.stop.store(true, SeqCst)
    }
    /// Where they were and where they are, once it is over.
    pub fn done(&self) -> Option<Vec<(String, String)>> {
        match self.end.try_recv() {
            Err(TryRecvError::Empty) => None,
            r => Some(r.unwrap_or_default()),
        }
    }
}
/// Quanta ends or starts again: a file that is only half there would be lost, so the last one stops in order.
impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
        // shortcut: 20 seconds, less than `safety::off` waits. A drive that answers slower is cut off after all.
        let _ = self.end.recv_timeout(Duration::from_secs(20));
    }
}
fn carry(p: &Plan, work: Work) -> Result<Vec<(String, String)>> {
    unsafe {
        let o: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        o.SetOperationFlags(
            FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION | FOF_SILENT | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR,
        )?;
        let new = Rc::new(Notes::default());
        let w: IFileOperationProgressSink = Watch(new.clone(), work).into();
        for (from, to, name) in &p.ways {
            // Cut and pasted into the same place: it is already there.
            if p.cut && Path::new(&from.to_lowercase()).parent() == Some(Path::new(&to.to_lowercase())) {
                continue;
            }
            let (Ok(i), Ok(d)) = (item(from), item(to)) else {
                continue;
            };
            let n = HSTRING::from(name);
            let n = if name.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(n.as_ptr())
            };
            if p.cut {
                o.MoveItem(&i, &d, n, &w)?
            } else {
                o.CopyItem(&i, &d, n, &w)?
            }
        }
        let _ = o.PerformOperations();
        // Windows also names everything inside a folder. Undo may only touch the folder itself.
        let mut went = new.went.take();
        went.retain(|w| p.ways.iter().any(|x| x.0.eq_ignore_ascii_case(&w.0)));
        Ok(went)
    }
}
/// Everything in the clipboard, on its way to a folder. None: there are no files in it.
pub fn paste(to: &str, group: Option<u32>) -> Option<Plan> {
    let (all, cut) = clips::files()?;
    let ways = all
        .into_iter()
        .map(|f| (f, to.to_string(), String::new()))
        .collect();
    Some(Plan {
        ways,
        cut,
        why: Why::Paste(group),
    })
}
/// A new name without its ending, which stays. Err: why it can't be.
pub fn rename(from: &str, name: &str) -> std::result::Result<String, &'static str> {
    let p = Path::new(from);
    let n = name.trim().trim_end_matches(['.', ' ']);
    let end = p.extension().filter(|_| !p.is_dir());
    let full = match end {
        Some(e) if !n.is_empty() => format!("{n}.{}", e.to_string_lossy()),
        _ => n.to_string(),
    };
    let low = n
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let port = |s: &str| {
        low.strip_prefix(s)
            .is_some_and(|d| d.len() == 1 && d.chars().all(|c| c.is_ascii_digit()))
    };
    if n.is_empty() {
        return Err("A name can't be empty.");
    }
    if n.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || n.chars().any(|c| c < ' ') {
        return Err("A name can't have \\ / : * ? \" < > or |");
    }
    if matches!(&low[..], "con" | "prn" | "aux" | "nul") || port("com") || port("lpt") {
        return Err("Windows keeps this name for itself.");
    }
    let to = p.with_file_name(&full).to_string_lossy().into_owned();
    if to == from {
        return Ok(to);
    }
    if to.to_lowercase() != from.to_lowercase() && Path::new(&to).exists() {
        return Err("Something with this name is already there.");
    }
    // Without the flag that writes over another file.
    let (a, b) = (HSTRING::from(from), HSTRING::from(&to));
    unsafe {
        MoveFileExW(&a, &b, MOVE_FILE_FLAGS(0))
            .map_err(|_| "It could not be renamed. Is it open somewhere?")?;
        let what = if Path::new(&to).is_dir() {
            SHCNE_RENAMEFOLDER
        } else {
            SHCNE_RENAMEITEM
        };
        SHChangeNotify(
            what,
            SHCNF_PATHW,
            Some(a.as_ptr().cast()),
            Some(b.as_ptr().cast()),
        )
    }
    Ok(to)
}

// ---- Drives
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    /// Like "C:\".
    pub root: String,
    pub name: String,
    pub free: u64,
    pub all: u64,
    /// It can be pulled out.
    pub stick: bool,
}
pub fn letters() -> u32 {
    unsafe { GetLogicalDrives() }
}
/// Without network drives: one that does not answer would stop everything.
pub fn disks(mask: u32) -> Vec<Disk> {
    let one = |i: u32| {
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let r = HSTRING::from(&root);
        let kind = unsafe { GetDriveTypeW(&r) };
        if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
            return None;
        }
        let (mut free, mut all, mut b) = (0, 0, [0u16; 64]);
        unsafe {
            // An empty card reader has a letter too.
            GetDiskFreeSpaceExW(&r, Some(&mut free), Some(&mut all), None).ok()?;
            let _ = GetVolumeInformationW(&r, Some(&mut b), None, None, None, None);
        }
        let stick = kind == DRIVE_REMOVABLE || usb(&root);
        let mut name = crate::apps::wide(&b);
        if name.is_empty() {
            name = if stick { "USB stick" } else { "This laptop" }.into()
        }
        Some(Disk {
            root,
            name,
            free,
            all,
            stick,
        })
    };
    (0..26)
        .filter(|i| mask & 1 << i != 0)
        .filter_map(one)
        .collect()
}
/// A big USB drive counts as a fixed one for Windows.
fn usb(root: &str) -> bool {
    use windows::Win32::System::{IO::DeviceIoControl, Ioctl::*};
    let p = HSTRING::from(format!("\\\\.\\{}", root.trim_end_matches('\\')));
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let Ok(h) = CreateFileW(
            &p,
            0,
            share,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return false;
        };
        let q = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            ..Default::default()
        };
        let mut d = STORAGE_DEVICE_DESCRIPTOR::default();
        let (n, m) = (size_of_val(&q) as u32, size_of_val(&d) as u32);
        let mut got = 0;
        let to = Some((&raw mut d).cast());
        let r = DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const q).cast()),
            n,
            to,
            m,
            Some(&mut got),
            None,
        );
        let _ = CloseHandle(h);
        r.is_ok() && d.BusType == BusTypeUsb
    }
}
/// The same as "Eject" in Windows. Says what came of it.
pub fn let_go(d: &Disk, tell: isize, message: u32) -> Receiver<String> {
    let (say, end) = channel();
    let (root, name) = (d.root.clone(), d.name.clone());
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let bit = 1u32 << (root.as_bytes()[0] - b'A');
        let r = verb(&root, s!("eject"));
        let t = Instant::now();
        let gone = || letters() & bit == 0 || !Path::new(&root).exists();
        while r.is_ok() && !gone() && t.elapsed().as_secs() < 6 {
            // Windows' own part needs messages while it lets go.
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
            thread::sleep(Duration::from_millis(50))
        }
        let _ = say.send(if gone() {
            format!("You can pull out {name} now.")
        } else {
            format!("{name} is still in use. Close what uses it and try again.")
        });
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
    });
    end
}
/// One of the words in Windows' own right-click menu.
fn verb(path: &str, word: PCSTR) -> Result<()> {
    unsafe {
        let m: IContextMenu = item(path)?.BindToHandler(None, &BHID_SFUIObject)?;
        let menu = CreatePopupMenu()?;
        let r = m
            .QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL)
            .ok()
            .and_then(|_| {
                m.InvokeCommand(&CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    lpVerb: word,
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                })
            });
        let _ = DestroyMenu(menu);
        r
    }
}

// ---- Open with
fn handlers(path: &str) -> Vec<(String, String, IAssocHandler)> {
    let end = Path::new(path)
        .extension()
        .unwrap_or_default()
        .to_string_lossy();
    let mut v: Vec<(String, String, IAssocHandler)> = vec![];
    unsafe {
        let Ok(all) =
            SHAssocEnumHandlers(&HSTRING::from(format!(".{end}")), ASSOC_FILTER_RECOMMENDED)
        else {
            return v;
        };
        let text = |p: Result<PWSTR>| {
            let p = p.ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            s
        };
        loop {
            let mut one = [None];
            let _ = all.Next(&mut one, None);
            let [Some(h)] = one else { break };
            let Some((name, file)) = text(h.GetUIName()).zip(text(h.GetName())) else {
                continue;
            };
            let pic = if file.contains('!') {
                format!("shell:AppsFolder\\{file}")
            } else {
                file
            };
            if !v.iter().any(|x| x.0 == name) && v.len() < 12 {
                v.push((name, pic, h))
            }
        }
    }
    v
}
fn through(path: String, name: String) {
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let open = || -> Result<()> {
            let h = handlers(&path)
                .into_iter()
                .find(|h| h.0 == name)
                .ok_or_else(Error::empty)?
                .2;
            let o: IDataObject = item(&path)?.BindToHandler(None, &BHID_DataObject)?;
            h.Invoke(&o)
        };
        if open().is_err() {
            ask(&path)
        }
        // The program may still ask for the file.
        thread::sleep(Duration::from_secs(5))
    });
}
fn ask(path: &str) {
    crate::apps::start(Path::new(path), w!("openas"))
}
pub struct With {
    path: String,
    /// Its name, and where its picture comes from.
    all: Vec<(String, String)>,
}
const WIDE: f32 = 300.0;
const ROW: f32 = 40.0;
impl With {
    pub fn new(path: &str) -> With {
        let all = handlers(path).into_iter().map(|h| (h.0, h.1)).collect();
        With {
            path: path.into(),
            all,
        }
    }
}
impl Sheet for With {
    fn name(&self) -> String {
        "Open with".into()
    }
    fn place(&self, _: f32, h: f32) -> Rect {
        let t = 88.0 + (self.all.len() + 1) as f32 * ROW;
        Rect::new(74.0, 12.0, WIDE, t.min(h - 24.0))
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Do(0, 0))
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        let Act::Do(0, i) = *a else { return vec![] };
        match self.all.get(i) {
            Some((name, _)) => through(self.path.clone(), name.clone()),
            None => ask(&self.path),
        }
        vec![Want::Gone]
    }
    fn paint(&mut self, p: &mut Page, r: Rect, kit: &Kit) {
        let g = p.g;
        g.text(
            "Open with",
            Rect::new(r.x + 20.0, r.y + 12.0, 240.0, 28.0),
            17.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        let name = bits::file_name(&self.path);
        g.text(
            &name,
            Rect::new(r.x + 20.0, r.y + 40.0, r.w - 40.0, 20.0),
            12.5,
            400,
            Align::Left,
            (DIM, 1.0),
        );
        let mut y = r.y + 70.0;
        let more = ("Another app".to_string(), String::new());
        for (i, (name, pic)) in self.all.iter().chain([&more]).enumerate() {
            let b = Rect::new(r.x + 8.0, y, r.w - 16.0, ROW);
            let l = p.item(Act::Do(0, i), b, name, Kind::Button);
            p.light(b, 10.0, l * 1.3);
            let q = Rect::new(b.x + 12.0, y + 8.0, 24.0, 24.0);
            if pic.is_empty() {
                let (x, y) = q.mid();
                g.icon(
                    "M4.5 10h.1M10 10h.1M15.500 10h.1",
                    x,
                    y,
                    20.0,
                    2.6,
                    (mix(REST, WHITE, l), 1.0),
                    false,
                )
            } else {
                kit.shelf.draw(g, pic, name, q, l)
            }
            g.text(
                name,
                Rect::new(b.x + 48.0, y, b.w - 58.0, ROW),
                13.5,
                400,
                Align::Left,
                (mix(SOFT, WHITE, l), 1.0),
            );
            y += ROW
        }
    }
}

// ---- About this file
pub struct About {
    folder: bool,
    path: String,
    rows: Vec<(&'static str, String)>,
    /// Bytes and files so far, for a folder.
    size: Arc<(AtomicU64, AtomicU32, AtomicBool)>,
}
/// A date as Windows keeps it, in the words of the clipboard bar.
pub fn day(t: u64) -> String {
    // 1601 to 1970, in steps of 100 nanoseconds.
    let ms = t.saturating_sub(116_444_736_000_000_000) / 10_000;
    if ms == 0 {
        "Not known".into()
    } else {
        clips::when(ms, clips::now())
    }
}
fn add(p: &Path, size: &(AtomicU64, AtomicU32, AtomicBool)) {
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        if size.2.load(SeqCst) {
            return;
        }
        let Ok(m) = e.metadata() else { continue };
        // A folder that only points to another place does not count, or it could go in circles.
        if m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
            add(&e.path(), size)
        } else if m.is_file() {
            size.0.fetch_add(m.len(), SeqCst);
            size.1.fetch_add(1, SeqCst);
        }
    }
}
impl About {
    pub fn new(path: &str) -> About {
        let p = PathBuf::from(path);
        let m = p.metadata();
        let folder = p.is_dir();
        let size = Arc::new((
            AtomicU64::new(0),
            AtomicU32::new(0),
            AtomicBool::new(!folder),
        ));
        let mut rows = vec![("Kind", bits::what(&bits::file_name(path), folder))];
        if let Ok(m) = m {
            if !folder {
                size.0.store(m.len(), SeqCst)
            }
            rows.push(("Size", String::new()));
            rows.push(("Changed", day(m.last_write_time())));
            rows.push(("Made", day(m.creation_time())));
            if m.file_attributes() & 1 != 0 {
                rows.push(("Note", "It can only be read".into()))
            }
        } else {
            rows.push(("Note", "It is not there any more".into()))
        }
        if folder {
            let s = size.clone();
            thread::spawn(move || {
                add(&p, &s);
                s.2.store(true, SeqCst)
            });
        }
        About {
            path: path.into(),
            folder,
            rows,
            size,
        }
    }
    fn weight(&self) -> String {
        let (b, n) = (self.size.0.load(SeqCst), self.size.1.load(SeqCst));
        let end = if self.size.2.load(SeqCst) {
            ""
        } else {
            " so far"
        };
        match (self.folder, n) {
            (false, _) if b < 1024 => format!("{b} bytes"),
            (false, _) => crate::ring::weigh(b),
            (_, 0) if end.is_empty() => "Empty".into(),
            (_, 1) => format!("{}, 1 file{end}", crate::ring::weigh(b)),
            _ => format!("{}, {n} files{end}", crate::ring::weigh(b)),
        }
    }
}
/// Windows' own window lives as long as the thread that opened it.
fn all_about(path: String) {
    unsafe extern "system" fn one(_: HWND, l: LPARAM) -> BOOL {
        unsafe { *(l.0 as *mut bool) = true };
        FALSE
    }
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SHObjectProperties(None, SHOP_FILEPATH, &HSTRING::from(path), None);
        let me = windows::Win32::System::Threading::GetCurrentThreadId();
        let (mut m, began) = (MSG::default(), Instant::now());
        loop {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let mut any = false;
            let _ = EnumThreadWindows(me, Some(one), LPARAM(&raw mut any as isize));
            if !any && began.elapsed().as_secs() > 10 {
                return;
            }
            MsgWaitForMultipleObjects(None, false, 1000, QS_ALLINPUT);
        }
    });
}
impl Drop for About {
    fn drop(&mut self) {
        self.size.2.store(true, SeqCst)
    }
}
impl Sheet for About {
    fn name(&self) -> String {
        "About this file".into()
    }
    fn place(&self, _: f32, _: f32) -> Rect {
        Rect::new(74.0, 12.0, 360.0, 236.0 + self.rows.len() as f32 * 28.0)
    }
    fn wake(&self) -> Option<Instant> {
        (!self.size.2.load(SeqCst)).then(|| Instant::now() + Duration::from_millis(200))
    }
    fn moving(&self) -> bool {
        !self.size.2.load(SeqCst)
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        match a {
            Act::Do(0, 0) => crate::apps::show_in_folder(&self.path),
            Act::Do(0, 1) => all_about(self.path.clone()),
            _ => return vec![],
        }
        vec![Want::Gone]
    }
    fn paint(&mut self, p: &mut Page, r: Rect, kit: &Kit) {
        let g = p.g;
        let name = bits::file_name(&self.path);
        kit.shelf.draw(
            g,
            &self.path,
            &name,
            Rect::new(r.x + 22.0, r.y + 22.0, 48.0, 48.0),
            1.0,
        );
        g.lines(
            &name,
            Rect::new(r.x + 86.0, r.y + 24.0, r.w - 106.0, 46.0),
            15.0,
            21.0,
            (WHITE, 1.0),
        );
        let mut y = r.y + 88.0;
        for (a, b) in &self.rows {
            let b = if *a == "Size" {
                self.weight()
            } else {
                b.clone()
            };
            g.text(
                a,
                Rect::new(r.x + 22.0, y, 70.0, 28.0),
                13.0,
                400,
                Align::Left,
                (REST, 1.0),
            );
            g.text(
                &b,
                Rect::new(r.x + 92.0, y, r.w - 112.0, 28.0),
                13.0,
                400,
                Align::Left,
                (INK, 1.0),
            );
            y += 28.0
        }
        g.text(
            "Place",
            Rect::new(r.x + 22.0, y, 70.0, 28.0),
            13.0,
            400,
            Align::Left,
            (REST, 1.0),
        );
        let dir = Path::new(&self.path)
            .parent()
            .unwrap_or(Path::new(""))
            .to_string_lossy()
            .into_owned();
        g.lines(
            &dir,
            Rect::new(r.x + 92.0, y + 5.0, r.w - 112.0, 54.0),
            13.0,
            18.0,
            (INK, 1.0),
        );
        let y = r.y + r.h - 54.0;
        p.button(
            Act::Do(0, 0),
            Rect::new(r.x + 18.0, y, 176.0, 36.0),
            "Show in File Explorer",
            false,
        );
        p.button(
            Act::Do(0, 1),
            Rect::new(r.x + 204.0, y, 138.0, 36.0),
            "All in Windows",
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Only with files made for this test.
    #[test]
    fn copy_move_rename() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let d = std::env::temp_dir().join(format!("quanta-files-{}", std::process::id()));
        let (a, b) = (d.join("a"), d.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let s = |p: PathBuf| p.to_string_lossy().into_owned();
        let write = |p: &str, t: &str| std::fs::write(p, t).unwrap();
        let read = |p: &str| std::fs::read_to_string(p).unwrap();
        let (one, two) = (s(a.join("one.txt")), s(b.join("one.txt")));
        write(&one, "first");
        write(&two, "second");
        let go = |from: &str, to: &Path, name: &str, cut| {
            let ways = vec![(from.to_string(), s(to.into()), name.to_string())];
            carry(
                &Plan {
                    ways,
                    cut,
                    why: Why::Back,
                },
                Work::default(),
            )
            .unwrap()
        };
        // The same name is there already: both stay.
        let went = go(&one, &b, "", false);
        assert_eq!((went.len(), &went[0].0), (1, &one));
        assert_ne!(went[0].1, two);
        assert_eq!(
            (read(&two), read(&went[0].1), read(&one)),
            ("second".into(), "first".into(), "first".into())
        );
        let went = go(&one, &b, "", true);
        assert!(!Path::new(&one).exists() && read(&went[0].1) == "first");
        // And back, with its old name.
        let back = go(&went[0].1, &a, "one.txt", true);
        assert_eq!(
            (back[0].1.clone(), read(&one)),
            (one.clone(), "first".into())
        );
        assert!(go(&one, &a, "", true).is_empty() && read(&one) == "first");
        let loud = PathBuf::from(s(a.clone()).to_uppercase());
        assert!(go(&one, &loud, "", true).is_empty() && read(&one) == "first");
        // A folder counts as one, whatever is in it.
        write(&s(b.join("deep.txt")), "x");
        let went = go(&s(b.clone()), &a, "", false);
        assert_eq!(went, [(s(b.clone()), s(a.join("b")))]);
        // Stopped before it begins: nothing moves.
        let w = Work::default();
        w.stop.store(true, SeqCst);
        let ways = vec![(one.clone(), s(b.clone()), String::new())];
        assert!(
            carry(
                &Plan {
                    ways,
                    cut: true,
                    why: Why::Back
                },
                w
            )
            .unwrap()
            .is_empty()
                && read(&one) == "first"
        );

        let new = rename(&one, " Neu. نام ").unwrap();
        assert!(
            new.ends_with("Neu. نام.txt") && read(&new) == "first" && !Path::new(&one).exists()
        );
        assert_eq!(
            rename(&new, "neu. نام").map(|n| n.ends_with("neu. نام.txt")),
            Ok(true)
        );
        assert!(
            ["", " . ", "a:b", "a\\b", "nul", "COM1", "con.x"]
                .iter()
                .all(|n| rename(&two, n).is_err())
        );
        write(&s(b.join("there.txt")), "third");
        assert!(
            rename(&two, "there").is_err()
                && read(&two) == "second"
                && read(&s(b.join("there.txt"))) == "third"
        );
        assert!(rename(&s(b.clone()), "c.d").unwrap().ends_with("c.d"));
        std::fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn ending_leaves_no_half_file() {
        let d = std::env::temp_dir().join(format!("quanta-job-{}", std::process::id()));
        std::fs::create_dir_all(d.join("to")).unwrap();
        std::fs::write(d.join("big"), vec![7u8; 300 << 20]).unwrap();
        let s = |p: PathBuf| p.to_string_lossy().into_owned();
        let ways = vec![(s(d.join("big")), s(d.join("to")), String::new())];
        let j = Job::new(Plan { ways, cut: true, why: Why::Keep }, 0, 0);
        thread::sleep(Duration::from_millis(30));
        drop(j);
        // It either stayed or arrived, and all of it.
        let whole = |p: PathBuf| std::fs::read(p).is_ok_and(|b| b.len() == 300 << 20 && b.ends_with(&[7]));
        assert!(whole(d.join("big")) ^ whole(d.join("to").join("big")));
        std::fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn has_a_drive() {
        let v = disks(letters());
        assert!(
            v.iter()
                .any(|d| d.root == "C:\\" && d.all > d.free && !d.name.is_empty() && !d.stick)
        );
    }
    #[test]
    fn who_opens_text() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert!(!handlers("C:\\a.txt").is_empty() && handlers("C:\\a.no-such-ending").len() < 12)
    }
}
