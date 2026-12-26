//! What fits the words you type: the rules, the Windows settings pages, and the text inside documents.
use std::{
    ops::ControlFlow,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Variant::*},
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::*,
};

pub const APP: u8 = 0;
pub const FILE: u8 = 1;
pub const TEXT: u8 = 2;
pub const SET: u8 = 3;
pub const REST: u8 = 4;
pub const HEADS: [&str; 5] = [
    "Apps",
    "Your files",
    "Inside documents",
    "Windows",
    "Rest of the laptop",
];
/// How many of each kind show at first.
pub const CAPS: [usize; 5] = [4, 4, 2, 3, 2];
/// How many of each kind are kept for "Show all".
pub const MOST: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit {
    pub kind: u8,
    /// The app, the full path, the settings page, or one of Windows' own jobs.
    pub id: String,
    pub name: String,
    pub sub: String,
    pub score: i32,
    pub folder: bool,
}

/// One spelling for letters that look the same, because some keyboards type Urdu with the Arabic forms. Hyphens and vowel marks are skipped.
fn same(c: char) -> Option<char> {
    Some(match c {
        '-' | '\u{640}' | '\u{64B}'..='\u{652}' | '\u{670}' => return None,
        'ي' | 'ى' | 'ئ' => 'ی',
        'ك' => 'ک',
        'ه' | 'ة' | 'ۃ' => 'ہ',
        'أ' | 'إ' | 'آ' => 'ا',
        'ؤ' => 'و',
        c if c.is_ascii() => c.to_ascii_lowercase(),
        c => c.to_lowercase().next().unwrap_or(c),
    })
}
pub fn fold_into(s: &str, out: &mut String) {
    out.clear();
    out.extend(s.chars().filter_map(same))
}
pub fn fold(s: &str) -> String {
    let mut o = String::new();
    fold_into(s, &mut o);
    o
}
/// What you typed, ready to compare.
pub struct Query {
    pub whole: String,
    pub words: Vec<String>,
}
impl Query {
    pub fn new(s: &str) -> Query {
        let words: Vec<String> = s
            .split_whitespace()
            .map(fold)
            .filter(|w| !w.is_empty())
            .collect();
        Query {
            whole: words.join(" "),
            words,
        }
    }
    pub fn len(&self) -> usize {
        self.whole.chars().count()
    }
}
fn gap(b: u8) -> bool {
    matches!(
        b,
        b' ' | b':' | b'.' | b'_' | b'(' | b')' | b'[' | b']' | b',' | b'&'
    )
}
fn starts_word(low: &str, w: &str) -> bool {
    low.match_indices(w)
        .any(|(i, _)| i == 0 || gap(low.as_bytes()[i - 1]))
}
/// The whole of `w` is there as words of its own.
pub fn whole_word(low: &str, w: &str) -> bool {
    let b = low.as_bytes();
    !w.is_empty()
        && (low.match_indices(w))
            .any(|(i, _)| (i == 0 || gap(b[i - 1])) && b.get(i + w.len()).is_none_or(|c| gap(*c)))
}
/// How well a folded name fits. 0: not at all.
pub fn score(low: &str, q: &Query) -> i32 {
    let k = q.whole.as_str();
    if k.is_empty() {
        return 0;
    }
    if let Some(rest) = low.strip_prefix(k) {
        return if rest.is_empty() || rest.starts_with('.') && !rest[1..].contains('.') {
            100
        } else {
            90
        };
    }
    if starts_word(low, k) {
        return 76;
    }
    if q.words.len() > 1 && q.words.iter().all(|w| starts_word(low, w)) {
        return 64;
    }
    if q.len() > 1 && low.contains(k) {
        return 50;
    }
    if q.words.len() > 1 && q.words.iter().all(|w| low.contains(w.as_str())) {
        return 40;
    }
    0
}
/// The same for apps and settings, which can also be found by their first letters or by what they are for.
pub fn score_known(low: &str, also: &str, q: &Query) -> i32 {
    let n = score(low, q);
    if n > 70 {
        return n;
    }
    if q.len() > 1 && q.words.len() == 1 {
        let first: String = low
            .split(|c: char| c.is_ascii() && gap(c as u8))
            .filter_map(|w| w.chars().next())
            .collect();
        if first.starts_with(&q.whole) {
            return 70;
        }
    }
    if n == 0 && q.len() > 2 && !also.is_empty() && starts_word(also, &q.whole) {
        return 44;
    }
    n
}
/// Which letters of the name you typed: places and lengths, counted the way Windows' text drawing counts.
pub fn spots(name: &str, q: &Query) -> Vec<(u32, u32)> {
    let (mut low, mut at, mut u) = (String::new(), vec![], 0u32);
    for c in name.chars() {
        let n = c.len_utf16() as u32;
        if let Some(f) = same(c) {
            at.extend(std::iter::repeat_n((u, u + n), f.len_utf8()));
            low.push(f)
        }
        u += n
    }
    let cut = |i: usize, n: usize| (at[i].0, at[i + n - 1].1 - at[i].0);
    let place = |w: &str| {
        low.match_indices(w)
            .map(|x| x.0)
            .find(|i| *i == 0 || gap(low.as_bytes()[*i - 1]))
            .or_else(|| low.find(w))
    };
    if q.whole.is_empty() {
        return vec![];
    }
    if let Some(i) = place(&q.whole) {
        return vec![cut(i, q.whole.len())];
    }
    let many: Vec<_> = q
        .words
        .iter()
        .filter_map(|w| place(w).map(|i| cut(i, w.len())))
        .collect();
    if q.words.len() > 1 && many.len() == q.words.len() {
        let mut m = many;
        m.sort();
        return m;
    }
    // First letters: "vsc" in Visual Studio Code.
    let mut firsts = vec![];
    let mut want = q.whole.chars().peekable();
    let mut fresh = true;
    for (i, c) in low.char_indices() {
        if fresh && want.peek() == Some(&c) {
            firsts.push(cut(i, c.len_utf8()));
            want.next();
        }
        fresh = c.is_ascii() && gap(c as u8)
    }
    if want.peek().is_none() {
        firsts
    } else {
        vec![]
    }
}
/// Best first; short names before long ones.
pub fn order(v: &mut [Hit]) {
    v.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(a.name.len().cmp(&b.name.len()))
            .then(a.name.cmp(&b.name))
    })
}

/// Windows' own settings pages and places: name, where it is, other words for it, address.
pub const SETTINGS: &[(&str, &str, &str, &str)] = &[
    (
        "Display",
        "System",
        "screen brightness resolution scale",
        "display",
    ),
    ("Night light", "System", "blue warm", "nightlight"),
    ("Sound", "System", "volume speaker microphone", "sound"),
    ("Notifications", "System", "", "notifications"),
    ("Focus", "System", "do not disturb quiet", "quiethours"),
    ("Power & battery", "System", "sleep energy", "powersleep"),
    ("Storage", "System", "disk space clean", "storagesense"),
    ("Multitasking", "System", "snap windows", "multitasking"),
    ("Clipboard", "System", "copy paste", "clipboard"),
    ("Remote Desktop", "System", "", "remotedesktop"),
    ("About", "System", "laptop name version", "about"),
    ("Recovery", "System", "reset", "recovery"),
    ("Activation", "System", "license key", "activation"),
    ("Troubleshoot", "System", "problem fix", "troubleshoot"),
    ("Bluetooth & devices", "", "headphones", "bluetooth"),
    (
        "Printers & scanners",
        "Bluetooth & devices",
        "print",
        "printers",
    ),
    (
        "Mouse",
        "Bluetooth & devices",
        "pointer cursor speed",
        "mousetouchpad",
    ),
    ("Touchpad", "Bluetooth & devices", "", "devices-touchpad"),
    ("AutoPlay", "Bluetooth & devices", "usb", "autoplay"),
    (
        "Wi-Fi",
        "Network & internet",
        "wireless network",
        "network-wifi",
    ),
    (
        "Ethernet",
        "Network & internet",
        "cable",
        "network-ethernet",
    ),
    (
        "Airplane mode",
        "Network & internet",
        "aeroplane flight",
        "network-airplanemode",
    ),
    (
        "Mobile hotspot",
        "Network & internet",
        "share",
        "network-mobilehotspot",
    ),
    ("VPN", "Network & internet", "", "network-vpn"),
    ("Proxy", "Network & internet", "", "network-proxy"),
    (
        "Background",
        "Personalisation",
        "wallpaper picture",
        "personalization-background",
    ),
    (
        "Colours",
        "Personalisation",
        "colors dark mode light",
        "colors",
    ),
    ("Lock screen", "Personalisation", "", "lockscreen"),
    ("Themes", "Personalisation", "", "themes"),
    ("Taskbar", "Personalisation", "", "taskbar"),
    ("Fonts", "Personalisation", "letters", "fonts"),
    (
        "Apps & features",
        "Apps",
        "installed uninstall remove programs",
        "appsfeatures",
    ),
    ("Default apps", "Apps", "open with browser", "defaultapps"),
    ("Startup", "Apps", "autostart", "startupapps"),
    ("Your info", "Accounts", "picture name", "yourinfo"),
    (
        "Sign-in options",
        "Accounts",
        "password pin fingerprint face",
        "signinoptions",
    ),
    (
        "Date & time",
        "Time & language",
        "clock zone",
        "dateandtime",
    ),
    (
        "Language & region",
        "Time & language",
        "urdu english keyboard",
        "regionlanguage",
    ),
    ("Typing", "Time & language", "keyboard", "typing"),
    ("Speech", "Time & language", "voice", "speech"),
    ("Game Mode", "Gaming", "", "gaming-gamemode"),
    (
        "Text size",
        "Accessibility",
        "big font",
        "easeofaccess-display",
    ),
    (
        "Visual effects",
        "Accessibility",
        "animation transparency",
        "easeofaccess-visualeffects",
    ),
    (
        "Magnifier",
        "Accessibility",
        "zoom",
        "easeofaccess-magnifier",
    ),
    (
        "Narrator",
        "Accessibility",
        "screen reader",
        "easeofaccess-narrator",
    ),
    (
        "Captions",
        "Accessibility",
        "subtitles",
        "easeofaccess-closedcaptioning",
    ),
    (
        "Camera access",
        "Privacy & security",
        "webcam",
        "privacy-webcam",
    ),
    (
        "Microphone access",
        "Privacy & security",
        "",
        "privacy-microphone",
    ),
    ("Location", "Privacy & security", "gps", "privacy-location"),
    (
        "Searching Windows",
        "Privacy & security",
        "index",
        "cortana-windowssearch",
    ),
    ("Windows Update", "", "updates", "windowsupdate"),
    // Places
    (
        "Recycle Bin",
        "On this laptop",
        "bin trash deleted",
        "shell:RecycleBinFolder",
    ),
    (
        "This PC",
        "On this laptop",
        "my computer drives disks",
        "shell:MyComputerFolder",
    ),
    (
        "Network",
        "On this laptop",
        "other computers",
        "shell:NetworkPlacesFolder",
    ),
    // More pages
    (
        "Advanced display",
        "System",
        "refresh rate hertz hz",
        "display-advanced",
    ),
    (
        "Graphics",
        "System",
        "gpu graphics card games",
        "display-advancedgraphics",
    ),
    ("Volume mixer", "System", "sound of each app", "apps-volume"),
    (
        "Projecting to this PC",
        "System",
        "cast wireless screen",
        "project",
    ),
    ("Nearby sharing", "System", "send files", "crossdevice"),
    (
        "Optional features",
        "System",
        "add windows parts",
        "optionalfeatures",
    ),
    ("For developers", "System", "developer mode", "developers"),
    ("Cameras", "Bluetooth & devices", "webcam", "camera"),
    ("Pen & Windows Ink", "Bluetooth & devices", "stylus", "pen"),
    (
        "Mobile devices",
        "Bluetooth & devices",
        "phone android",
        "mobile-devices",
    ),
    ("USB", "Bluetooth & devices", "", "usb"),
    ("Data usage", "Network & internet", "limit", "datausage"),
    ("Dial-up", "Network & internet", "", "network-dialup"),
    (
        "Network status",
        "Network & internet",
        "internet connection",
        "network-status",
    ),
    (
        "Advanced network settings",
        "Network & internet",
        "adapter reset",
        "network-advancedsettings",
    ),
    (
        "Known Wi-Fi networks",
        "Network & internet",
        "saved password",
        "network-wifisettings",
    ),
    (
        "Start",
        "Personalisation",
        "start menu",
        "personalization-start",
    ),
    (
        "Text input",
        "Personalisation",
        "touch keyboard emoji",
        "personalization-textinput",
    ),
    (
        "Dynamic lighting",
        "Personalisation",
        "lights rgb keyboard",
        "personalization-lighting",
    ),
    ("Device usage", "Personalisation", "", "deviceusage"),
    ("Offline maps", "Apps", "", "maps"),
    ("Apps for websites", "Apps", "links", "appsforwebsites"),
    ("Video playback", "Apps", "hdr film", "videoplayback"),
    ("Email & accounts", "Accounts", "mail", "emailandaccounts"),
    ("Family", "Accounts", "children", "family-group"),
    ("Other users", "Accounts", "add person", "otherusers"),
    ("Windows Backup", "Accounts", "sync onedrive", "backup"),
    ("Access work or school", "Accounts", "office", "workplace"),
    ("Passkeys", "Accounts", "", "savedpasskeys"),
    ("Game Bar", "Gaming", "xbox controller", "gaming-gamebar"),
    (
        "Captures",
        "Gaming",
        "record screen recording clip",
        "gaming-gamedvr",
    ),
    (
        "Mouse pointer and touch",
        "Accessibility",
        "cursor size colour",
        "easeofaccess-mousepointer",
    ),
    ("Text cursor", "Accessibility", "", "easeofaccess-cursor"),
    (
        "Colour filters",
        "Accessibility",
        "color blind",
        "easeofaccess-colorfilter",
    ),
    (
        "Contrast themes",
        "Accessibility",
        "high contrast",
        "easeofaccess-highcontrast",
    ),
    (
        "Audio",
        "Accessibility",
        "mono sound flash",
        "easeofaccess-audio",
    ),
    (
        "Speech and voice typing",
        "Accessibility",
        "voice access dictate",
        "easeofaccess-speechrecognition",
    ),
    (
        "Accessibility keyboard",
        "Accessibility",
        "sticky keys on-screen",
        "easeofaccess-keyboard",
    ),
    ("Mouse keys", "Accessibility", "", "easeofaccess-mouse"),
    (
        "Eye control",
        "Accessibility",
        "",
        "easeofaccess-eyecontrol",
    ),
    (
        "Windows Security",
        "Privacy & security",
        "antivirus firewall virus defender",
        "windowsdefender",
    ),
    (
        "Find my device",
        "Privacy & security",
        "lost stolen",
        "findmydevice",
    ),
    (
        "Device encryption",
        "Privacy & security",
        "bitlocker",
        "deviceencryption",
    ),
    (
        "General privacy",
        "Privacy & security",
        "adverts ads",
        "privacy",
    ),
    (
        "Diagnostics & feedback",
        "Privacy & security",
        "telemetry",
        "privacy-feedback",
    ),
    (
        "Activity history",
        "Privacy & security",
        "",
        "privacy-activityhistory",
    ),
    (
        "Voice activation",
        "Privacy & security",
        "",
        "privacy-voiceactivation",
    ),
    (
        "Notification access",
        "Privacy & security",
        "",
        "privacy-notifications",
    ),
    (
        "Contacts access",
        "Privacy & security",
        "",
        "privacy-contacts",
    ),
    (
        "Calendar access",
        "Privacy & security",
        "",
        "privacy-calendar",
    ),
    (
        "Documents access",
        "Privacy & security",
        "",
        "privacy-documents",
    ),
    (
        "Downloads access",
        "Privacy & security",
        "",
        "privacy-downloadsfolder",
    ),
    (
        "Pictures access",
        "Privacy & security",
        "photos",
        "privacy-pictures",
    ),
    ("Videos access", "Privacy & security", "", "privacy-videos"),
    (
        "File system access",
        "Privacy & security",
        "all files",
        "privacy-broadfilesystemaccess",
    ),
    (
        "Update history",
        "Windows Update",
        "uninstall updates",
        "windowsupdate-history",
    ),
    (
        "Advanced update options",
        "Windows Update",
        "",
        "windowsupdate-options",
    ),
    (
        "Optional updates",
        "Windows Update",
        "drivers",
        "windowsupdate-optionalupdates",
    ),
    (
        "Active hours",
        "Windows Update",
        "restart",
        "windowsupdate-activehours",
    ),
    (
        "Delivery Optimization",
        "Windows Update",
        "",
        "delivery-optimization",
    ),
    (
        "Windows Insider Programme",
        "Windows Update",
        "beta preview",
        "windowsinsider",
    ),
];
/// What well-known apps are for, so "browser" finds one. The name only has to start like this.
const ALSO: &[(&str, &str)] = &[
    ("pointer", "cursor mouse arrow draw"),
    (
        "converter",
        "pdf change file compress merge split picture word",
    ),
    ("android studio", "mobile emulator"),
    ("blender", "3d"),
    ("brave", "browser internet web"),
    ("calculator", "maths sums"),
    ("camera", "webcam"),
    ("chatgpt", "ai"),
    ("cisco packet tracer", "network"),
    ("claude", "ai"),
    ("microsoft clipchamp", "video editor"),
    ("clock", "timer alarm stopwatch"),
    ("codeblocks", "compiler"),
    ("cursor", "code editor"),
    ("discord", "chat"),
    ("docker desktop", "containers"),
    ("excel", "sheet table spreadsheet"),
    ("file explorer", "folders this pc"),
    ("firefox", "browser internet web"),
    ("gemini", "ai"),
    ("google chrome", "browser internet web"),
    ("media player", "video music"),
    ("microsoft edge", "browser internet web"),
    ("microsoft teams", "meeting"),
    ("microsoft to do", "tasks"),
    ("mongodb compass", "database"),
    ("mysql workbench", "database"),
    ("notepad", "text"),
    ("nvidia app", "graphics driver"),
    ("ollama", "ai"),
    ("outlook", "email mail"),
    ("paint", "draw picture"),
    ("phone link", "android"),
    ("photos", "pictures images"),
    ("powerpoint", "slides"),
    ("snipping tool", "screenshot"),
    ("sound recorder", "voice"),
    ("steam", "games"),
    ("telegram", "chat"),
    ("terminal", "powershell command prompt cmd"),
    ("unity hub", "game engine"),
    ("visual studio code", "editor vscode"),
    ("vlc", "video player"),
    ("whatsapp", "chat"),
    ("windows security", "antivirus"),
    ("winrar", "zip rar"),
    ("word", "docs"),
    ("xbox", "games"),
    ("zoom", "meeting"),
];
pub fn also(low: &str) -> &'static str {
    ALSO.iter()
        .find(|(n, _)| {
            low.strip_prefix(n)
                .is_some_and(|r| r.is_empty() || r.starts_with(' '))
        })
        .map_or("", |x| x.1)
}
/// Windows' own small jobs with their folded names. They come a moment after the apps.
pub static JOBS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
pub fn settings(q: &Query) -> Vec<Hit> {
    let mut v: Vec<Hit> = SETTINGS
        .iter()
        .filter_map(|(name, place, more, page)| {
            // The part of Windows it belongs to finds it too: "apps" gives every page about apps.
            let n = score_known(&fold(name), &format!("{more} {}", fold(place)), q);
            (n > 0).then(|| Hit {
                kind: SET,
                id: if page.contains(':') {
                    (*page).into()
                } else {
                    format!("ms-settings:{page}")
                },
                name: (*name).into(),
                sub: (*place).into(),
                score: n + 2,
                folder: false,
            })
        })
        .collect();
    v.extend(JOBS.get().into_iter().flatten().filter_map(|(name, low)| {
        let n = score(low, q);
        (n > 0).then(|| Hit {
            kind: SET,
            id: format!("{}{name}", crate::apps::JOB),
            name: name.clone(),
            sub: "Control Panel".into(),
            score: n,
            folder: false,
        })
    }));
    order(&mut v);
    v
}

// Text inside documents. Windows keeps its own index of it; Quanta only asks.
pub struct Docs {
    ask: Sender<(u32, String)>,
    pub news: Receiver<(u32, Vec<Hit>)>,
}
impl Docs {
    /// Lives as long as Start is open.
    pub fn new(tell: isize, message: u32) -> Docs {
        let ((ask, asked), (say, news)) = (channel::<(u32, String)>(), channel());
        thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut link = None;
            while let Ok(mut a) = asked.recv() {
                while let Ok(b) = asked.try_recv() {
                    a = b
                }
                if link.is_none() {
                    link = connect().ok()
                }
                let hits = link
                    .as_ref()
                    .and_then(|c| inside(c, &a.1).ok())
                    .unwrap_or_default();
                if say.send((a.0, hits)).is_err() {
                    break;
                }
                let _ = PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0));
            }
            drop(link);
            CoUninitialize()
        });
        Docs { ask, news }
    }
    pub fn ask(&self, turn: u32, words: &str) {
        let _ = self.ask.send((turn, words.into()));
    }
}
fn call(o: &IDispatch, name: &str, how: DISPATCH_FLAGS, args: &[VARIANT]) -> Result<VARIANT> {
    unsafe {
        let n = HSTRING::from(name);
        let mut id = 0;
        o.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(n.as_ptr()), 1, 0, &mut id)?;
        let mut back: Vec<VARIANT> = args.iter().rev().cloned().collect();
        let p = DISPPARAMS {
            rgvarg: back.as_mut_ptr(),
            cArgs: back.len() as u32,
            ..Default::default()
        };
        let mut r = VARIANT::default();
        o.Invoke(id, &GUID::zeroed(), 0, how, &p, Some(&mut r), None, None)?;
        Ok(r)
    }
}
fn connect() -> Result<IDispatch> {
    unsafe {
        let id = CLSIDFromProgID(w!("ADODB.Connection"))?;
        let c: IDispatch = CoCreateInstance(&id, None, CLSCTX_INPROC_SERVER)?;
        call(
            &c,
            "Open",
            DISPATCH_METHOD,
            &["Provider=Search.CollatorDSO;Extended Properties='Application=Windows'".into()],
        )?;
        Ok(c)
    }
}
/// The question for Windows' index. Only letters and digits get in, so nothing you type can change the question itself.
fn question(words: &str) -> Option<String> {
    let w: Vec<String> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let f = fold(w);
            if f == w.to_lowercase() {
                format!("\"{w}*\"")
            } else {
                format!("(\"{w}*\" OR \"{f}*\")")
            }
        })
        .collect();
    if w.is_empty() || words.trim().chars().count() < 2 {
        return None;
    }
    let types: Vec<String> = [
        "pdf", "doc", "docx", "docm", "rtf", "odt", "ppt", "pptx", "odp", "xls", "xlsx", "xlsm",
        "ods", "csv", "txt", "md", "epub",
    ]
    .iter()
    .map(|x| format!("System.FileExtension='.{x}'"))
    .collect();
    Some(format!(
        "SELECT TOP 80 System.ItemPathDisplay, System.Search.AutoSummary FROM SystemIndex WHERE SCOPE='file:' AND CONTAINS(System.Search.Contents,'{}') AND ({}) ORDER BY System.Search.Rank DESC",
        w.join(" AND "),
        types.join(" OR ")
    ))
}
fn inside(c: &IDispatch, words: &str) -> Result<Vec<Hit>> {
    let Some(sql) = question(words) else {
        return Ok(vec![]);
    };
    let q = Query::new(words);
    let rows = IDispatch::try_from(&call(
        c,
        "Execute",
        DISPATCH_METHOD,
        &[sql.as_str().into()],
    )?)?;
    let mut out = vec![];
    let field = |i: i32| -> Result<String> {
        let f = IDispatch::try_from(&call(&rows, "Fields", DISPATCH_PROPERTYGET, &[])?)?;
        let f = IDispatch::try_from(&call(&f, "Item", DISPATCH_PROPERTYGET, &[i.into()])?)?;
        let v = call(&f, "Value", DISPATCH_PROPERTYGET, &[])?;
        Ok(BSTR::try_from(&v)
            .map(|s| s.to_string())
            .unwrap_or_default())
    };
    while !bool::try_from(&call(&rows, "EOF", DISPATCH_PROPERTYGET, &[])?)? {
        let path = field(0)?;
        let text = field(1)?;
        let made = |p: &str| p == "appdata" || crate::names::junk(p);
        if !path.is_empty() && !path.to_lowercase().split('\\').any(made) {
            let (place, name) = path.rsplit_once('\\').unwrap_or(("", &path));
            out.push(Hit {
                kind: TEXT,
                name: name.into(),
                sub: passage(&text, &q).unwrap_or_else(|| format!("In {place}")),
                score: 30,
                folder: false,
                id: path,
            })
        }
        call(&rows, "MoveNext", DISPATCH_METHOD, &[])?;
    }
    Ok(out)
}
/// The part of the text around your word. Windows only keeps the beginning of a document, so there may be none.
fn passage(text: &str, q: &Query) -> Option<String> {
    let t: Vec<char> = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .collect();
    let first = q.words.first()?;
    let at = (0..t.len())
        .filter(|i| *i == 0 || !t[i - 1].is_alphanumeric())
        .find(|i| {
            let mut n = 0;
            let r =
                t[*i..]
                    .iter()
                    .filter_map(|c| same(*c))
                    .try_fold(first.chars(), |mut want, c| match want.next() {
                        None => ControlFlow::Break(true),
                        Some(w) if w == c => {
                            n += 1;
                            ControlFlow::Continue(want)
                        }
                        _ => ControlFlow::Break(false),
                    });
            matches!(r, ControlFlow::Break(true)) || n == first.chars().count()
        })?;
    // Starts a few words before, at the beginning of a word.
    let mut from = at.saturating_sub(24);
    while from > 0 && from < at && t[from - 1] != ' ' {
        from += 1
    }
    let s: String = t[from..(from + 160).min(t.len())].iter().collect();
    Some(if from > 0 { format!("… {s}") } else { s })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn best_first() {
        let s = |n: &str, q: &str| score_known(&fold(n), also(&fold(n)), &Query::new(q));
        assert_eq!(s("Word", "word"), 100);
        assert_eq!(s("report.pdf", "report"), 100);
        assert_eq!(s("WordPad", "word"), 90);
        assert_eq!(s("Microsoft Word", "word"), 76);
        assert_eq!(s("Visual Studio Code", "vsc"), 70);
        assert_eq!(s("Final year report", "report fin"), 64);
        assert_eq!(s("Password", "word"), 50);
        assert_eq!(s("Google Chrome", "browser"), 44);
        assert_eq!(s("Google Chrome", "zebra"), 0);
        assert_eq!(s("Wi-Fi", "wifi"), 100);
        assert_eq!(s("e", ""), 0);
    }
    #[test]
    fn urdu() {
        let q = Query::new("كتاب");
        assert_eq!(score(&fold("میری کتاب.pdf"), &q), 76);
        assert_eq!(spots("میری کتاب.pdf", &q), vec![(5, 4)]);
        assert_eq!(fold("آپ"), fold("اپ"));
        // Vowel marks are skipped, but stay part of the letter you see.
        assert_eq!(spots("کِتاب", &Query::new("کت")), vec![(0, 3)]);
    }
    #[test]
    fn letters_you_typed() {
        let s = |n: &str, q: &str| spots(n, &Query::new(q));
        assert_eq!(
            s("Visual Studio Code", "vsc"),
            vec![(0, 1), (7, 1), (14, 1)]
        );
        assert_eq!(s("Wi-Fi", "wifi"), vec![(0, 5)]);
        assert_eq!(s("Final report", "rep fin"), vec![(0, 3), (6, 3)]);
        assert!(s("Chrome", "browser").is_empty());
        assert_eq!(s("😀 smile", "smile"), vec![(3, 5)]);
    }
    #[test]
    fn question_is_safe() {
        assert_eq!(question("a"), None);
        assert_eq!(question("';--"), None);
        let q = question("it's \"x\" 100%*").unwrap();
        let inner = q.split("CONTAINS(").nth(1).unwrap();
        assert!(
            inner.starts_with(
                "System.Search.Contents,'\"it*\" AND \"s*\" AND \"x*\" AND \"100*\"')"
            )
        );
    }
    #[test]
    fn passages() {
        let q = Query::new("primary");
        let t =
            "Notes for class two and three. Every table needs a primary key that does not repeat.";
        assert!(passage(t, &q).unwrap().contains("a primary key"));
        assert!(passage(t, &q).unwrap().starts_with('…'));
        assert_eq!(passage("nothing here", &q), None);
        assert_eq!(
            passage("at the end primary", &q).unwrap(),
            "at the end primary"
        );
    }
    #[test]
    fn settings_pages() {
        assert_eq!(settings(&Query::new("wallpaper"))[0].name, "Background");
        assert_eq!(
            settings(&Query::new("wifi"))[0].id,
            "ms-settings:network-wifi"
        );
        assert_eq!(
            settings(&Query::new("recycle bin"))[0].id,
            "shell:RecycleBinFolder"
        );
        // The same address twice would be the same row twice.
        let mut pages: Vec<_> = SETTINGS.iter().map(|s| s.3).collect();
        pages.sort();
        assert!(pages.windows(2).all(|p| p[0] != p[1]));
        // Every page about apps, also those without the word in their name.
        let all = settings(&Query::new("apps"));
        assert_eq!(all[0].name, "Apps & features");
        assert!(all.len() > 5 && all.iter().any(|h| h.name == "Startup"));
    }
}
