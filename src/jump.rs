//! The entries an app puts into its own menu on the Windows taskbar, and the files you opened with it last.
use std::path::Path;
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Storage::EnhancedStorage::PKEY_Title,
        System::Com::*,
        UI::Shell::{Common::IObjectArray, PropertiesSystem::IPropertyStore, *},
    },
    core::*,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub file: String,
    pub args: String,
    pub place: String,
}
const MOST: usize = 8;
/// A link inside the file begins with this name.
const LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
/// A line between two entries, not an entry.
const LINE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 6,
};

/// Windows names the file after the app: a checksum of its name in capitals.
fn crc(id: &str) -> u64 {
    let bytes = id
        .to_uppercase()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    bytes.iter().fold(!0u64, |c, b| {
        (0..8).fold(c ^ *b as u64, |c, _| {
            if c & 1 == 1 {
                (c >> 1) ^ 0x92C6_4265_D321_39A4
            } else {
                c >> 1
            }
        })
    })
}
/// A program without a name of its own is called after its place, with Windows' own folders written as numbers.
pub fn name_of(exe: &str) -> String {
    for (var, id, more) in [
        (
            "WINDIR",
            "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}",
            "\\system32",
        ),
        ("WINDIR", "{F38BF404-1D43-42F2-9305-67DE0B28FC23}", ""),
        (
            "ProgramFiles(x86)",
            "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}",
            "",
        ),
        ("ProgramW6432", "{6D809377-6AF0-444B-8957-A3773F02200E}", ""),
    ] {
        let Some(dir) = std::env::var_os(var) else {
            continue;
        };
        let dir = dir.to_string_lossy().to_lowercase() + more + "\\";
        if let Some(rest) = exe.to_lowercase().strip_prefix(&dir) {
            return format!("{id}\\{rest}");
        }
    }
    exe.into()
}
fn words(b: &[u16]) -> String {
    crate::apps::wide(b)
}
fn entry(link: &IShellLinkW) -> Option<Entry> {
    unsafe {
        let s: IPropertyStore = link.cast().ok()?;
        if s.GetValue(&LINE)
            .is_ok_and(|v| v.to_string() == "-1" || v.to_string() == "true")
        {
            return None;
        }
        let mut name = s
            .GetValue(&PKEY_Title)
            .map(|v| v.to_string())
            .unwrap_or_default();
        if name.starts_with('@') {
            let mut b = [0u16; 300];
            let ok = SHLoadIndirectString(&HSTRING::from(&name), &mut b, None).is_ok();
            name = if ok { words(&b) } else { String::new() }
        }
        let (mut f, mut a, mut d) = ([0u16; 1024], [0u16; 4096], [0u16; 1024]);
        let _ = link.GetPath(&mut f, std::ptr::null_mut(), 0);
        let _ = link.GetArguments(&mut a);
        let _ = link.GetWorkingDirectory(&mut d);
        let file = words(&f);
        if name.is_empty() {
            let mut b = [0u16; 300];
            let _ = link.GetDescription(&mut b);
            name = words(&b)
        }
        if name.is_empty() {
            name = Path::new(&file).file_name()?.to_string_lossy().into_owned()
        }
        (!file.is_empty()).then(|| Entry {
            name,
            file,
            args: words(&a),
            place: words(&d),
        })
    }
}
/// The app's own entries. `load` reads one link and says how long it was.
fn parse(d: &[u8], mut load: impl FnMut(&[u8]) -> Option<(Option<Entry>, usize)>) -> Vec<Entry> {
    let n = |o: usize| Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize);
    let (mut out, mut at) = (vec![], 12);
    let mut go = || {
        for _ in 0..n(4)?.min(20) {
            let kind = n(at)?;
            at += 4;
            if kind == 0 {
                at += 2 + 2 * u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?) as usize
            }
            // Windows' own list of often used things: only its number stands here.
            let many = n(at)?;
            at += 4;
            if kind != 1 {
                for _ in 0..many.min(60) {
                    let id = d.get(at..at + 16)?;
                    at += 16;
                    let id: [u8; 16] = id.try_into().ok()?;
                    if id != LINK.to_values_le() {
                        return None;
                    }
                    let (e, long) = load(d.get(at..)?)?;
                    at += long;
                    out.extend(e)
                }
            }
            // The end of a group.
            at += 4
        }
        Some(())
    };
    go();
    out
}
trait Le {
    fn to_values_le(&self) -> [u8; 16];
}
impl Le for GUID {
    fn to_values_le(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[..4].copy_from_slice(&self.data1.to_le_bytes());
        b[4..6].copy_from_slice(&self.data2.to_le_bytes());
        b[6..8].copy_from_slice(&self.data3.to_le_bytes());
        b[8..].copy_from_slice(&self.data4);
        b
    }
}
fn read(d: &[u8]) -> Option<(Option<Entry>, usize)> {
    unsafe {
        let s = SHCreateMemStream(Some(d))?;
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistStream>().ok()?.Load(&s).ok()?;
        let mut at = 0u64;
        s.Seek(0, STREAM_SEEK_CUR, Some(&mut at)).ok()?;
        Some((entry(&l), at as usize))
    }
}
fn recent(id: &str) -> Vec<Entry> {
    let all = || unsafe {
        let l: IApplicationDocumentLists =
            CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)?;
        l.SetAppID(&HSTRING::from(id))?;
        let v: IObjectArray = l.GetList(ADLT_RECENT, MOST as u32)?;
        let mut out = vec![];
        for i in 0..v.GetCount()? {
            if let Ok(l) = v.GetAt::<IShellLinkW>(i) {
                out.extend(entry(&l));
                continue;
            }
            let i: IShellItem = v.GetAt(i)?;
            let text = |k| -> Result<String> {
                let p = i.GetDisplayName(k)?;
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0.cast()));
                Ok(s)
            };
            let file = text(SIGDN_DESKTOPABSOLUTEPARSING)?;
            let name = text(SIGDN_NORMALDISPLAY)?;
            out.push(Entry {
                name,
                file,
                args: String::new(),
                place: String::new(),
            })
        }
        Ok::<_, Error>(out)
    };
    all().unwrap_or_default()
}
/// The app's own entries, and its last files.
pub fn list(id: &str) -> (Vec<Entry>, Vec<Entry>) {
    let dir = std::env::var_os("APPDATA").unwrap_or_default();
    let f = Path::new(&dir)
        .join("Microsoft\\Windows\\Recent\\CustomDestinations")
        .join(format!("{:x}.customDestinations-ms", crc(id)));
    let mut own = std::fs::read(f)
        .map(|d| parse(&d, read))
        .unwrap_or_default();
    own.truncate(MOST);
    let mut files = recent(id);
    files.retain(|f| !own.iter().any(|o| o.name == f.name));
    files.truncate(MOST);
    (own, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_groups() {
        // The name of Windows' file for File Explorer is well known.
        assert_eq!(
            format!("{:x}", crc("Microsoft.Windows.Explorer")),
            "f01b4d95cf55d32a"
        );
        let mut d = vec![2, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0];
        let end = [0xAB, 0xFB, 0xBF, 0xBA];
        d.extend([1, 0, 0, 0, 1, 0, 0, 0]);
        d.extend(end);
        d.extend([0, 0, 0, 0, 2, 0, b'A', 0, b'b', 0, 2, 0, 0, 0]);
        for c in [b'x', b'y'] {
            d.extend(LINK.to_values_le());
            d.extend([c, c, c])
        }
        d.extend(end);
        let one = |b: &[u8]| {
            let name = (b[0] as char).to_string();
            Some((
                Some(Entry {
                    name,
                    file: "f".into(),
                    args: "".into(),
                    place: "".into(),
                }),
                3,
            ))
        };
        let names = |d: &[u8]| {
            parse(d, one)
                .iter()
                .map(|e| e.name.clone())
                .collect::<String>()
        };
        assert_eq!(names(&d), "xy");
        // A file that ends too soon gives what was whole.
        assert_eq!(
            (names(&d[..d.len() - 9]).as_str(), names(&d[..9]).as_str()),
            ("x", "")
        );
    }
}
