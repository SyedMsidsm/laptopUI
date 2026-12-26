//! Word, Excel and PowerPoint do the work for their own files, hidden and with macros off.
use crate::convert::{Res, say};
use std::{
    path::Path,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::*,
            ProcessStatus::EnumProcesses,
            Threading::*,
            Variant::{VARIANT, VT_ERROR},
        },
        UI::WindowsAndMessaging::{FindWindowExW, IsWindowVisible},
    },
    core::*,
};

#[derive(Clone, Copy, PartialEq)]
pub enum App {
    Word,
    Excel,
    Point,
}
impl App {
    fn id(self) -> &'static str {
        match self {
            App::Word => "Word.Application",
            App::Excel => "Excel.Application",
            App::Point => "PowerPoint.Application",
        }
    }
    fn exe(self) -> &'static str {
        match self {
            App::Word => "winword.exe",
            App::Excel => "excel.exe",
            App::Point => "powerpnt.exe",
        }
    }
    fn name(self) -> &'static str {
        match self {
            App::Word => "Word",
            App::Excel => "Excel",
            App::Point => "PowerPoint",
        }
    }
    fn class(self) -> Result<GUID> {
        unsafe { CLSIDFromProgID(&HSTRING::from(self.id())) }
    }
    pub fn there(self) -> bool {
        self.class().is_ok()
    }
}
/// The hidden program that belongs to this helper, so it can be ended when it hangs.
static MINE: AtomicU32 = AtomicU32::new(0);
/// You opened a file of yours meanwhile, and Windows gave it to the hidden program. A question that hangs is another kind of window.
fn yours(id: u32) -> bool {
    [w!("OpusApp"), w!("XLMAIN"), w!("PPTFrameClass")]
        .into_iter()
        .any(|class| {
            let mut last = None;
            while let Ok(h) = unsafe { FindWindowExW(None, last, class, None) } {
                if crate::safety::pid(h) == id && unsafe { IsWindowVisible(h) }.as_bool() {
                    return true;
                }
                last = Some(h)
            }
            false
        })
}
/// Ends the hidden Office program that was started here. Never one you use yourself.
pub fn kill() {
    let id = MINE.swap(0, SeqCst);
    if id != 0 && !yours(id) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, id) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }
}
fn running(exe: &str) -> Vec<u32> {
    let (mut all, mut n) = (vec![0u32; 4096], 0);
    unsafe {
        let _ = EnumProcesses(all.as_mut_ptr(), 4096 * 4, &mut n);
    }
    all.truncate(n as usize / 4);
    all.retain(|id| unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, *id) else {
            return false;
        };
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        ok.is_ok()
            && String::from_utf16_lossy(&b[..n as usize])
                .to_lowercase()
                .ends_with(exe)
    });
    all
}

// ---- Talking to it by name
struct Thing(IDispatch);
/// How a place in the list of wishes stays empty.
fn not_given() -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        let i = &mut *v.Anonymous.Anonymous;
        i.vt = VT_ERROR;
        i.Anonymous.scode = DISP_E_PARAMNOTFOUND.0
    }
    v
}
impl Thing {
    fn ask(&self, name: &str, how: DISPATCH_FLAGS, args: &[VARIANT]) -> Result<VARIANT> {
        let n = HSTRING::from(name);
        let mut id = 0;
        let mut back: Vec<VARIANT> = args.iter().rev().cloned().collect();
        // Windows calls this DISPID_PROPERTYPUT.
        let mut put = -3;
        let p = DISPPARAMS {
            rgvarg: back.as_mut_ptr().cast(),
            cArgs: back.len() as u32,
            rgdispidNamedArgs: if how == DISPATCH_PROPERTYPUT {
                &mut put
            } else {
                std::ptr::null_mut()
            },
            cNamedArgs: (how == DISPATCH_PROPERTYPUT) as u32,
        };
        // Right after it starts, Office is often busy for a moment.
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let mut out = VARIANT::default();
            let r = unsafe {
                self.0
                    .GetIDsOfNames(&GUID::zeroed(), &PCWSTR(n.as_ptr()), 1, 0, &mut id)
                    .and_then(|()| {
                        let o = Some(&mut out as *mut VARIANT as *mut _);
                        self.0
                            .Invoke(id, &GUID::zeroed(), 0, how, &p, o, None, None)
                    })
            };
            match r {
                Ok(()) => return Ok(out),
                Err(e)
                    if matches!(e.code(), RPC_E_CALL_REJECTED | RPC_E_SERVERCALL_RETRYLATER)
                        && Instant::now() < end =>
                {
                    std::thread::sleep(Duration::from_millis(150))
                }
                Err(e) => return Err(e),
            }
        }
    }
    fn call(&self, name: &str, args: &[VARIANT]) -> Result<VARIANT> {
        self.ask(name, DISPATCH_METHOD, args)
    }
    fn set(&self, name: &str, v: impl Into<VARIANT>) -> Result<()> {
        self.ask(name, DISPATCH_PROPERTYPUT, &[v.into()])
            .map(|_| ())
    }
    fn get(&self, name: &str) -> Result<VARIANT> {
        self.ask(name, DISPATCH_PROPERTYGET, &[])
    }
    fn part(&self, name: &str) -> Result<Thing> {
        thing(self.get(name)?)
    }
}
fn thing(v: VARIANT) -> Result<Thing> {
    Ok(Thing(IDispatch::try_from(&v)?))
}
fn s(p: &Path) -> VARIANT {
    VARIANT::from(BSTR::from(p.to_string_lossy().as_ref()))
}

/// Saves `from` as `to`: a PDF, or with `modern` the newer Word or PowerPoint file.
pub fn save(app: App, from: &Path, to: &Path, modern: bool) -> Res<()> {
    let class = app
        .class()
        .map_err(|_| say(&format!("This needs {} on your laptop", app.name())))?;
    // A new file that is packed the old way is locked with a password.
    let mut b = [0; 4];
    let _ = std::io::Read::read(&mut std::fs::File::open(from)?, &mut b);
    let new = from
        .extension()
        .is_some_and(|e| e.to_string_lossy().ends_with(['x', 'X']));
    if new && b == [0xD0, 0xCF, 0x11, 0xE0] {
        return Err(say("This file has a password"));
    }
    let before = running(app.exe());
    let r = work(app, class, &before, from, to, modern);
    MINE.store(0, SeqCst);
    r.map_err(|e| {
        let t = e.message().to_lowercase();
        say(&if t.contains("password") {
            "This file has a password".into()
        } else {
            let maybe = if new { "" } else { ". Maybe it has a password" };
            format!("{} could not open this file{maybe}", app.name())
        })
    })?;
    if to.exists() {
        Ok(())
    } else {
        Err(say(&format!("{} saved nothing", app.name())))
    }
}
fn work(app: App, class: GUID, before: &[u32], from: &Path, to: &Path, modern: bool) -> Result<()> {
    let o = Thing(unsafe { CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER)? });
    let new: Vec<u32> = running(app.exe())
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    // PowerPoint is only one program, so it may be the one you are using.
    let shared = app == App::Point && !before.is_empty();
    if let ([id], false) = (&new[..], shared) {
        let id = *id;
        MINE.store(id, SeqCst);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(300));
            if MINE.load(SeqCst) == id {
                kill()
            }
        });
    }
    let macros = o.get("AutomationSecurity").ok();
    let r = (|| {
        // 3: no macros at all. When that can't be set, the file stays closed.
        o.set("AutomationSecurity", 3)?;
        if !shared {
            o.set("DisplayAlerts", if app == App::Point { 1 } else { 0 })?
        }
        let (yes, no, x) = (VARIANT::from(true), VARIANT::from(false), not_given());
        // A wrong password on purpose: locked files then fail at once and don't ask.
        let pw = VARIANT::from(BSTR::from("quanta"));
        match app {
            App::Word => {
                let mut a = vec![
                    s(from),
                    no.clone(),
                    yes.clone(),
                    no.clone(),
                    pw.clone(),
                    pw.clone(),
                    no.clone(),
                    pw.clone(),
                    pw,
                ];
                a.extend([x.clone(), x.clone(), no.clone(), no.clone(), x, yes]);
                let d = thing(o.part("Documents")?.call("Open", &a)?)?;
                let r = if modern {
                    d.call("SaveAs2", &[s(to), 16.into()])
                } else {
                    d.call("ExportAsFixedFormat", &[s(to), 17.into(), no])
                };
                let _ = d.call("Close", &[0.into()]);
                r?
            }
            App::Excel => {
                let a = [
                    s(from),
                    0.into(),
                    yes,
                    x.clone(),
                    pw.clone(),
                    pw,
                    true.into(),
                ];
                let d = thing(o.part("Workbooks")?.call("Open", &a)?)?;
                let r = d.call("ExportAsFixedFormat", &[0.into(), s(to)]);
                let _ = d.call("Close", &[no]);
                r?
            }
            App::Point => {
                let d = thing(
                    o.part("Presentations")?
                        .call("Open", &[s(from), (-1).into(), 0.into(), 0.into()])?,
                )?;
                let r = d.call("SaveAs", &[s(to), if modern { 24 } else { 32 }.into()]);
                let _ = d.call("Close", &[]);
                r?
            }
        };
        Ok(())
    })();
    let all = match app {
        App::Word => "Documents",
        App::Excel => "Workbooks",
        App::Point => "Presentations",
    };
    // While you type in a cell, Excel does not even answer how many are open.
    let count = o.part(all).and_then(|p| i32::try_from(&p.get("Count")?));
    if shared || count != Ok(0) && new.iter().any(|p| yours(*p)) {
        if let Some(m) = macros {
            let _ = o.set("AutomationSecurity", m);
        }
        if !shared {
            // Started by another program, Word asks nothing by itself. Now it must ask before your file is lost: this is "all" in each of them.
            let all = match app {
                App::Word => -1,
                App::Excel => 1,
                App::Point => 2,
            };
            let _ = o.set("DisplayAlerts", all);
        }
        // Without this Excel would end when nobody talks to it any more.
        let _ = o.set("UserControl", true);
    } else {
        let _ = o.call("Quit", &[]);
    }
    r
}
