//! Quanta's ears. While you hold Win+Q a program of its own takes what you say, and turns it into text on this laptop. Then it ends, and its memory is free again.
//! No sound is ever saved or sent. The engine (transcribe.cpp) and its speech model are not part of Quanta: they are the ones of the free program Handy, or your own in Quanta's folder "ears".
use crate::{safety, voice};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    ptr::null,
    sync::mpsc::*,
    thread,
    time::Duration,
};
use windows::{
    Win32::{Foundation::*, System::LibraryLoader::*, UI::WindowsAndMessaging::PostMessageW},
    core::*,
};

/// Longer than this nobody holds two keys.
const MOST: usize = voice::RATE as usize * 60;

// ---- The engine
fn inside(d: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(d).into_iter().flatten().flatten();
    all.map(|e| e.path()).collect()
}
/// The folder with the engine.
fn engine() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let mut all = vec![safety::home().join("ears"), local.join("Handy")];
    // Handy, when another app from the Store installed it.
    let apps = inside(&local.join("Packages"));
    all.extend(apps.iter().map(|p| p.join("LocalCache\\Local\\Handy")));
    all.into_iter().find(|d| d.join("transcribe.dll").is_file())
}
/// The speech model, a file of several hundred megabytes.
fn model() -> Option<PathBuf> {
    let is = |p: &PathBuf| p.extension().is_some_and(|e| e == "gguf");
    if let Some(p) = inside(&safety::home().join("ears")).into_iter().find(is) {
        return Some(p);
    }
    let hub = PathBuf::from(std::env::var_os("USERPROFILE")?).join(".cache\\huggingface\\hub");
    let name = |p: &PathBuf| p.to_string_lossy().contains("parakeet");
    let turns = inside(&hub).into_iter().filter(name);
    let turns = turns.flat_map(|p| inside(&p.join("snapshots")));
    turns.flat_map(|p| inside(&p)).find(is)
}
/// Can Quanta hear on this laptop?
pub fn able() -> bool {
    engine().is_some() && model().is_some()
}
#[repr(C)]
struct How {
    size: u64,
    backend: i32,
    device: *mut c_void,
    rest: [u64; 8],
}
struct Engine {
    lib: HMODULE,
    session: *mut c_void,
}
// It is made in one thread and then used in another, never in both.
unsafe impl Send for Engine {}
unsafe extern "C" fn hush(_: i32, _: *const c_char, _: *mut c_void) {}
type Log = unsafe extern "C" fn(i32, *const c_char, *mut c_void);
impl Engine {
    unsafe fn part<F: Copy>(lib: HMODULE, name: &str) -> std::result::Result<F, &'static str> {
        let n = CString::new(name).map_err(|_| "engine")?;
        let p = unsafe { GetProcAddress(lib, PCSTR(n.as_ptr().cast())) }.ok_or("engine")?;
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        Ok(unsafe { std::mem::transmute_copy(&p) })
    }
    fn open() -> std::result::Result<Engine, &'static str> {
        let dll = engine().ok_or("engine")?.join("transcribe.dll");
        let model = model().ok_or("model")?;
        let model = CString::new(model.to_string_lossy().as_bytes()).map_err(|_| "model")?;
        unsafe {
            let how = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
            let lib = LoadLibraryExW(&HSTRING::from(dll.as_path()), None, how);
            let lib = lib.map_err(|_| "engine")?;
            let log: unsafe extern "C" fn(Log, *mut c_void) =
                Self::part(lib, "transcribe_log_set")?;
            log(hush, std::ptr::null_mut());
            let init: unsafe extern "C" fn() -> i32 =
                Self::part(lib, "transcribe_init_backends_default")?;
            if init() != 0 {
                return Err("engine");
            }
            // The processor: it is ready at once. A graphics card needs seconds for its first sentence.
            let count: unsafe extern "C" fn() -> i32 =
                Self::part(lib, "transcribe_device_count")?;
            let get: unsafe extern "C" fn(i32) -> *mut c_void =
                Self::part(lib, "transcribe_device_get")?;
            let blank: unsafe extern "C" fn(*mut u64) =
                Self::part(lib, "transcribe_device_info_init")?;
            let info: unsafe extern "C" fn(*mut c_void, *mut u64) -> i32 =
                Self::part(lib, "transcribe_device_get_info")?;
            let mut device = std::ptr::null_mut();
            for i in 0..count() {
                let (h, mut b) = (get(i), [0u64; 32]);
                blank(b.as_mut_ptr());
                // Its kind stands after a size, four names and two amounts of memory. 0 is a processor.
                if info(h, b.as_mut_ptr()) == 0 && b[7] as u32 == 0 {
                    device = h;
                    break;
                }
            }
            if device.is_null() {
                return Err("engine");
            }
            let fresh: unsafe extern "C" fn(*mut How) =
                Self::part(lib, "transcribe_model_load_params_init")?;
            let open: unsafe extern "C" fn(
                *const c_char,
                *const How,
                *const c_void,
                *mut *mut c_void,
            ) -> i32 = Self::part(lib, "transcribe_open")?;
            let mut how: How = std::mem::zeroed();
            fresh(&mut how);
            how.device = device;
            let mut session = std::ptr::null_mut();
            if open(model.as_ptr(), &how, null(), &mut session) != 0 || session.is_null() {
                return Err("model");
            }
            Ok(Engine { lib, session })
        }
    }
    fn hear(&self, pcm: &[f32]) -> std::result::Result<String, &'static str> {
        unsafe {
            let run: unsafe extern "C" fn(*mut c_void, *const f32, i32, *const c_void) -> i32 =
                Self::part(self.lib, "transcribe_run")?;
            let text: unsafe extern "C" fn(*mut c_void) -> *const c_char =
                Self::part(self.lib, "transcribe_full_text")?;
            if run(self.session, pcm.as_ptr(), pcm.len() as i32, null()) != 0 {
                return Err("hear");
            }
            let t = text(self.session);
            if t.is_null() {
                return Ok(String::new());
            }
            Ok(CStr::from_ptr(t).to_string_lossy().trim().to_string())
        }
    }
}

// ---- The program that listens
fn say(t: &str) {
    let mut o = std::io::stdout();
    // The desktop is not there any more: stop at once.
    if writeln!(o, "{t}").and_then(|_| o.flush()).is_err() {
        std::process::exit(1)
    }
}
/// How big the green dot is for a loudness in decibels, 0 to 100.
fn big(db: f32) -> u8 {
    ((db + 58.0) * 2.6).clamp(0.0, 100.0) as u8
}
/// The sound of a simple WAV file: 16 bits, 16000 times a second, one channel. For tests, instead of the microphone.
fn wav(f: &Path) -> Option<Vec<i16>> {
    let b = std::fs::read(f).ok()?;
    let at = b.windows(4).position(|w| w == b"data")? + 8;
    let two = |c: &[u8]| i16::from_le_bytes([c[0], c[1]]);
    Some(b.get(at..)?.chunks_exact(2).map(two).collect())
}
pub fn helper() {
    let (tell, stop) = channel();
    thread::spawn(move || {
        // A word: you let go. The end: the desktop does not want it any more.
        let mut l = String::new();
        if std::io::stdin().read_line(&mut l).is_ok_and(|n| n > 0) {
            let _ = tell.send(());
            l.clear();
            let _ = std::io::stdin().read_line(&mut l);
        }
        std::process::exit(0)
    });
    // It gets ready while you talk.
    let engine = thread::spawn(Engine::open);
    let (mut pcm, mut ear): (Vec<i16>, _) = (vec![], voice::Ear::default());
    let mut left = None;
    let mut on = |p: &[i16]| {
        let (mut sum, mut n) = (0.0, 0.0f32);
        ear.hear(p, |db| {
            sum += db;
            n += 1.0
        });
        if left.is_none() {
            say(&format!("l {}", big(sum / n.max(1.0))))
        }
        pcm.extend(p);
        // The end of the last word comes a little after the keys go up.
        if left.is_none() && (stop.try_recv().is_ok() || pcm.len() > MOST) {
            left = Some(4)
        }
        left = left.map(|n| n - 1);
        left != Some(0)
    };
    let bad = match std::env::var_os("QUANTA_EARS") {
        Some(f) => {
            let mut all = wav(Path::new(&f)).unwrap_or_default();
            all.resize(MOST + voice::RATE as usize, 0);
            for p in all.chunks(voice::PIECE) {
                thread::sleep(Duration::from_millis(50));
                if !on(p) {
                    break;
                }
            }
            0
        }
        None => voice::mic(on),
    };
    match bad {
        0 => {}
        voice::NONE => return say("bad none"),
        _ => return say("bad deaf"),
    }
    let pcm: Vec<f32> = pcm.iter().map(|s| *s as f32 / 32768.0).collect();
    match engine.join().unwrap_or(Err("engine")).and_then(|e| e.hear(&pcm)) {
        Ok(t) => say(&format!("t {}", t.replace(['\r', '\n'], " "))),
        Err(e) => say(&format!("bad {e}")),
    }
    // It frees nothing by hand: Windows is quicker.
    std::process::exit(0)
}

// ---- The desktop's side of it
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// 0 to 100.
    Loud(u8),
    Text(String),
    /// "none", "deaf", "engine", "model" or "hear".
    Bad(String),
}
fn read(l: &str) -> Option<Heard> {
    let (k, rest) = l.split_once(' ')?;
    match k {
        "l" => rest.parse().ok().map(Heard::Loud),
        "t" => Some(Heard::Text(rest.trim().into())),
        "bad" => Some(Heard::Bad(rest.into())),
        _ => None,
    }
}
pub struct Ears {
    child: Child,
    to: ChildStdin,
    pub news: Receiver<Heard>,
}
impl Ears {
    /// `tell` gets `message` when there is news.
    pub fn start(tell: isize, message: u32) -> Option<Ears> {
        let mut child = Command::new(std::env::current_exe().ok()?)
            .args(["hear", &std::process::id().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .ok()?;
        let (to, from) = (child.stdin.take()?, child.stdout.take()?);
        let (tx, news) = channel();
        thread::spawn(move || {
            let all = BufReader::new(from).lines().map_while(std::io::Result::ok);
            // The last one is only read when it ended without a word.
            for h in all.filter_map(|l| read(&l)).chain([Heard::Bad("hear".into())]) {
                if tx.send(h).is_err() {
                    return;
                }
                let to = Some(HWND(tell as *mut _));
                let _ = unsafe { PostMessageW(to, message, WPARAM(0), LPARAM(0)) };
            }
        });
        Some(Ears { child, to, news })
    }
    /// You let go of the keys: now it writes down what you said.
    pub fn stop(&mut self) {
        let _ = writeln!(self.to, "stop").and_then(|_| self.to.flush());
    }
}
impl Drop for Ears {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_helper() {
        assert_eq!(read("l 37"), Some(Heard::Loud(37)));
        assert_eq!(read("t  Open Chrome. "), Some(Heard::Text("Open Chrome.".into())));
        assert_eq!(read("t "), Some(Heard::Text(String::new())));
        assert_eq!(read("bad model"), Some(Heard::Bad("model".into())));
        assert_eq!((read("x"), read("l many")), (None, None));
        assert_eq!((big(-90.0), big(0.0)), (0, 100))
    }
    /// By hand, with a folder of WAV files: QUANTA_WAVS=... Needs the engine and its model.
    #[test]
    #[ignore]
    fn real_engine() {
        let t = std::time::Instant::now();
        let e = Engine::open().unwrap();
        println!("open in {:?}", t.elapsed());
        let mut all = inside(Path::new(&std::env::var_os("QUANTA_WAVS").unwrap()));
        all.retain(|p| p.extension().is_some_and(|e| e == "wav"));
        for f in all {
            let pcm: Vec<f32> = wav(&f).unwrap().iter().map(|s| *s as f32 / 32768.0).collect();
            let t = std::time::Instant::now();
            println!("{:?} {:?}", e.hear(&pcm).unwrap(), t.elapsed())
        }
    }
}
