//! Your choices in one small file, whether Quanta starts with Windows, and what you can make on your desktop.
use crate::{apps::wide, bits, weather::City};
use std::{env, fs, path::PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::*, Diagnostics::ToolHelp::*, Registry::*, TaskScheduler::*, Variant::VARIANT,
        },
    },
    core::*,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Start finds every file name, not only your own.
    pub whole: bool,
    pub city: Option<City>,
    /// You have seen the first start card.
    pub met: bool,
    /// How big the pictures in Folders are, 0 to 2, and what they are sorted by, 0 to 3.
    pub size: u8,
    pub sort: u8,
    /// Quanta shows new notifications as its own small cards.
    pub cards: bool,
    /// The lock page with stars, and green in Windows' own windows.
    pub lock: bool,
    pub green: bool,
    /// Start shows the files you opened last.
    pub recent: bool,
    /// Films of the screen take the laptop's sound and your microphone.
    pub sound: bool,
    pub mic: bool,
    /// What moves behind the desktop, its place in scene::NAMES. It follows the time of day, and stands still on battery.
    pub scene: u8,
    pub follow: bool,
    pub rest: bool,
    /// The live cards on your desktop: NASA, GitHub and the news.
    pub live: [bool; 3],
}
pub const SIZES: [&str; 3] = ["Large icons", "Medium icons", "Small icons"];
pub const SORTS: [&str; 4] = ["Name", "Date", "Type", "Size"];
impl Settings {
    fn text(&self) -> String {
        let mut s = format!("search {}\n", if self.whole { "all" } else { "own" });
        if let Some(c) = &self.city {
            s += &format!("city\t{}\t{}\t{}\t{}\n", c.name, c.land, c.lat, c.lon)
        }
        if self.met {
            s += "met\n"
        }
        for (on, name) in [
            (self.cards, "cards"),
            (self.lock, "lock"),
            (self.green, "green"),
            (!self.recent, "no recent"),
            (!self.sound, "no sound"),
            (self.mic, "mic"),
            (!self.follow, "no follow"),
            (!self.rest, "no rest"),
            (!self.live[0], "no nasa"),
            (!self.live[1], "no github"),
            (!self.live[2], "no news"),
        ] {
            if on {
                s += &format!("{name}\n")
            }
        }
        s + &format!("size\t{}\nsort\t{}\nscene\t{}\n", self.size, self.sort, self.scene)
    }
    fn parse(s: &str) -> Settings {
        let mut x = Settings {
            whole: true,
            city: None,
            met: false,
            size: 1,
            sort: 0,
            cards: false,
            lock: false,
            green: false,
            recent: true,
            sound: true,
            mic: false,
            scene: 0,
            follow: true,
            rest: true,
            live: [true; 3],
        };
        let small =
            |v: &str, most: usize, d| v.parse().ok().filter(|n| (*n as usize) < most).unwrap_or(d);
        for l in s.lines() {
            match l.split('\t').collect::<Vec<_>>()[..] {
                ["search own"] => x.whole = false,
                ["city", name, land, lat, lon] => {
                    if let (Ok(lat), Ok(lon)) = (lat.parse(), lon.parse()) {
                        x.city = City::new(name, land, lat, lon)
                    }
                }
                ["met"] => x.met = true,
                ["cards"] => x.cards = true,
                ["lock"] => x.lock = true,
                ["green"] => x.green = true,
                ["no recent"] => x.recent = false,
                ["no sound"] => x.sound = false,
                ["mic"] => x.mic = true,
                ["no follow"] => x.follow = false,
                ["no rest"] => x.rest = false,
                ["no nasa"] => x.live[0] = false,
                ["no github"] => x.live[1] = false,
                ["no news"] => x.live[2] = false,
                ["scene", v] => x.scene = small(v, crate::scene::NAMES.len(), 0),
                ["size", v] => x.size = small(v, SIZES.len(), 1),
                ["sort", v] => x.sort = small(v, SORTS.len(), 0),
                _ => {}
            }
        }
        x
    }
    pub fn load() -> Settings {
        Self::parse(&bits::load("settings.txt").unwrap_or_default())
    }
    pub fn save(&self) -> bool {
        bits::save("settings.txt", &self.text()).is_ok()
    }
}

// ---- Start with Windows
/// The programs in Windows' "Run" list start some fifteen seconds after you sign in, and until then you see Windows' own desktop.
/// A task starts at once. Tests use a task of their own.
fn task() -> BSTR {
    let test = env::var_os("QUANTA_MINE").is_some();
    if test { "Quanta test" } else { "Quanta" }.into()
}
/// Windows' tasks, and who you are to them.
fn tasks() -> Result<(ITaskFolder, String)> {
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let no = VARIANT::default();
        s.Connect(&no, &no, &no, &no)?;
        let me = format!("{}\\{}", s.ConnectedDomain()?, s.ConnectedUser()?);
        Ok((s.GetFolder(&"\\".into())?, me))
    }
}
/// Without these settings Windows would start it only on mains power, and end it after three days.
fn plan(me: &str, line: &str) -> String {
    let safe = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;");
    let (me, line) = (safe(me), safe(line));
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Starts Quanta when you sign in. You can switch it off in Quanta's Settings.</Description></RegistrationInfo>
<Triggers><LogonTrigger><UserId>{me}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="you"><UserId>{me}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>
<Actions Context="you"><Exec><Command>{line}</Command></Exec></Actions>
</Task>"#
    )
}
fn planned(name: &BSTR, line: &str) -> bool {
    let is = || unsafe {
        let t = tasks()?.0.GetTask(name)?;
        let a: IExecAction = t.Definition()?.Actions()?.get_Item(1)?.cast()?;
        let mut path = BSTR::new();
        a.Path(&mut path)?;
        Ok::<_, Error>(t.Enabled()?.as_bool() && path.to_string().eq_ignore_ascii_case(line))
    };
    is().unwrap_or(false)
}
fn set_plan(name: &BSTR, line: Option<&str>) -> Result<()> {
    unsafe {
        let (all, me) = tasks()?;
        let Some(line) = line else {
            return all.DeleteTask(name, 0);
        };
        let no = VARIANT::default();
        let (how, who) = (TASK_CREATE_OR_UPDATE.0, TASK_LOGON_INTERACTIVE_TOKEN);
        all.RegisterTask(name, &plan(&me, line).into(), how, &no, &no, who, &no)?;
        Ok(())
    }
}
const PLACE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\";
const RUN: &str = "Run";
/// Here Windows notes what you turned off in its own list of startup apps.
const ALLOWED: &str = "Explorer\\StartupApproved\\Run";
const NAME: PCWSTR = w!("Quanta");
fn line() -> Option<String> {
    Some(format!("\"{}\"", env::current_exe().ok()?.display()))
}
fn starts_at(place: &str) -> bool {
    let read = |key: &str, kind, b: &mut [u8]| {
        let mut n = b.len() as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(format!("{place}{key}")),
                NAME,
                kind,
                None,
                Some(b.as_mut_ptr().cast()),
                Some(&mut n),
            )
        }
        .is_ok()
    };
    let (mut b, mut off) = ([0u8; 2048], [0u8; 64]);
    if !read(RUN, RRF_RT_REG_SZ, &mut b) {
        return false;
    }
    let s: Vec<u16> = b
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    line().is_some_and(|l| l.eq_ignore_ascii_case(&wide(&s)))
        && !(read(ALLOWED, RRF_RT_REG_BINARY, &mut off) && off[0] & 1 == 1)
}
fn start_at(place: &str, on: bool) -> bool {
    let key = |k: &str| HSTRING::from(format!("{place}{k}"));
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key(ALLOWED), NAME);
        if on {
            let Some(l) = line() else { return false };
            let l = HSTRING::from(l);
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key(RUN),
                NAME,
                REG_SZ.0,
                Some(l.as_ptr().cast()),
                (l.len() as u32 + 1) * 2,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key(RUN), NAME);
        }
    }
    starts_at(place) == on
}
pub fn starts() -> bool {
    line().is_some_and(|l| planned(&task(), &l)) || starts_at(PLACE)
}
pub fn start_with_windows(on: bool) {
    let done = line().is_some_and(|l| set_plan(&task(), on.then_some(&l)).is_ok());
    // The slow list only where Windows does not let you make a task.
    start_at(PLACE, on && !done);
}
/// Before, Quanta started from the slow list.
pub fn start_sooner() {
    if starts_at(PLACE) {
        start_with_windows(true)
    }
}

/// Wallpaper Engine would move a second background behind the stars.
pub fn wallpaper() -> bool {
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        let mut more = Process32FirstW(all, &mut e).is_ok();
        while more && !found {
            let n = wide(&e.szExeFile).to_lowercase();
            found = matches!(n.as_str(), "wallpaper32.exe" | "wallpaper64.exe");
            more = Process32NextW(all, &mut e).is_ok()
        }
        let _ = CloseHandle(all);
        found
    }
}

// ---- New things on your desktop
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub name: &'static str,
    /// What the first one is called.
    first: &'static str,
    /// Without a dot. Empty: a folder.
    ending: &'static str,
    /// An empty file of this kind is a copy of this one.
    like: Option<PathBuf>,
}
/// The empty file Windows copies for its own New menu.
fn like(ending: &str) -> Option<PathBuf> {
    let read = |key: String, name: PCWSTR| {
        let mut b = [0u16; 1024];
        let mut n = size_of_val(&b) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CLASSES_ROOT,
                &HSTRING::from(key),
                name,
                RRF_RT_REG_SZ,
                None,
                Some(b.as_mut_ptr().cast()),
                Some(&mut n),
            )
        }
        .is_ok()
        .then(|| wide(&b))
    };
    let kind = read(format!(".{ending}"), PCWSTR::null())?;
    let f = read(format!(".{ending}\\{kind}\\ShellNew"), w!("FileName"))?;
    // Without a folder it stands in Windows' own.
    let f = PathBuf::from(env::var_os("WINDIR")?)
        .join("ShellNew")
        .join(f);
    f.is_file().then_some(f)
}
pub fn kinds() -> Vec<New> {
    let mut v = vec![
        New {
            name: "Folder",
            first: "New folder",
            ending: "",
            like: None,
        },
        New {
            name: "Text document",
            first: "New text document",
            ending: "txt",
            like: None,
        },
    ];
    for (name, first, ending) in [
        ("Word document", "New Word document", "docx"),
        ("Excel workbook", "New Excel workbook", "xlsx"),
        (
            "PowerPoint presentation",
            "New PowerPoint presentation",
            "pptx",
        ),
    ] {
        if let Some(f) = like(ending) {
            v.push(New {
                name,
                first,
                ending,
                like: Some(f),
            })
        }
    }
    v
}
impl New {
    fn at(&self, place: &std::path::Path, name: &str) -> PathBuf {
        place.join(if self.ending.is_empty() {
            name.into()
        } else {
            format!("{name}.{}", self.ending)
        })
    }
    /// A name that is still free.
    pub fn free(&self, place: &std::path::Path) -> String {
        let name = self.first;
        (1..)
            .map(|n| {
                if n == 1 {
                    name.into()
                } else {
                    format!("{name} ({n})")
                }
            })
            .find(|n| !self.at(place, n).exists())
            .unwrap()
    }
    /// Makes it. Never touches something that is already there. Err: what to tell you.
    pub fn make(
        &self,
        place: &std::path::Path,
        name: &str,
    ) -> std::result::Result<PathBuf, &'static str> {
        let name = name.trim().trim_end_matches('.');
        if name.is_empty() {
            return Err("Type a name first.");
        }
        if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            return Err("Not in a name: \\ / : * ? \" < > |");
        }
        // Windows keeps these for itself, also with an ending.
        let first = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_uppercase();
        let port = |p: &str| {
            first
                .strip_prefix(p)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        };
        if matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL") || port("COM") || port("LPT") {
            return Err("Windows keeps this name for itself.");
        }
        let to = self.at(place, name);
        let done = if self.ending.is_empty() {
            fs::create_dir(&to)
        } else {
            let old = match &self.like {
                Some(f) => fs::read(f),
                None => Ok(vec![]),
            };
            old.and_then(|b| {
                use std::io::Write;
                fs::File::create_new(&to)?.write_all(&b)
            })
        };
        match done {
            Ok(()) => Ok(to),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                Err("There is already one with this name.")
            }
            Err(_) => Err("This could not be made."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_file() {
        let old = Settings::parse("search all\n");
        assert!(old.whole && !old.met && old.city.is_none() && old.size == 1 && old.live == [true; 3]);
        assert!(!Settings::parse("search own\n").whole);
        let s = Settings {
            recent: false,
            whole: false,
            city: City::new("New\tYork\n", "United States", 40.714, -74.006),
            met: true,
            size: 2,
            sort: 3,
            cards: true,
            lock: false,
            green: true,
            sound: false,
            mic: true,
            scene: 2,
            follow: false,
            rest: false,
            live: [false, true, false],
        };
        assert_eq!(s.city.as_ref().unwrap().name, "New York");
        assert_eq!(Settings::parse(&s.text()), s);
        let odd = Settings::parse("city\ta\tb\tx\t1\nsize\t9\nsort\t-1\nscene\t9\nwhat\n");
        assert_eq!((odd.city, odd.size, odd.sort, odd.scene), (None, 1, 0, 0));
        assert!(Settings::parse("city\ta\tb\t91\t1\n").city.is_none());
    }
    #[test]
    fn start_with_windows_in_a_test_place() {
        let p = "Software\\QuantaTest\\";
        assert!(!starts_at(p));
        assert!(start_at(p, true) && starts_at(p));
        // Turned off in Windows' own list of startup apps.
        unsafe {
            let off = [3u8, 0, 0, 0];
            let k = HSTRING::from(format!("{p}{ALLOWED}"));
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &k,
                NAME,
                REG_BINARY.0,
                Some(off.as_ptr().cast()),
                4,
            );
        }
        assert!(!starts_at(p));
        assert!(start_at(p, true) && start_at(p, false) && !starts_at(p));
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, w!("Software\\QuantaTest")) };
    }
    /// A real task, made only for this test. It would start nothing: there is no such program.
    #[test]
    fn a_task_of_its_own() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let name = BSTR::from(format!("Quanta test {}", std::process::id()));
        let line = "\"C:\\no such <place> & time\\quanta.exe\"";
        assert!(!planned(&name, line));
        set_plan(&name, Some(line)).unwrap();
        let (is, other) = (planned(&name, line), planned(&name, "\"C:\\x.exe\""));
        let xml = unsafe { tasks().unwrap().0.GetTask(&name).unwrap().Xml() }.unwrap();
        set_plan(&name, None).unwrap();
        assert!(is && !other && !planned(&name, line));
        let xml = xml.to_string();
        for x in [
            "<LogonTrigger>",
            "PT0S",
            "<Priority>4<",
            "OnBatteries>false<",
        ] {
            assert!(xml.contains(x), "{x}: {xml}")
        }
    }
    #[test]
    fn new_things() {
        let d = env::temp_dir().join(format!("quanta-new-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        for k in kinds() {
            let n = k.free(&d);
            assert!(n.starts_with("New "), "{n}");
            let f = k.make(&d, &n).unwrap();
            assert!(f.exists());
            assert_eq!(k.free(&d), format!("{n} (2)"));
            assert_eq!(k.make(&d, &n), Err("There is already one with this name."));
            for bad in ["", " . ", "a/b", "con", "Com1.x", "..\\x"] {
                assert!(k.make(&d, bad).is_err(), "{bad}")
            }
        }
        fs::remove_dir_all(d).unwrap()
    }
}
