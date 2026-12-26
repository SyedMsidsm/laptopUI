//! What stays Windows' own, in Quanta's look: the page where you type your password, and Windows' accent colour.
//! Each keeps what was there before, and gives it back.
use crate::{bits, gfx::*, pics, safety, sky::Stars};
use std::{fs, path::PathBuf};
use windows::{
    Storage::{StorageFile, Streams::*},
    System::UserProfile::LockScreen,
    Win32::{
        Foundation::*,
        Graphics::Direct2D::{Common::*, *},
        System::{Com::*, Registry::*},
        UI::WindowsAndMessaging::*,
    },
    core::*,
};

// ---- The lock page
fn old() -> PathBuf {
    safety::mine().join("lock-old.jpg")
}
/// Windows shows a new picture every day. Then there is no picture to keep.
const DAILY: (&str, &str) = (
    "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager",
    "RotatingLockScreenEnabled",
);
pub fn locked() -> bool {
    bits::load("lock.txt").is_some()
}
/// Stars, and the ring with its green dot, as large as your screen.
fn draw(g: &Gfx, w: u32, h: u32) -> Option<pics::Img> {
    let (x, y) = (w as f32, h as f32);
    let stars = Stars::sky(g, x, y);
    let b = g.keep(w, h, || {
        g.fill(Rect::new(0.0, 0.0, x, y), (SPACE, 1.0));
        if let Some(s) = &stars {
            s.draw(g, 0.0, 1.0)
        }
        // Windows writes the time above, and your name and the box below.
        let k = y * 0.17 / 20.0;
        g.at(k, x / 2.0 - 10.0 * k, y * 0.46 - 10.0 * k, || {
            g.icon(crate::ring::MARK, 10.0, 10.0, 20.0, 0.0, (INK, 1.0), true);
            g.dot(15.03, 15.03, 2.67, (GREEN, 1.0))
        })
    })?;
    unsafe {
        let size = D2D_SIZE_U {
            width: w,
            height: h,
        };
        let how = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: b.GetPixelFormat(),
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: Default::default(),
        };
        let to = g.dc.CreateBitmap(size, None, 0, &how).ok()?;
        to.CopyFromBitmap(None, &b, None).ok()?;
        let m = to.Map(D2D1_MAP_OPTIONS_READ).ok()?;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for r in 0..h {
            let l = std::slice::from_raw_parts(m.bits.add((r * m.pitch) as usize), w as usize * 4);
            px.extend(l.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]))
        }
        let _ = to.Unmap();
        Some(pics::Img { w, h, px })
    }
}
fn show(f: &std::path::Path) -> Result<()> {
    let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(f))?.join()?;
    LockScreen::SetImageFileAsync(&f)?.join()
}
fn now() -> Result<Vec<u8>> {
    let s = LockScreen::GetImageStream()?;
    let n = s.Size()? as u32;
    let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
    r.LoadAsync(n)?.join()?;
    let mut v = vec![0; n as usize];
    r.ReadBytes(&mut v)?;
    Ok(v)
}
/// On a thread, because writing the picture takes a moment. Nothing changes when the old picture can't be kept.
pub fn lock(g: &Gfx, w: u32, h: u32) {
    if locked() {
        return;
    }
    let Some(i) = draw(g, w, h) else { return };
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let daily = number(DAILY) == Some(1);
        let kept = now().is_ok_and(|v| !v.is_empty() && fs::write(old(), v).is_ok());
        let new = safety::mine().join("lock.png");
        let _ = (kept || daily)
            && pics::png(&i).is_ok_and(|v| fs::write(&new, v).is_ok())
            && bits::save("lock.txt", if daily { "daily" } else { "picture" }).is_ok()
            && (show(&new).is_ok() || fs::remove_file(safety::mine().join("lock.txt")).is_err());
    });
}
/// Your own picture comes back.
pub fn unlock() {
    let Some(how) = bits::load("lock.txt") else {
        return;
    };
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // Without a kept picture there is nothing to show, and Windows takes its next one.
    let shown = !old().exists() || show(&old()).is_ok();
    if how == "daily" {
        set_number(DAILY, 1)
    }
    if shown {
        for f in ["lock.txt", "lock.png", "lock-old.jpg"] {
            let _ = fs::remove_file(safety::mine().join(f));
        }
    }
}

// ---- Registry
fn number((key, name): (&str, &str)) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut v).cast()),
            Some(&mut n),
        )
    };
    (r == ERROR_SUCCESS).then_some(v)
}
fn put((key, name): (&str, &str), kind: REG_VALUE_TYPE, v: &[u8]) {
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            kind.0,
            Some(v.as_ptr().cast()),
            v.len() as u32,
        );
    }
}
fn set_number(at: (&str, &str), v: u32) {
    put(at, REG_DWORD, &v.to_le_bytes())
}

// ---- Windows' accent colour
const DWM: &str = "Software\\Microsoft\\Windows\\DWM";
const ACCENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent";
const LIGHT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
/// Blue, green, red order, see-through first. The last one picks a colour from your wallpaper, so it goes off.
const NUMBERS: [((&str, &str), u32); 7] = [
    ((DWM, "AccentColor"), 0xFF5AFF39),
    ((DWM, "ColorizationColor"), 0xC439FF5A),
    ((DWM, "ColorizationAfterglow"), 0xC439FF5A),
    ((ACCENT, "AccentColorMenu"), 0xFF2F9A1E),
    ((ACCENT, "StartColorMenu"), 0xFF1F6613),
    ((LIGHT, "ColorPrevalence"), 0),
    (("Control Panel\\Desktop", "AutoColorization"), 0),
];
const PALETTE: (&str, &str) = (ACCENT, "AccentPalette");
/// From light to dark, as Windows keeps them. The middle one is for buttons with white words on them.
const SHADES: [u32; 8] = [
    0xB4FFC2, 0x7DFF94, 0x39FF5A, 0x1E9A2F, 0x178026, 0x13661F, 0x0D4A16, 0x5A6164,
];
fn palette() -> Option<Vec<u8>> {
    let (mut v, mut n) = ([0u8; 64], 64u32);
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(PALETTE.0),
            &HSTRING::from(PALETTE.1),
            RRF_RT_REG_BINARY,
            None,
            Some(v.as_mut_ptr().cast()),
            Some(&mut n),
        )
    };
    (r == ERROR_SUCCESS).then(|| v[..n as usize].to_vec())
}
pub fn green() -> bool {
    bits::load("accent.txt").is_some()
}
fn tell() {
    let t = w!("ImmersiveColorSet");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(t.as_ptr() as isize),
            SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG,
            300,
            None,
        );
    }
}
/// The old colours as text: a line for each, empty when there was none.
fn keep(n: &[Option<u32>], p: Option<&[u8]>) -> String {
    let mut s: Vec<String> = n
        .iter()
        .map(|n| n.map_or(String::new(), |n| n.to_string()))
        .collect();
    s.push(p.map_or(String::new(), |p| {
        p.iter().map(|b| format!("{b:02x}")).collect()
    }));
    s.join("\n")
}
fn kept(s: &str) -> Option<(Vec<Option<u32>>, Option<Vec<u8>>)> {
    let l: Vec<&str> = s.split('\n').collect();
    let (p, n) = l.split_last().filter(|l| l.1.len() == NUMBERS.len())?;
    let hex = |i: usize| u8::from_str_radix(p.get(i..i + 2)?, 16).ok();
    let p = (!p.is_empty()).then(|| (0..p.len()).step_by(2).filter_map(hex).collect());
    Some((n.iter().map(|n| n.parse().ok()).collect(), p))
}
/// Sent to every window, so it runs on a thread.
pub fn paint() {
    std::thread::spawn(|| {
        if green() {
            return;
        }
        let old: Vec<_> = NUMBERS.iter().map(|n| number(n.0)).collect();
        // Nothing changes when the old colours can't be kept.
        if bits::save("accent.txt", &keep(&old, palette().as_deref())).is_err() {
            return;
        }
        NUMBERS.iter().for_each(|n| set_number(n.0, n.1));
        let p = SHADES
            .iter()
            .flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 0]);
        put(PALETTE, REG_BINARY, &p.collect::<Vec<_>>());
        tell()
    });
}
pub fn unpaint() {
    let Some((n, p)) = bits::load("accent.txt").as_deref().and_then(kept) else {
        return;
    };
    let gone = |(k, v): (&str, &str)| unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(k), &HSTRING::from(v));
    };
    for (at, old) in NUMBERS.iter().zip(n) {
        match old {
            Some(v) => set_number(at.0, v),
            None => gone(at.0),
        }
    }
    match p {
        Some(p) => put(PALETTE, REG_BINARY, &p),
        None => gone(PALETTE),
    }
    let _ = fs::remove_file(safety::mine().join("accent.txt"));
    tell()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Only draws it. Windows' own page stays as it is.
    #[test]
    fn lock_picture() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let g = Gfx::new().unwrap();
        let i = draw(&g, 640, 360).unwrap();
        assert_eq!(i.px.len(), 640 * 360 * 4);
        let green = |p: &[u8]| p[1] > 240 && p[0] < 90;
        let at = i.px.chunks_exact(4).position(green).unwrap();
        // The dot is to the right of the middle, in the upper half of what is left free.
        assert!(at % 640 > 320 && (150..230).contains(&(at / 640)), "{at}");
        if let Some(f) = std::env::var_os("QUANTA_PICTURE") {
            let i = draw(&g, 1920, 1080).unwrap();
            fs::write(f, pics::png(&i).unwrap_or_default()).unwrap()
        }
    }
    #[test]
    fn old_colours() {
        let n = [Some(7), None, Some(u32::MAX), None, Some(0), None, Some(1)];
        let s = keep(&n, Some(&[0, 255, 16]));
        assert_eq!(kept(&s), Some((n.to_vec(), Some(vec![0, 255, 16]))));
        assert_eq!(kept(&keep(&n, None)), Some((n.to_vec(), None)));
        assert_eq!(kept("7\n8"), None);
    }
}
