//! What every program uses: processor, memory, disk, network and graphics. It has a thread of its own, looks every 20 seconds, and every second while the task manager is open.
//! It keeps one line every five minutes for 30 days, and ends programs when you ask for it. It never needs admin rights.
use crate::{apps, clips::now, find::fold, safety, sys::Load};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::c_void,
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Storage::{FileSystem::QueryDosDeviceW, Packaging::Appx::GetApplicationUserModelId},
        System::{
            Performance::*, RestartManager::*, SystemInformation::GetSystemTimeAsFileTime,
            Threading::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::*,
};

pub const CPU: usize = 0;
pub const MEM: usize = 1;
pub const DISK: usize = 2;
pub const NET: usize = 3;
pub const GPU: usize = 4;
/// Processor %, memory (MB, in total %), disk MB/s, network MB/s, graphics %.
pub type Use = [f32; 5];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    App,
    /// A part of Windows that stands alone, like File Explorer.
    Windows,
    /// Everything else of Windows, in one line.
    Services,
    Ours,
    /// What Windows does not let an ordinary program see.
    Rest,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Prog {
    pub name: String,
    pub path: String,
    pub kind: Sort,
}
impl Prog {
    /// The others belong to Windows, and it would not allow it anyway.
    pub fn can_end(&self) -> bool {
        matches!(self.kind, Sort::App | Sort::Ours) || self.again()
    }
    /// Windows' own desktop is in it, so it does not end, it starts again.
    pub fn again(&self) -> bool {
        is(&self.path, "explorer.exe")
    }
}
fn is(path: &str, exe: &str) -> bool {
    path.rsplit('\\')
        .next()
        .is_some_and(|n| n.eq_ignore_ascii_case(exe))
}
/// Every program that was ever seen. Its place in the list is its number in the history.
#[derive(Default)]
pub struct Book {
    pub all: Vec<Prog>,
    by: HashMap<String, u16>,
    new: Vec<u16>,
}
impl Book {
    fn set(&mut self, i: u16, p: Prog) {
        while self.all.len() <= i as usize {
            self.all.push(Prog {
                name: "Unknown program".into(),
                path: String::new(),
                kind: Sort::App,
            })
        }
        self.by.insert(fold(&p.name), i);
        self.all[i as usize] = p
    }
    fn id(&mut self, p: Prog) -> u16 {
        if let Some(i) = self.by.get(&fold(&p.name)).copied() {
            let old = &self.all[i as usize].path;
            // An update moved it. Two programs with one name keep the first path.
            if !p.path.is_empty()
                && !old.eq_ignore_ascii_case(&p.path)
                && !std::path::Path::new(old).exists()
            {
                self.set(i, p);
                self.new.push(i)
            }
            return i;
        }
        let i = self.all.len().min(u16::MAX as usize) as u16;
        self.set(i, p);
        self.new.push(i);
        i
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// Milliseconds since 1970.
    pub t: u64,
    pub all: Use,
    /// Number in the book, what it uses, how many processes.
    pub apps: Vec<(u16, Use, u16)>,
}
impl Sample {
    pub fn of(&self, id: u16) -> Option<&(u16, Use, u16)> {
        self.apps.iter().find(|a| a.0 == id)
    }
}
#[derive(Debug)]
pub enum Reply {
    /// It is still there after a few seconds. True: it still has a window, so it may be asking you to save.
    Still(u16, bool),
    /// No window: nobody to ask.
    Silent(u16),
    /// What starts it again.
    Ended(u16, Option<String>),
    /// File Explorer went and came back.
    Fresh(u16),
    Denied(u16),
    /// The file, who has it open, and whether something else has it that Windows does not name.
    Holders(String, Vec<u16>, bool),
    Picked(String),
}
#[derive(Default)]
pub struct Shared {
    /// The last minute.
    pub log: VecDeque<Sample>,
    /// The last 30 days, while the task manager is open.
    pub past: Vec<Sample>,
    pub book: Book,
    pub news: Vec<Reply>,
}
pub enum Order {
    Open,
    Close,
    /// True: by force.
    End(u16, bool),
    File(String),
    Pick(isize),
}
pub struct Watch {
    shared: Arc<Mutex<Shared>>,
    ask: Sender<Order>,
}
impl Watch {
    pub fn new(tell: isize, message: u32) -> Watch {
        let (ask, orders) = channel();
        let shared: Arc<Mutex<Shared>> = Default::default();
        let (s, tell) = (shared.clone(), Tell(tell, message));
        thread::spawn(move || run(s, orders, tell));
        Watch { shared, ask }
    }
    pub fn ask(&self, o: Order) {
        let _ = self.ask.send(o);
    }
    pub fn look(&self) -> MutexGuard<'_, Shared> {
        held(&self.shared)
    }
}
fn held(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}
#[derive(Clone, Copy)]
struct Tell(isize, u32);
impl Tell {
    fn now(self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), self.1, WPARAM(0), LPARAM(0)) };
    }
    fn say(self, s: &Mutex<Shared>, r: Reply) {
        held(s).news.push(r);
        self.now()
    }
}

// ---- What Windows says about its programs
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(what: u32, to: *mut c_void, size: u32, used: *mut u32) -> i32;
    fn NtQueryInformationProcess(
        h: HANDLE,
        what: u32,
        to: *mut c_void,
        size: u32,
        used: *mut u32,
    ) -> i32;
}
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    /// Windows uses numbers again. Together with this one it is never another process.
    pub born: u64,
    pub cpu: u64,
    pub mem: u64,
    io: u64,
    session: u32,
    pub name: String,
}
#[cfg(not(target_pointer_width = "64"))]
compile_error!("The places of the numbers below are those of 64-bit Windows.");
pub fn procs() -> Vec<Proc> {
    let mut b = vec![0u64; 1 << 17];
    loop {
        let mut n = 0;
        let r = unsafe {
            NtQuerySystemInformation(5, b.as_mut_ptr().cast(), b.len() as u32 * 8, &mut n)
        };
        // Too small: the list grew.
        if r == 0xC000_0004u32 as i32 && b.len() < 1 << 23 {
            b = vec![0; b.len() * 2];
            continue;
        }
        if r != 0 {
            return vec![];
        }
        break;
    }
    let (base, end) = (b.as_ptr() as usize, b.len() * 8);
    let mut v = vec![];
    let mut at = 0;
    while at + 256 <= end {
        let q = |o: usize| b[(at + o) / 8];
        let next = q(0) as u32 as usize;
        let len = q(56) as u16 as usize / 2;
        let from = (q(64) as usize).wrapping_sub(base);
        let name = if len > 0 && from < end && from + len * 2 <= end {
            String::from_utf16_lossy(unsafe {
                std::slice::from_raw_parts((base + from) as *const u16, len)
            })
        } else {
            String::new()
        };
        v.push(Proc {
            pid: q(80) as u32,
            born: q(32),
            cpu: q(40) + q(48),
            mem: q(8),
            io: q(232) + q(240),
            session: (q(96) >> 32) as u32,
            name,
        });
        if next == 0 {
            break;
        }
        at += next
    }
    v
}
struct Shut(HANDLE);
impl Drop for Shut {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn open(pid: u32, how: PROCESS_ACCESS_RIGHTS) -> Option<Shut> {
    unsafe { OpenProcess(how, false, pid) }.ok().map(Shut)
}
/// When this process began.
pub fn birth(h: HANDLE) -> u64 {
    let h = std::mem::ManuallyDrop::new(Shut(h));
    born(&h)
}
fn born(h: &Shut) -> u64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, c, d] = &mut t;
    let _ = unsafe { GetProcessTimes(h.0, a, b, c, d) };
    (t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64
}
/// When the process with this number began. 0: there is none, or Windows does not say.
pub fn began(pid: u32) -> u64 {
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION).map_or(0, |h| born(&h))
}
/// How long this process has been running.
pub fn age(pid: u32) -> Option<Duration> {
    let b = born(&open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?);
    let n = unsafe { GetSystemTimeAsFileTime() };
    let now = (n.dwHighDateTime as u64) << 32 | n.dwLowDateTime as u64;
    Some(Duration::from_nanos(now.saturating_sub(b) * 100))
}
/// Bytes this process sent and received since it began.
fn net(pid: u32) -> Option<u64> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut b = [0u64; 34];
    // Windows counts this for its own battery page. An older Windows may refuse, then it all lands in "Windows and others".
    let r = unsafe { NtQueryInformationProcess(h.0, 76, b.as_mut_ptr().cast(), 272, &mut 0) };
    (r == 0).then_some(b[11])
}
/// The program file of any process, also one we may not open.
fn file(pid: u32, drives: &[(String, String)]) -> String {
    let p = apps::program(pid);
    if !p.is_empty() {
        return p;
    }
    #[repr(C)]
    struct Ask {
        pid: usize,
        len: u16,
        max: u16,
        to: *mut u16,
    }
    let mut b = [0u16; 1024];
    let mut a = Ask {
        pid: pid as usize,
        len: 0,
        max: 2046,
        to: b.as_mut_ptr(),
    };
    let r = unsafe {
        NtQuerySystemInformation(
            88,
            (&raw mut a).cast(),
            size_of::<Ask>() as u32,
            std::ptr::null_mut(),
        )
    };
    if r != 0 {
        return String::new();
    }
    let p = apps::wide(&b);
    for (letter, long) in drives {
        if let Some(rest) = p.strip_prefix(long).filter(|r| r.starts_with('\\')) {
            return format!("{letter}{rest}");
        }
    }
    String::new()
}
fn drives() -> Vec<(String, String)> {
    ('A'..='Z')
        .filter_map(|c| {
            let mut b = [0u16; 300];
            let d = format!("{c}:");
            let n = unsafe { QueryDosDeviceW(&HSTRING::from(&d), Some(&mut b)) };
            (n > 0).then(|| (d, apps::wide(&b)))
        })
        .collect()
}
/// Tools in the Windows folder that are ordinary programs.
const TOOLS: [&str; 15] = [
    "cmd.exe",
    "powershell.exe",
    "conhost.exe",
    "notepad.exe",
    "write.exe",
    "mspaint.exe",
    "calc.exe",
    "charmap.exe",
    "snippingtool.exe",
    "taskmgr.exe",
    "mmc.exe",
    "regedit.exe",
    "wscript.exe",
    "cscript.exe",
    "systemsettings.exe",
];
fn who(path: &str, exe: &str, session: u32, windows: &str) -> Prog {
    let prog = |name: &str, path: &str, kind| Prog {
        name: name.into(),
        path: path.into(),
        kind,
    };
    if is(path, "quanta.exe") {
        return prog("Quanta", path, Sort::Ours);
    }
    let low = path.to_lowercase();
    if low.contains("\\windows defender\\") {
        return prog("Windows Security", path, Sort::Windows);
    }
    // No file: the core of Windows itself.
    if path.is_empty() && (session == 0 || !exe.ends_with(".exe")) {
        return prog("Windows services", "", Sort::Services);
    }
    if low.starts_with(windows) {
        if is(path, "explorer.exe") {
            return prog("File Explorer", path, Sort::Windows);
        }
        if is(path, "dwm.exe") {
            return prog("Desktop Window Manager", path, Sort::Windows);
        }
        if session == 0 || !TOOLS.iter().any(|t| is(path, t)) {
            return prog("Windows services", "", Sort::Services);
        }
    }
    let name = if path.is_empty() {
        exe.trim_end_matches(".exe").into()
    } else {
        apps::describe(path)
    };
    prog(&name, path, Sort::App)
}

// ---- Graphics and disk
struct Meter {
    query: PDH_HQUERY,
    gpu: PDH_HCOUNTER,
    disk: PDH_HCOUNTER,
}
impl Meter {
    fn new() -> Meter {
        let mut m = Meter {
            query: Default::default(),
            gpu: Default::default(),
            disk: Default::default(),
        };
        unsafe {
            PdhOpenQueryW(None, 0, &mut m.query);
            PdhAddEnglishCounterW(
                m.query,
                w!("\\GPU Engine(*)\\Utilization Percentage"),
                0,
                &mut m.gpu,
            );
            PdhAddEnglishCounterW(
                m.query,
                w!("\\PhysicalDisk(_Total)\\Disk Bytes/sec"),
                0,
                &mut m.disk,
            );
            PdhCollectQueryData(m.query);
        }
        m
    }
    /// How busy each part of the graphics card is with each process, and all disks in MB/s.
    fn look(&self) -> (Vec<(u32, String, f32)>, Option<f32>) {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return (vec![], None);
            }
            let mut v = vec![];
            let (mut size, mut n) = (0, 0);
            PdhGetFormattedCounterArrayW(self.gpu, PDH_FMT_DOUBLE, &mut size, &mut n, None);
            // Room for some more: programs come and go between the two calls.
            size += 4096;
            let mut b = vec![0u64; size as usize / 8 + 1];
            let list = b.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(self.gpu, PDH_FMT_DOUBLE, &mut size, &mut n, Some(list))
                == 0
            {
                for i in std::slice::from_raw_parts(list, n as usize) {
                    let x = i.FmtValue.Anonymous.doubleValue as f32;
                    if i.FmtValue.CStatus > 1 || x < 0.05 {
                        continue;
                    }
                    let s = i.szName.to_string().unwrap_or_default();
                    let mut p = s.splitn(3, '_');
                    if let (Some("pid"), Some(Ok(pid)), Some(part)) =
                        (p.next(), p.next().map(str::parse), p.next())
                    {
                        v.push((pid, part.into(), x))
                    }
                }
            }
            let mut d = PDH_FMT_COUNTERVALUE::default();
            let r = PdhGetFormattedCounterValue(self.disk, PDH_FMT_DOUBLE, None, &mut d);
            let disk = (r == 0 && d.CStatus <= 1).then(|| (d.Anonymous.doubleValue / 1e6) as f32);
            (v, disk)
        }
    }
}
/// Everything that went through the real network cards.
fn cards() -> u64 {
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() {
            return 0;
        }
        let all = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
        let sum = all
            .iter()
            .filter(|c| {
                c.InterfaceAndOperStatusFlags._bitfield & 1 != 0 && c.OperStatus == IfOperStatusUp
            })
            .map(|c| c.InOctets + c.OutOctets)
            .sum();
        FreeMibTable(t.cast());
        sum
    }
}

// ---- One look
struct Was {
    id: u16,
    cpu: u64,
    io: u64,
    net: Option<u64>,
}
struct Eye {
    at: Option<Instant>,
    was: HashMap<(u32, u64), Was>,
    cards: u64,
    load: Load,
    meter: Meter,
    windows: String,
    drives: Vec<(String, String)>,
    cores: f32,
}
impl Eye {
    fn new() -> Eye {
        Eye {
            at: None,
            was: HashMap::new(),
            cards: 0,
            load: Load::default(),
            meter: Meter::new(),
            windows: std::env::var("SystemRoot")
                .unwrap_or("C:\\Windows".into())
                .to_lowercase()
                + "\\",
            drives: drives(),
            cores: thread::available_parallelism().map_or(1.0, |n| n.get() as f32),
        }
    }
    fn name(&self, p: &Proc) -> Prog {
        who(
            &file(p.pid, &self.drives),
            &p.name,
            p.session,
            &self.windows,
        )
    }
    /// None: nothing to compare with yet, or the laptop slept in between.
    fn look(&mut self, s: &Mutex<Shared>) -> Option<(Sample, f32)> {
        let all = procs();
        let secs = self
            .at
            .replace(Instant::now())
            .map(|t| t.elapsed().as_secs_f32());
        let (gpu, disk) = self.meter.look();
        self.load.look();
        let c = cards();
        let wire = c.saturating_sub(std::mem::replace(&mut self.cards, c)) as f32;
        let mut old = std::mem::take(&mut self.was);
        let mut sum: HashMap<u16, (Use, u16)> = HashMap::new();
        let mut ids = HashMap::new();
        for p in all.iter().filter(|p| p.pid != 0) {
            let key = (p.pid, p.born);
            let before = old.remove(&key);
            let id = match &before {
                Some(w) => w.id,
                None => {
                    let n = self.name(p);
                    held(s).book.id(n)
                }
            };
            ids.insert(p.pid, id);
            let net = match &before {
                Some(Was { net: None, .. }) => None,
                _ => net(p.pid),
            };
            // A new one began after the last look, so everything it did counts.
            let (cpu, io, n) = before.map_or((0, 0, 0), |w| (w.cpu, w.io, w.net.unwrap_or(0)));
            let e = sum.entry(id).or_default();
            e.0[CPU] += p.cpu.saturating_sub(cpu) as f32 / 1e5 / self.cores;
            e.0[MEM] += p.mem as f32 / 1048576.0;
            e.0[DISK] += p.io.saturating_sub(io) as f32 / 1e6;
            e.0[NET] += net.map_or(0, |v| v.saturating_sub(n)) as f32 / 1e6;
            e.1 += 1;
            self.was.insert(
                key,
                Was {
                    id,
                    cpu: p.cpu,
                    io: p.io,
                    net,
                },
            );
        }
        let secs = secs.filter(|s| (0.3..60.0).contains(s))?;
        for e in sum.values_mut() {
            for k in [CPU, DISK, NET] {
                e.0[k] /= secs
            }
        }
        // Like Windows: the busiest part of the graphics card counts.
        let (mut parts, mut total): (HashMap<(u16, &str), f32>, HashMap<&str, f32>) =
            Default::default();
        for (pid, part, v) in &gpu {
            *total.entry(part).or_default() += v;
            if let Some(id) = ids.get(pid) {
                *parts.entry((*id, part)).or_default() += v
            }
        }
        for ((id, _), v) in parts {
            if let Some(e) = sum.get_mut(&id) {
                e.0[GPU] = e.0[GPU].max(v.min(100.0))
            }
        }
        let most = |k: usize, sum: &HashMap<u16, (Use, u16)>| -> f32 {
            sum.values().map(|e| e.0[k]).sum()
        };
        let mut shrink = |k: usize, real: f32| {
            let all = most(k, &sum);
            if all > real {
                for e in sum.values_mut() {
                    e.0[k] *= real / all
                }
            }
            real - most(k, &sum)
        };
        // Windows counts reading from its memory and from other programs as disk too. So the sum is made to fit the real disks.
        let disk = disk.unwrap_or(0.0);
        shrink(DISK, disk);
        let wire = wire / 1e6 / secs;
        let rest = shrink(NET, wire);
        if rest > 0.05 {
            let id = held(s).book.id(Prog {
                name: "Windows and others".into(),
                path: String::new(),
                kind: Sort::Rest,
            });
            sum.insert(id, ([0.0, 0.0, 0.0, rest, 0.0], 1));
        }
        let gpu = total.values().fold(0.0f32, |a, b| a.max(*b)).min(100.0);
        Some((
            Sample {
                t: now(),
                all: [
                    self.load.cpu * 100.0,
                    self.load.mem * 100.0,
                    disk,
                    wire,
                    gpu,
                ],
                apps: sum.into_iter().map(|(id, (u, n))| (id, u, n)).collect(),
            },
            secs,
        ))
    }
}

// ---- 30 days
pub const SLOT: u64 = 300_000;
pub const DAY: u64 = 86_400_000;
/// Puts the looks of five minutes together: for each meter its highest 20 seconds, and who used it then.
#[derive(Default)]
struct Feed {
    slot: u64,
    secs: f32,
    all: Use,
    apps: HashMap<u16, Use>,
    best: [Option<(f32, Vec<(u16, f32)>)>; 5],
}
impl Feed {
    fn add(&mut self, s: &Sample, secs: f32) -> Option<Sample> {
        let slot = s.t / SLOT;
        let done = (slot != self.slot).then(|| self.finish()).flatten();
        self.slot = slot;
        self.secs += secs;
        for k in 0..5 {
            self.all[k] += s.all[k] * secs
        }
        for (id, u, _) in &s.apps {
            let e = self.apps.entry(*id).or_default();
            for k in 0..5 {
                e[k] += u[k] * secs
            }
        }
        if self.secs >= 18.0 {
            self.turn()
        }
        done
    }
    fn turn(&mut self) {
        let (secs, all) = (
            std::mem::take(&mut self.secs),
            std::mem::take(&mut self.all),
        );
        let apps = std::mem::take(&mut self.apps);
        for k in 0..5 {
            let v = all[k] / secs;
            if self.best[k].as_ref().is_some_and(|b| b.0 >= v) {
                continue;
            }
            let least = [0.05, 10.0, 0.1, 0.1, 0.5][k];
            let mut top: Vec<_> = apps
                .iter()
                .map(|(id, u)| (*id, u[k] / secs))
                .filter(|a| a.1 >= least)
                .collect();
            top.sort_by(|a, b| b.1.total_cmp(&a.1));
            top.truncate(8);
            self.best[k] = Some((v, top))
        }
    }
    fn finish(&mut self) -> Option<Sample> {
        if self.secs > 0.0 {
            self.turn()
        }
        let best = std::mem::take(&mut self.best);
        let mut all = Use::default();
        let mut apps: HashMap<u16, Use> = HashMap::new();
        for (k, b) in best.into_iter().enumerate() {
            let (v, top) = b?;
            all[k] = v;
            for (id, v) in top {
                apps.entry(id).or_default()[k] = v
            }
        }
        Some(Sample {
            t: self.slot * SLOT,
            all,
            apps: apps.into_iter().map(|(id, u)| (id, u, 1)).collect(),
        })
    }
}
/// How the numbers are stored: percent in hundredths, memory in MB, disk and network in tenths of MB/s.
const FINE: Use = [100.0, 1.0, 10.0, 10.0, 100.0];
const MARK: u8 = 0x51;
fn check(b: &[u8]) -> u32 {
    b.iter().fold(0x811C_9DC5, |h, x| {
        (h ^ *x as u32).wrapping_mul(0x0100_0193)
    })
}
/// One piece of the file: mark, sort, length, content, check number. Half a piece after a power cut is found and left out.
fn piece(sort: u8, body: &[u8], to: &mut Vec<u8>) {
    let from = to.len();
    to.extend([MARK, sort]);
    to.extend((body.len() as u16).to_le_bytes());
    to.extend(body);
    let c = check(&to[from..]);
    to.extend(c.to_le_bytes())
}
fn line_piece(s: &Sample, to: &mut Vec<u8>) {
    let mut b = s.t.to_le_bytes().to_vec();
    let nums = |u: &Use, total: bool, b: &mut Vec<u8>| {
        for k in 0..5 {
            let f = if total && k == MEM { 100.0 } else { FINE[k] };
            b.extend(((u[k] * f).round() as u16).to_le_bytes())
        }
    };
    nums(&s.all, true, &mut b);
    for (id, u, _) in &s.apps {
        b.extend(id.to_le_bytes());
        nums(u, false, &mut b)
    }
    piece(1, &b, to)
}
fn prog_piece(id: u16, p: &Prog, to: &mut Vec<u8>) {
    let mut b = id.to_le_bytes().to_vec();
    b.push(p.kind as u8);
    b.extend(format!("{}\n{}", p.name, p.path).bytes().take(60_000));
    piece(2, &b, to)
}
/// Reads what is whole. The last value is false when something was damaged.
fn read(b: &[u8]) -> (Vec<Sample>, Vec<(u16, Prog)>, bool) {
    let (mut lines, mut progs, mut good, mut at) = (vec![], vec![], true, 0);
    let two = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    while at < b.len() {
        let rest = &b[at..];
        let long = if rest.len() >= 8 && rest[0] == MARK {
            4 + two(rest, 2) as usize
        } else {
            usize::MAX
        };
        let whole = long < rest.len().saturating_sub(3)
            && check(&rest[..long]).to_le_bytes() == rest[long..long + 4];
        if !whole {
            good = false;
            at += 1;
            continue;
        }
        let body = &rest[4..long];
        at += long + 4;
        match rest[1] {
            1 if body.len() >= 18 && (body.len() - 18) % 12 == 0 => {
                let nums = |i: usize, total: bool| {
                    std::array::from_fn(|k| {
                        let f = if total && k == MEM { 100.0 } else { FINE[k] };
                        two(body, i + 2 * k) as f32 / f
                    })
                };
                lines.push(Sample {
                    t: u64::from_le_bytes(body[..8].try_into().unwrap()),
                    all: nums(8, true),
                    apps: (18..body.len())
                        .step_by(12)
                        .map(|i| (two(body, i), nums(i + 2, false), 1))
                        .collect(),
                })
            }
            2 if body.len() > 3 => {
                let t = String::from_utf8_lossy(&body[3..]).into_owned();
                let (name, path) = t.split_once('\n').unwrap_or((&t, ""));
                progs.push((
                    two(body, 0),
                    Prog {
                        name: name.into(),
                        path: path.into(),
                        kind: [
                            Sort::App,
                            Sort::Windows,
                            Sort::Services,
                            Sort::Ours,
                            Sort::Rest,
                        ][body[2].min(4) as usize],
                    },
                ))
            }
            _ => good = false,
        }
    }
    (lines, progs, good)
}
struct Store {
    path: PathBuf,
    tidied: u64,
}
impl Store {
    /// Reads the file, and writes it again without what is older than 30 days or damaged.
    fn open(path: PathBuf, book: &mut Book) -> Store {
        let mut s = Store { path, tidied: 0 };
        let (_, progs, _) = read(&fs::read(&s.path).unwrap_or_default());
        for (i, p) in progs {
            book.set(i, p)
        }
        s.tidy(book);
        s
    }
    fn lines(&self) -> Vec<Sample> {
        let from = now() - 30 * DAY;
        let (mut v, _, _) = read(&fs::read(&self.path).unwrap_or_default());
        v.retain(|l| l.t >= from && l.t <= now() + SLOT);
        // The clock of the laptop may have been put back.
        v.sort_by_key(|l| l.t);
        v
    }
    fn tidy(&mut self, book: &Book) {
        self.tidied = now();
        let Ok(b) = fs::read(&self.path) else { return };
        let (lines, _, good) = read(&b);
        let mut from = now() - 30 * DAY;
        // Everything too old at once: the clock is wrong. Old lines are not shown anyway.
        // shortcut: a clock that stays wrong for more than a day still clears them.
        if !lines.iter().any(|l| l.t >= from) {
            from = 0
        }
        if good && lines.iter().all(|l| l.t >= from) {
            return;
        }
        let mut out = vec![];
        for (i, p) in book.all.iter().enumerate() {
            prog_piece(i as u16, p, &mut out)
        }
        for l in lines.iter().filter(|l| l.t >= from) {
            line_piece(l, &mut out)
        }
        let _ = crate::bits::save_to(&self.path, out);
    }
    fn add(&mut self, l: &Sample, book: &mut Book) {
        if now() > self.tidied + DAY {
            self.tidy(book)
        }
        let mut out = vec![];
        let new = std::mem::take(&mut book.new);
        for i in &new {
            prog_piece(*i, &book.all[*i as usize], &mut out)
        }
        line_piece(l, &mut out);
        let ok = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| f.write_all(&out));
        // The disk is full: the names go with the next line.
        if ok.is_err() {
            book.new = new
        }
    }
}

// ---- Its thread
fn run(s: Arc<Mutex<Shared>>, orders: Receiver<Order>, tell: Tell) {
    let mut store = Store::open(safety::mine().join("tasks.bin"), &mut held(&s).book);
    let (mut eye, mut feed) = (Eye::new(), Feed::default());
    let (mut open, mut next) = (false, Instant::now());
    loop {
        match orders.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Order::Open) => {
                open = true;
                let past = store.lines();
                held(&s).past = past;
                next = Instant::now()
            }
            Ok(Order::Close) => {
                open = false;
                held(&s).past = vec![]
            }
            Ok(Order::End(id, force)) => {
                let live: Vec<(u32, u64)> = eye
                    .was
                    .iter()
                    .filter(|w| w.1.id == id && w.0.0 != std::process::id())
                    .map(|w| *w.0)
                    .collect();
                let s = s.clone();
                thread::spawn(move || {
                    let r = end(id, live, force);
                    tell.say(&s, r)
                });
            }
            Ok(Order::File(f)) => {
                let s = s.clone();
                let (windows, drives) = (eye.windows.clone(), eye.drives.clone());
                thread::spawn(move || {
                    let mut ids = vec![];
                    let all = holders(&f);
                    let hidden = all.is_empty() && locked(&f);
                    for p in all {
                        // Those in session 0 are services.
                        let mut session = 0;
                        let _ = unsafe {
                            windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(
                                p,
                                &mut session,
                            )
                        };
                        let path = file(p, &drives);
                        let id = held(&s).book.id(who(&path, "", session, &windows));
                        if !ids.contains(&id) {
                            ids.push(id)
                        }
                    }
                    tell.say(&s, Reply::Holders(f, ids, hidden))
                });
            }
            Ok(Order::Pick(owner)) => {
                let s = s.clone();
                thread::spawn(move || {
                    let f = pick(owner, false).unwrap_or_default();
                    tell.say(&s, Reply::Picked(f))
                });
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if next > Instant::now() {
            continue;
        }
        next = Instant::now() + Duration::from_secs(if open { 1 } else { 20 });
        let Some((l, secs)) = eye.look(&s) else {
            continue;
        };
        if let Some(line) = feed.add(&l, secs) {
            let mut s = held(&s);
            store.add(&line, &mut s.book);
            if open {
                s.past.push(line)
            }
        }
        let mut s = held(&s);
        let from = l.t - 62_000;
        s.log.push_back(l);
        while s.log.front().is_some_and(|x| x.t < from) {
            s.log.pop_front();
        }
        drop(s);
        if open {
            tell.now()
        }
    }
}

// ---- Ending a program
fn alive(all: &[(u32, u64)]) -> bool {
    all.iter().any(|(pid, b)| {
        open(
            *pid,
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
        )
        .is_some_and(|h| born(&h) == *b && unsafe { WaitForSingleObject(h.0, 0) } == WAIT_TIMEOUT)
    })
}
fn wait_gone(all: &[(u32, u64)], secs: u64) -> bool {
    let t = Instant::now();
    while alive(all) {
        if t.elapsed().as_secs() >= secs {
            return false;
        }
        thread::sleep(Duration::from_millis(100))
    }
    true
}
fn windows_of(all: &[(u32, u64)]) -> Vec<HWND> {
    let pids: HashSet<u32> = all.iter().map(|a| a.0).collect();
    apps::windows()
        .into_iter()
        .filter(|h| pids.contains(&apps::owner(*h)))
        .collect()
}
/// Asks a program to close, like its own X does. Only `force` ends it without asking.
fn end(id: u16, all: Vec<(u32, u64)>, force: bool) -> Reply {
    let again = all.iter().find_map(|(pid, _)| {
        let h = open(*pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let (mut n, mut b) = (200, [0u16; 200]);
        let r = unsafe { GetApplicationUserModelId(h.0, &mut n, Some(PWSTR(b.as_mut_ptr()))) };
        r.is_ok()
            .then(|| format!("shell:AppsFolder\\{}", apps::wide(&b)))
    });
    let wins = windows_of(&all);
    let again = again.or_else(|| {
        let p = apps::owner(*wins.first()?);
        Some(apps::program(p)).filter(|p| !p.is_empty())
    });
    if !force {
        if wins.is_empty() {
            return if alive(&all) {
                Reply::Silent(id)
            } else {
                Reply::Ended(id, None)
            };
        }
        let mut told = false;
        for h in &wins {
            told |= unsafe { PostMessageW(Some(*h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
        }
        if !told {
            return Reply::Denied(id);
        }
        return if wait_gone(&all, 5) {
            Reply::Ended(id, again)
        } else {
            Reply::Still(id, !windows_of(&all).is_empty())
        };
    }
    if apps::program(all.first().map_or(0, |a| a.0))
        .to_lowercase()
        .ends_with("\\explorer.exe")
    {
        let done = restart(&all);
        safety::bring_shell();
        return if done {
            Reply::Fresh(id)
        } else {
            Reply::Denied(id)
        };
    }
    let mut ended = false;
    for (pid, b) in &all {
        let Some(h) = open(*pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION) else {
            continue;
        };
        // Never another process that got the same number, and never one that Windows itself stops for.
        let mut vital = true.into();
        let _ = unsafe { IsProcessCritical(h.0, &mut vital) };
        if born(&h) == *b && !vital.as_bool() {
            ended |= unsafe { TerminateProcess(h.0, 1) }.is_ok()
        }
    }
    if wait_gone(&all, 3) && ended {
        Reply::Ended(id, again)
    } else {
        Reply::Denied(id)
    }
}

/// Windows' own way to restart File Explorer: it closes its windows, and saves how you set the taskbar.
fn restart(all: &[(u32, u64)]) -> bool {
    unsafe {
        let (mut s, mut key) = (0, [0u16; 33]);
        if RmStartSession(&mut s, None, PWSTR(key.as_mut_ptr())).is_err() {
            return false;
        }
        let who: Vec<_> = all
            .iter()
            .map(|(pid, born)| RM_UNIQUE_PROCESS {
                dwProcessId: *pid,
                ProcessStartTime: FILETIME {
                    dwLowDateTime: *born as u32,
                    dwHighDateTime: (*born >> 32) as u32,
                },
            })
            .collect();
        let done = RmRegisterResources(s, None, Some(&who), None).is_ok()
            && RmShutdown(s, RmForceShutdown.0 as u32, None).is_ok();
        let _ = RmRestart(s, None, None);
        let _ = RmEndSession(s);
        done
    }
}

// ---- Who holds a file
/// Opens it for nobody else for a moment. That only works when nobody has it open.
fn locked(f: &str) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    let r = fs::OpenOptions::new().read(true).share_mode(0).open(f);
    r.is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32))
}
fn holders(f: &str) -> Vec<u32> {
    unsafe {
        let (mut s, mut key) = (0, [0u16; 33]);
        if RmStartSession(&mut s, None, PWSTR(key.as_mut_ptr())).is_err() {
            return vec![];
        }
        let f = HSTRING::from(f);
        let mut v = vec![];
        if RmRegisterResources(s, Some(&[PCWSTR(f.as_ptr())]), None, None).is_ok() {
            let (mut need, mut why) = (0, 0);
            for _ in 0..5 {
                let mut n = need + 4;
                let mut list = vec![RM_PROCESS_INFO::default(); n as usize];
                let r = RmGetList(s, &mut need, &mut n, Some(list.as_mut_ptr()), &mut why);
                if r.is_ok() {
                    v = list[..n as usize]
                        .iter()
                        .map(|p| p.Process.dwProcessId)
                        .collect();
                }
                if r != ERROR_MORE_DATA {
                    break;
                }
            }
        }
        let _ = RmEndSession(s);
        v
    }
}
/// The window to choose a file runs in a program of its own: it loads a lot, and that goes away with it.
/// `many`: for the converter, one file in each line.
pub fn pick(owner: isize, many: bool) -> Option<String> {
    ask_for(owner, if many { "many" } else { "" })
}
pub fn pick_folder(owner: isize) -> Option<String> {
    ask_for(owner, "folder")
}
fn ask_for(owner: isize, how: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let o = std::process::Command::new(std::env::current_exe().ok()?)
        .args(["pick", &std::process::id().to_string(), &owner.to_string()])
        .arg(how)
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    String::from_utf8(o.stdout).ok().filter(|f| !f.is_empty())
}
/// That program.
/// `how`: "many" for the converter, "folder", or nothing: one file.
pub fn choose(owner: isize, how: &str) -> Option<String> {
    let (many, folder) = (how == "many", how == "folder");
    use windows::Win32::{
        System::Com::*,
        UI::Shell::{Common::COMDLG_FILTERSPEC, *},
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let mut how = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_DONTADDTORECENT;
        if many {
            how |= FOS_ALLOWMULTISELECT;
            let _ = d.SetTitle(w!("Choose files to convert"));
            let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("PDF, Office, text, pictures, video and sound"),
                pszSpec: w!(
                    "*.pdf;*.doc;*.docx;*.ppt;*.pptx;*.xls;*.xlsx;*.txt;*.md;*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif;*.tif;*.tiff;*.svg;*.mp4;*.mov;*.mkv;*.avi;*.webm;*.wmv;*.mp3;*.wav;*.m4a;*.flac;*.wma"
                ),
            }]);
        } else {
            let _ = d.SetTitle(w!("Choose a file to see what is using it"));
        }
        if folder {
            how = FOS_FORCEFILESYSTEM | FOS_PICKFOLDERS | FOS_DONTADDTORECENT;
            let _ = d.SetTitle(w!("Choose where to save it"));
        }
        let _ = d.SetOptions(how);
        d.Show(Some(HWND(owner as *mut _))).ok()?;
        let all = d.GetResults().ok()?;
        let mut v = vec![];
        for i in 0..all.GetCount().ok()? {
            let p = all
                .GetItemAt(i)
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?;
            v.extend(p.to_string().ok());
            CoTaskMemFree(Some(p.0.cast()));
        }
        Some(v.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prog(n: &str) -> Prog {
        Prog {
            name: n.into(),
            path: format!("C:\\nowhere\\{n}.exe"),
            kind: Sort::App,
        }
    }
    #[test]
    fn five_minutes() {
        let mut f = Feed::default();
        let look = |i: u64, cpu: f32| Sample {
            t: SLOT * 10 + i * 20_000,
            all: [cpu, 60.0, 1.0, 0.0, 0.0],
            apps: vec![(1, [cpu, 500.0, 1.0, 0.0, 0.0], 1), (2, [0.0; 5], 1)],
        };
        assert!(f.add(&look(0, 10.0), 20.0).is_none());
        assert!(f.add(&look(1, 90.0), 20.0).is_none());
        // Twenty looks of one second are as good as one of twenty.
        for _ in 0..20 {
            assert!(f.add(&look(2, 30.0), 1.0).is_none())
        }
        let l = f.add(&look(15, 5.0), 20.0).unwrap();
        assert_eq!((l.t, l.all[CPU], l.all[MEM]), (SLOT * 10, 90.0, 60.0));
        assert_eq!(l.apps, [(1, [90.0, 500.0, 1.0, 0.0, 0.0], 1)]);
        // After a sleep the next five minutes begin empty.
        let l = f.add(&look(90, 1.0), 20.0).unwrap();
        assert_eq!((l.t, l.all[CPU]), (SLOT * 11, 5.0));
    }
    #[test]
    fn history_file() {
        let path = std::env::temp_dir().join(format!("quanta-tasks-{}.bin", std::process::id()));
        let mut book = Book::default();
        let mut s = Store::open(path.clone(), &mut book);
        let id = book.id(prog("Editor"));
        assert_eq!(book.id(prog("EDITOR")), id);
        let line = |t: u64| Sample {
            t,
            all: [12.5, 61.0, 900.5, 0.3, 99.0],
            apps: vec![(id, [12.5, 1340.0, 900.5, 0.3, 99.0], 1)],
        };
        let t = now() / SLOT * SLOT;
        for l in [line(t - 31 * DAY), line(t - DAY), line(t - SLOT)] {
            s.add(&l, &mut book)
        }
        assert_eq!(s.lines(), [line(t - DAY), line(t - SLOT)]);
        // The power went away in the middle of a line.
        let whole = fs::read(&path).unwrap();
        fs::write(&path, &whole[..whole.len() - 7]).unwrap();
        let mut book = Book::default();
        let mut s = Store::open(path.clone(), &mut book);
        assert_eq!(book.all, [prog("Editor")]);
        s.add(&line(t), &mut book);
        assert_eq!(s.lines(), [line(t - DAY), line(t)]);
        let (all, _, good) = read(&fs::read(&path).unwrap());
        assert!(good && all.len() == 2, "too old and damaged lines are gone");
        fs::remove_file(&path).unwrap();
        Store::open(path.clone(), &mut book).add(&line(t - 31 * DAY), &mut book);
        let s = Store::open(path.clone(), &mut book);
        let kept = read(&fs::read(&path).unwrap()).0.len();
        assert!(kept == 1 && s.lines().is_empty(), "a wrong clock clears nothing");
        fs::remove_file(path).unwrap()
    }
    #[test]
    fn names() {
        let w = "c:\\windows\\";
        let n = |p: &str, s| who(p, "x.exe", s, w);
        assert_eq!(n("C:\\Windows\\explorer.exe", 1).name, "File Explorer");
        assert!(n("C:\\Windows\\explorer.exe", 1).can_end());
        assert!(!n("C:\\Windows\\System32\\svchost.exe", 1).can_end());
        assert!(!n("C:\\Windows\\System32\\dwm.exe", 1).can_end());
        assert!(!n("", 0).can_end());
        assert!(n("C:\\Windows\\System32\\cmd.exe", 1).can_end());
        assert_eq!(n("D:\\a\\quanta.exe", 1).kind, Sort::Ours);
    }
    #[test]
    fn looks_at_this_laptop() {
        let me = std::process::id();
        let all = procs();
        let p = all.iter().find(|p| p.pid == me).unwrap();
        assert!(p.name.ends_with(".exe") && p.mem > 100_000);
        let h = open(me, PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
        assert_eq!(born(&h), p.born);
        assert!(alive(&[(me, p.born)]) && !alive(&[(me, p.born + 1)]));
        let s: Mutex<Shared> = Default::default();
        let mut e = Eye::new();
        assert!(e.look(&s).is_none());
        // The first look also reads the names of all programs, and that takes a while.
        e.look(&s);
        // One core, busy.
        let t = Instant::now();
        while t.elapsed().as_millis() < 700 {
            std::hint::black_box(0);
        }
        let l = e.look(&s).unwrap().0;
        let id = e.was[&(me, p.born)].id;
        let mine = l.of(id).unwrap().1[CPU] * e.cores;
        assert!(mine > 60.0, "{mine}");
        assert!((1.0..100.0).contains(&l.all[MEM]) && l.apps.len() > 5);
    }
    #[test]
    fn ends_only_the_right_one() {
        // `timeout` needs a console, `ping` does not.
        let mut c = std::process::Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let b = born(&open(c.id(), PROCESS_QUERY_LIMITED_INFORMATION).unwrap());
        assert!(matches!(end(1, vec![(c.id(), b)], false), Reply::Silent(1)));
        assert!(matches!(
            end(1, vec![(c.id(), b + 1)], true),
            Reply::Denied(1)
        ));
        assert!(c.try_wait().unwrap().is_none());
        assert!(matches!(
            end(1, vec![(c.id(), b)], true),
            Reply::Ended(1, _)
        ));
        assert!(c.try_wait().unwrap().is_some());
    }
    /// Only by hand: it restarts the Windows desktop that runs now.
    #[test]
    #[ignore]
    fn restarts_windows_desktop() {
        let shell = || safety::pid(unsafe { GetShellWindow() });
        let old = shell();
        let b = born(&open(old, PROCESS_QUERY_LIMITED_INFORMATION).unwrap());
        assert!(restart(&[(old, b)]));
        safety::bring_shell();
        assert!(!safety::missing() && shell() != old)
    }
    #[test]
    fn finds_who_holds_a_file() {
        let f = std::env::temp_dir().join(format!("quanta-held-{}.txt", std::process::id()));
        fs::write(&f, "x").unwrap();
        let name = f.to_string_lossy().into_owned();
        assert!(holders(&name).is_empty());
        let open = fs::File::open(&f).unwrap();
        assert_eq!(holders(&name), [std::process::id()]);
        assert!(locked(&name));
        drop(open);
        assert!(!locked(&name));
        fs::remove_file(f).unwrap()
    }
}
