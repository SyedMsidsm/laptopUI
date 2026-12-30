//! More switches for quick settings: how loud each app is, battery saver, the hotspot, and Windows' own helpers.
use crate::{
    apps::{describe, program, wide},
    bits,
    deep::Key,
};
use windows::{
    Networking::{Connectivity::*, NetworkOperators::*},
    System::Power::{EnergySaverStatus, PowerManager},
    Win32::{
        Foundation::*,
        Media::Audio::*,
        System::{
            Com::*, Diagnostics::ToolHelp::*, Power::*, Registry::HKEY_CURRENT_USER,
            SystemInformation::*,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

// ---- How loud each app is
#[derive(Clone, PartialEq, Debug)]
pub struct Voice {
    pub name: String,
    /// The program file. Empty: the sounds of Windows itself.
    pub file: String,
    pub v: u8,
    pub mute: bool,
}
/// Every program that has a sound open on the output you use, with its own volume.
fn each(mut f: impl FnMut(String, &ISimpleAudioVolume)) -> Result<()> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let m: IAudioSessionManager2 = e
            .GetDefaultAudioEndpoint(eRender, eConsole)?
            .Activate(CLSCTX_ALL, None)?;
        let all = m.GetSessionEnumerator()?;
        for i in 0..all.GetCount()? {
            let Ok(s) = all
                .GetSession(i)
                .and_then(|s| s.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            if s.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                continue;
            }
            let own = s.IsSystemSoundsSession() == S_OK;
            let file = if own {
                String::new()
            } else {
                s.GetProcessId().map(program).unwrap_or_default()
            };
            if own || !file.is_empty() {
                if let Ok(v) = s.cast() {
                    f(file, &v)
                }
            }
        }
        Ok(())
    }
}
pub fn voices() -> Vec<Voice> {
    let mut v: Vec<Voice> = vec![];
    let _ = each(|file, s| {
        // One app often has several sounds open. It is one row, and as loud as its loudest.
        let n = unsafe { s.GetMasterVolume() }.map_or(0, |x| (x * 100.0).round() as u8);
        let mute = unsafe { s.GetMute() }.is_ok_and(|m| m.as_bool());
        if let Some(x) = v.iter_mut().find(|x| x.file == file) {
            x.v = x.v.max(n);
            x.mute &= mute;
            return;
        }
        let name = if file.is_empty() {
            "Windows sounds".into()
        } else {
            describe(&file)
        };
        v.push(Voice { name, file, v: n, mute })
    });
    v.sort_by_key(|v| (v.file.is_empty(), v.name.to_lowercase()));
    v
}
pub fn loud(file: &str, v: u8) {
    let _ = each(|f, s| {
        if f == file {
            let _ = unsafe { s.SetMasterVolume(v as f32 / 100.0, std::ptr::null()) };
        }
    });
}
pub fn hush(file: &str, on: bool) {
    let _ = each(|f, s| {
        if f == file {
            let _ = unsafe { s.SetMute(on, std::ptr::null()) };
        }
    });
}

// ---- Battery saver
const SUB: GUID = GUID::from_u128(0xde830923_a562_41af_a086_e3a2c6bad2da);
const LEVEL: GUID = GUID::from_u128(0xe69653ca_cf7f_4f05_aa73_cb833fa90ad4);
/// The battery levels at which Windows switches it on, as they were before you did.
const FILE: &str = "saver.txt";
fn scheme() -> Option<GUID> {
    unsafe {
        let mut p = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut p).ok().ok()?;
        let g = *p;
        LocalFree(Some(HLOCAL(p.cast())));
        Some(g)
    }
}
fn levels() -> Option<(u32, u32)> {
    let s = scheme()?;
    let (mut a, mut d) = (0, 0);
    unsafe {
        PowerReadACValueIndex(None, Some(&s), Some(&SUB), Some(&LEVEL), &mut a)
            .ok()
            .ok()?;
        WIN32_ERROR(PowerReadDCValueIndex(
            None,
            Some(&s),
            Some(&SUB),
            Some(&LEVEL),
            &mut d,
        ))
        .ok()
        .ok()?;
    }
    Some((a, d))
}
/// In this power plan, which need not be the one in use.
fn set_levels(s: GUID, (a, d): (u32, u32)) -> bool {
    let Some(now) = scheme() else { return false };
    unsafe {
        PowerWriteACValueIndex(None, &s, Some(&SUB), Some(&LEVEL), a).is_ok()
            && WIN32_ERROR(PowerWriteDCValueIndex(
                None,
                &s,
                Some(&SUB),
                Some(&LEVEL),
                d,
            ))
            .is_ok()
            && PowerSetActiveScheme(None, Some(&now)).is_ok()
    }
}
/// None: there is no battery.
pub fn saver() -> Option<bool> {
    crate::sys::battery()?;
    PowerManager::EnergySaverStatus()
        .ok()
        .map(|s| s == EnergySaverStatus::On)
}
/// The levels and their power plan. Quanta's older files did not name the plan.
fn old() -> Option<(GUID, (u32, u32))> {
    let t = bits::load(FILE)?;
    let mut v = t.split_whitespace();
    let l = (v.next()?.parse().ok()?, v.next()?.parse().ok()?);
    let plan = match v.next() {
        Some(p) => GUID::from_u128(u128::from_str_radix(p, 16).ok()?),
        None => scheme()?,
    };
    Some((plan, l))
}
/// Back to the levels from before. False: it was not Quanta that switched it on.
pub fn saver_back() -> bool {
    let Some((plan, o)) = old() else {
        return false;
    };
    let ok = set_levels(plan, o);
    if ok {
        let _ = bits::save(FILE, "");
    }
    ok
}
pub fn save_power() -> bool {
    let Some(plan) = scheme() else { return false };
    if let Some((p, _)) = old() {
        if p == plan {
            return set_levels(plan, (100, 100));
        }
        // You changed the power plan meanwhile. The other one gets its own levels back first.
        if !saver_back() {
            return false;
        }
    }
    let Some((a, d)) = levels() else { return false };
    let t = format!("{a} {d} {:x}", plan.to_u128());
    bits::save(FILE, &t).is_ok() && set_levels(plan, (100, 100))
}

// ---- Hotspot
#[derive(Clone, PartialEq, Debug)]
pub struct Spot {
    pub on: bool,
    pub name: String,
    pub key: String,
    pub guests: u32,
}
fn tether() -> Result<NetworkOperatorTetheringManager> {
    NetworkOperatorTetheringManager::CreateFromConnectionProfile(
        &NetworkInformation::GetInternetConnectionProfile()?,
    )
}
/// None: there is no internet to share.
pub fn spot() -> Option<Spot> {
    let m = tether().ok()?;
    let c = m.GetCurrentAccessPointConfiguration().ok()?;
    Some(Spot {
        on: m.TetheringOperationalState().ok()? == TetheringOperationalState::On,
        name: c.Ssid().ok()?.to_string(),
        key: c.Passphrase().ok()?.to_string(),
        guests: m.ClientCount().unwrap_or(0),
    })
}
/// Takes a few seconds.
pub fn share(on: bool) -> bool {
    let go = || {
        let m = tether()?;
        let r = if on {
            m.StartTetheringAsync()?
        } else {
            m.StopTetheringAsync()?
        };
        r.join()?.Status()
    };
    go().is_ok_and(|s| s == TetheringOperationStatus::Success)
}

// ---- Windows' own helpers
pub const LENS: usize = 0;
pub const WORDS: usize = 1;
const PROGRAMS: [&str; 3] = ["magnify.exe", "livecaptions.exe", "narrator.exe"];
/// Which of them run now.
pub fn helpers() -> [bool; 3] {
    let mut on = [false; 3];
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return on;
        };
        let mut p = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(all, &mut p).is_ok();
        while more {
            let name = wide(&p.szExeFile).to_lowercase();
            if let Some(i) = PROGRAMS.iter().position(|x| *x == name) {
                on[i] = true
            }
            more = Process32NextW(all, &mut p).is_ok()
        }
        let _ = CloseHandle(all);
    }
    on
}
/// Windows' own keys for them, sent when your program has the keyboard again.
pub fn flip_helper(i: usize, on: bool) {
    let keys: &[VIRTUAL_KEY] = match (i, on) {
        (LENS, false) => &[VK_LWIN, VK_OEM_PLUS],
        (LENS, _) => &[VK_LWIN, VK_ESCAPE],
        (WORDS, _) => &[VK_LWIN, VK_CONTROL, VK_L],
        _ => &[VK_LWIN, VK_CONTROL, VK_RETURN],
    };
    std::thread::spawn(move || {
        let mine = || crate::safety::pid(unsafe { GetForegroundWindow() }) == std::process::id();
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if !mine() {
                break;
            }
        }
        crate::sys::press(keys)
    });
}

// ---- Who listens and who looks
/// The programs that record from any microphone now. Windows' own log of this misses many of them.
fn ears() -> Result<Vec<String>> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let (mics, mut v) = (e.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?, vec![]);
        for i in 0..mics.GetCount()? {
            // One that is just going away must not hide the others.
            let sessions = || {
                let m: IAudioSessionManager2 = mics.Item(i)?.Activate(CLSCTX_ALL, None)?;
                m.GetSessionEnumerator()
            };
            let Ok(all) = sessions() else { continue };
            for i in 0..all.GetCount().unwrap_or(0) {
                let one = || {
                    let s = all.GetSession(i)?;
                    if s.GetState()? != AudioSessionStateActive {
                        return Ok(None);
                    }
                    let p = s.cast::<IAudioSessionControl2>()?.GetProcessId()?;
                    Ok::<_, Error>(Some(program(p)))
                };
                v.extend(one().ok().flatten())
            }
        }
        Ok(v)
    }
}
/// The apps that use the camera, from the log Windows keeps. Programs by their file, store apps by their key.
fn eyes() -> Vec<String> {
    const LIST: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam";
    // Something that was cut off stays "in use" for ever, but nothing goes on over a new start of Windows.
    let ago = unsafe { GetTickCount64() } * 10_000;
    let now = unsafe { GetSystemTimeAsFileTime() };
    let boot = ((now.dwHighDateTime as u64) << 32 | now.dwLowDateTime as u64).saturating_sub(ago);
    let mut v = vec![];
    for (path, loose) in [
        (LIST.to_string(), false),
        (format!("{LIST}\\NonPackaged"), true),
    ] {
        let keys = Key::open(HKEY_CURRENT_USER, &path).map_or(vec![], |k| k.keys());
        for k in keys.iter().filter(|k| *k != "NonPackaged") {
            let all = Key::open(HKEY_CURRENT_USER, &format!("{path}\\{k}"))
                .map_or(vec![], |k| k.values());
            let time = |n: &str| {
                all.iter()
                    .find(|x| x.0 == n)
                    .and_then(|x| Some(u64::from_le_bytes(x.1.get(..8)?.try_into().ok()?)))
            };
            if time("LastUsedTimeStop") == Some(0)
                && time("LastUsedTimeStart").is_some_and(|t| t > boot)
            {
                v.push(if loose {
                    k.replace('#', "\\")
                } else {
                    k.clone()
                })
            }
        }
    }
    v
}
/// The names of the apps that use the microphone, and of the ones that use the camera.
pub fn users() -> [Vec<String>; 2] {
    [ears().unwrap_or_default(), eyes()].map(|v| {
        let mut v: Vec<String> = v
            .iter()
            .filter(|f| !f.is_empty())
            .map(|f| {
                if f.contains('\\') {
                    describe(f)
                } else {
                    short(f)
                }
            })
            .collect();
        v.sort();
        v.dedup();
        v
    })
}
/// A store app's own name out of its key: Microsoft.WindowsCamera_8wekyb3d8bbwe.
fn short(key: &str) -> String {
    let n = key.split('_').next().unwrap_or(key);
    n.rsplit('.').next().unwrap_or(n).into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_only() {
        // Nothing is switched here: it only has to answer.
        let l = super::levels().expect("no battery saver levels");
        assert!(l.0 <= 100 && l.1 <= 100);
        println!(
            "{l:?} saver {:?} voices {:?} helpers {:?} hotspot {}",
            super::saver(),
            super::voices().len(),
            super::helpers(),
            super::spot().is_some()
        )
    }
}
