//! Torrents: Quanta hands them to Prism Download Manager and asks it how far they are. It speaks to Prism's own helper program, and only when you press the button.
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command, thread, time::Duration};
use windows::{
    Data::Json::{JsonObject, JsonValueType},
    Win32::System::{
        Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
        Threading::CREATE_NO_WINDOW,
    },
    core::*,
};

const EXE: &str = "prism-native-host.exe";
/// Where Prism is, or None: then torrents need it first.
pub fn exe() -> Option<PathBuf> {
    // For tests, a program that only plays Prism.
    if let Some(p) = std::env::var_os("QUANTA_PRISM") {
        return Some(p.into()).filter(|p: &PathBuf| p.is_file());
    }
    let usual = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Prism").join(EXE));
    usual.filter(|p| p.is_file()).or_else(registered)
}
/// What Prism told the browsers about itself.
fn registered() -> Option<PathBuf> {
    for browser in ["Google\\Chrome", "Microsoft\\Edge", "Mozilla", "BraveSoftware\\Brave-Browser", "Chromium", "Vivaldi"] {
        let key = HSTRING::from(format!("Software\\{browser}\\NativeMessagingHosts\\dev.prism.host"));
        let mut b = [0u16; 600];
        let mut n = size_of_val(&b) as u32;
        let to = Some(b.as_mut_ptr().cast());
        let got = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, None, RRF_RT_REG_SZ, None, to, Some(&mut n)) };
        if got.is_err() {
            continue;
        }
        let file = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]);
        let found = std::fs::read_to_string(file)
            .ok()
            .and_then(|t| JsonObject::Parse(&HSTRING::from(t)).ok())
            .map(|j| PathBuf::from(word(&j, "path")))
            // Only Prism's own program, at a whole place.
            .filter(|p| p.is_absolute() && p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(EXE)) && p.is_file());
        if found.is_some() {
            return found;
        }
    }
    None
}
fn word(j: &JsonObject, k: &str) -> String {
    let v = j.GetNamedValue(&HSTRING::from(k));
    let v = v.ok().filter(|v| v.ValueType().ok() == Some(JsonValueType::String));
    v.and_then(|v| v.GetString().ok()).map_or(String::new(), |s| s.to_string())
}
fn num(j: &JsonObject, k: &str) -> f64 {
    let v = j.GetNamedValue(&HSTRING::from(k));
    let v = v.ok().filter(|v| v.ValueType().ok() == Some(JsonValueType::Number));
    v.and_then(|v| v.GetNumber().ok()).unwrap_or(0.0)
}
/// One command to Prism. Ok: its answer. Err: what it wrote when it said no.
fn run(args: &[&str]) -> std::result::Result<String, String> {
    let exe = exe().ok_or("missing")?;
    let o = Command::new(exe)
        .args(args)
        .stdin(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .map_err(|e| e.to_string())?;
    match o.status.success() {
        true => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        false => Err(String::from_utf8_lossy(&o.stderr).into_owned()),
    }
}
/// Why it said no, for the card.
fn why(said: &str) -> &'static str {
    // Its switch is off, and its note says where that is.
    if said.contains("MCP & CLI") { "off" } else { "prism" }
}
/// The id of what was added.
fn added(answer: &str) -> Option<String> {
    let j = JsonObject::Parse(&HSTRING::from(answer)).ok()?;
    let id = word(&j.GetNamedArray(h!("added")).ok()?.GetObjectAt(0).ok()?, "id");
    let fine = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_');
    (!id.is_empty() && !id.starts_with('-') && id.bytes().all(fine)).then_some(id)
}
/// What one look says, as a line of the download helper. And whether that was the end.
fn state(answer: &str) -> Option<(String, bool)> {
    let j = JsonObject::Parse(&HSTRING::from(answer)).ok()?;
    let d = j.GetNamedObject(h!("download")).ok()?;
    let (size, fast, part) = (num(&d, "size") as u64, num(&d, "speed") as u64, num(&d, "percent").clamp(0.0, 100.0));
    let done = (size as f64 * part / 100.0) as u64;
    Some(match &word(&d, "status")[..] {
        "completed" => (format!("done\t{}\t\t{size}\t0", word(&d, "path").replace(['\t', '\n'], " ")), true),
        "failed" => ("bad\tprism".into(), true),
        _ => {
            let left = if fast > 0 { size.saturating_sub(done) / fast } else { 0 };
            (format!("go\t{}\t{fast}\t{left}\t{done}\t{size}\t\t0", (part * 10.0) as u32), false)
        }
    })
}
/// Adds it, and tells how far it is until it is there. `tell`: false when nobody listens any more.
pub fn send(link: String, tell: impl Fn(String) -> bool + Send + 'static) {
    thread::spawn(move || {
        // As one word of its own, never through a shell.
        let id = match run(&["add", &link, "--json"]) {
            Ok(a) => added(&a).ok_or("prism"),
            Err(e) => Err(why(&e)),
        };
        let id = match id {
            Ok(id) => id,
            Err(e) => {
                tell(format!("bad\t{e}"));
                return;
            }
        };
        let mut lost = 0;
        loop {
            match run(&["get", &id, "--json"]).ok().and_then(|a| state(&a)) {
                Some((line, over)) => {
                    lost = 0;
                    if !tell(line) || over {
                        return;
                    }
                }
                // Taken off Prism's list, or Prism is gone.
                None => {
                    lost += 1;
                    if lost > 5 {
                        tell("bad\tprism".into());
                        return;
                    }
                }
            }
            thread::sleep(Duration::from_secs(2))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers() {
        assert_eq!(added(r#"{"added":[{"id":"ab-12","status":"active"}]}"#).as_deref(), Some("ab-12"));
        // Never something that reads as a switch.
        assert_eq!(added(r#"{"added":[{"id":"--all"}]}"#), None);
        assert_eq!(added("{}"), None);
        let at = |t: &str| state(t).unwrap();
        let (line, over) = at(r#"{"download":{"status":"active","size":1000,"speed":100,"percent":40.5}}"#);
        assert_eq!((line.as_str(), over), ("go\t405\t100\t5\t405\t1000\t\t0", false));
        let (line, over) = at(r#"{"download":{"status":"completed","size":7,"path":"C:\\a b","percent":null}}"#);
        assert_eq!((line.as_str(), over), ("done\tC:\\a b\t\t7\t0", true));
        assert_eq!(at(r#"{"download":{"status":"failed"}}"#).0, "bad\tprism");
        assert_eq!(why("Prism: turn it on in Settings, MCP & CLI"), "off");
        assert_eq!(why("Prism: no"), "prism");
    }
    /// By hand: QUANTA_PRISM is a program that only plays Prism.
    #[test]
    #[ignore]
    fn with_a_stand_in() {
        let (tx, rx) = std::sync::mpsc::channel();
        send(std::env::var("QUANTA_LINK").unwrap(), move |l| tx.send(l).is_ok());
        for l in rx.iter() {
            println!("{l}")
        }
    }
}
