//! Converting files. A helper program does it, one for each time the ring opens, and it goes away with it.
//! It hears lines on its input and answers with lines. When the input ends, it stops and cleans up.
use crate::{
    lines, media,
    office::{self, App},
    paper, pdf, pics, words,
};
use std::{
    collections::VecDeque,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{Receiver, TryRecvError, channel},
    },
};
use windows::{
    Win32::{Storage::FileSystem::*, System::Power::*},
    core::HSTRING,
};

/// Also asked for by the video part: a second try would not help.
pub const FULL: &str = "There is no space left on this drive";
/// Why it did not work, in words for you.
#[derive(Debug, Clone, PartialEq)]
pub struct Fail(pub String);
pub type Res<T> = Result<T, Fail>;
pub fn say(t: &str) -> Fail {
    Fail(t.into())
}
impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Fail {
        use std::io::ErrorKind::*;
        say(match e.kind() {
            NotFound => "The file is not there any more",
            PermissionDenied => "Windows does not let me read or write here",
            StorageFull => FULL,
            _ if e.raw_os_error() == Some(32) => "Another program is using this file",
            _ => "The file could not be read or written",
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum To {
    Pdf,
    One,
    Word,
    Text,
    Md,
    Epub,
    Pics,
    Split,
    Png,
    Jpg,
    Webp,
    Svg,
    Small,
    Csv,
    Mp4,
    Mp3,
    M4a,
    Wav,
    Flac,
    /// Not the converter's work: the desktop keeps a copy.
    Keep,
}
use To::*;
const ALL: [(To, &str); 19] = [
    (Pdf, "pdf"),
    (One, "one"),
    (Word, "docx"),
    (Text, "txt"),
    (Md, "md"),
    (Epub, "epub"),
    (Pics, "pics"),
    (Split, "split"),
    (Png, "png"),
    (Jpg, "jpg"),
    (Webp, "webp"),
    (Svg, "svg"),
    (Small, "small"),
    (Csv, "csv"),
    (Mp4, "mp4"),
    (Mp3, "mp3"),
    (M4a, "m4a"),
    (Wav, "wav"),
    (Flac, "flac"),
];
impl To {
    pub fn key(self) -> &'static str {
        ALL.iter().find(|a| a.0 == self).unwrap().1
    }
    fn of(k: &str) -> Option<To> {
        ALL.iter().find(|a| a.1 == k).map(|a| a.0)
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Pdf,
    Word,
    Point,
    Excel,
    Text,
    Pic,
    Svg,
    Video,
    Sound,
}
pub fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
pub fn sort(p: &Path) -> Option<Sort> {
    Some(match ext(p).as_str() {
        "pdf" => Sort::Pdf,
        "doc" | "docx" => Sort::Word,
        "ppt" | "pptx" => Sort::Point,
        "xls" | "xlsx" => Sort::Excel,
        "txt" | "md" => Sort::Text,
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tif" | "tiff" => Sort::Pic,
        "svg" => Sort::Svg,
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "wmv" => Sort::Video,
        "mp3" | "wav" | "m4a" | "flac" | "wma" => Sort::Sound,
        _ => return None,
    })
}
/// What one file can become.
fn single(p: &Path) -> Vec<To> {
    let mut v = match sort(p) {
        Some(Sort::Pdf) => vec![Word, Text, Md, Epub, Pics, Split, Small],
        Some(Sort::Word) => vec![Pdf, Text, Md, Epub],
        Some(Sort::Point) => vec![Pdf, Pics, Text],
        Some(Sort::Excel) => vec![Pdf, Csv],
        Some(Sort::Text) => vec![Pdf, Word, Epub],
        Some(Sort::Pic) => vec![Pdf, Png, Jpg, Webp, Svg, Small],
        Some(Sort::Svg) => vec![Pdf, Png, Jpg, Webp],
        Some(Sort::Video) => vec![Mp4, Small, Mp3],
        Some(Sort::Sound) => vec![Mp3, M4a, Wav, Flac],
        None => vec![],
    };
    let e = ext(p);
    v.retain(|t| match t {
        Jpg => e != "jpg" && e != "jpeg",
        // A GIF may move, and would stop moving.
        Small => e != "gif",
        _ => e != t.key(),
    });
    v
}
/// The Office program that has to help.
fn needs(p: &Path, t: To) -> Option<App> {
    match (sort(p)?, ext(p).as_str()) {
        (Sort::Word, e) if e == "doc" || matches!(t, Pdf | One) => Some(App::Word),
        (Sort::Point, e) if e == "ppt" || matches!(t, Pdf | One | Pics) => Some(App::Point),
        (Sort::Excel, _) if t != Csv => Some(App::Excel),
        _ => None,
    }
}
/// What all these files can become. Files that can't be read are left out before.
pub fn choices(f: &[PathBuf]) -> Vec<To> {
    let has = [App::Word, App::Excel, App::Point].map(|a| (a, a.there()));
    choices_with(f, |a| has.contains(&(a, true)))
}
fn choices_with(f: &[PathBuf], there: impl Fn(App) -> bool) -> Vec<To> {
    let Some(first) = f.first() else {
        return vec![];
    };
    let can = |p: &Path, t: To| needs(p, t).is_none_or(&there);
    let mut v = single(first);
    v.retain(|t| can(first, *t));
    if f.len() == 1 {
        return v;
    }
    v.retain(|t| *t != Split && f.iter().all(|p| single(p).contains(t) && can(p, *t)));
    // The dial looks at the first file. It says nothing about files of another kind.
    if f.iter().any(|p| sort(p) != sort(first)) {
        v.retain(|t| *t != Small)
    }
    // Pictures belong together in one PDF, not in one each.
    if f.iter()
        .any(|p| matches!(sort(p), Some(Sort::Pic | Sort::Svg)))
    {
        v.retain(|t| *t != Pdf)
    }
    let film = |p: &Path| matches!(sort(p), Some(Sort::Video | Sort::Sound));
    if f.iter().all(|p| can(p, One) && !film(p)) {
        v.insert(0, One)
    }
    v
}

// ---- Where the result goes
static STOP: AtomicBool = AtomicBool::new(false);
/// Ends the work when you pressed Cancel.
pub fn go() -> Res<()> {
    if STOP.load(SeqCst) {
        Err(say(""))
    } else {
        Ok(())
    }
}
/// A name for the unfinished result, next to the file. The desktop sweeps it up if this program breaks.
pub fn unfinished(dir: &Path, helper: u32) -> PathBuf {
    dir.join(format!("~quanta-{helper}.tmp"))
}
struct Half(PathBuf);
impl Drop for Half {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn half(dir: &Path) -> Half {
    Half(unfinished(dir, std::process::id()))
}
fn stem(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn folder(p: &Path) -> Res<&Path> {
    p.parent()
        .ok_or_else(|| say("The file is not there any more"))
}
/// `name.ext`, `name (2).ext` and so on.
fn names(name: &str, ext: &str) -> impl Iterator<Item = String> {
    let (n, e) = (
        name.to_string(),
        if ext.is_empty() {
            String::new()
        } else {
            format!(".{ext}")
        },
    );
    (1..1000).map(move |i| {
        if i == 1 {
            format!("{n}{e}")
        } else {
            format!("{n} ({i}){e}")
        }
    })
}
/// Gives the finished file its name. Windows itself refuses when that name is taken, so nothing is ever replaced.
fn keep(h: Half, dir: &Path, name: &str, ext: &str) -> Res<PathBuf> {
    go()?;
    for n in names(name, ext) {
        let to = dir.join(n);
        match unsafe {
            MoveFileExW(
                &HSTRING::from(h.0.as_path()),
                &HSTRING::from(to.as_path()),
                MOVEFILE_WRITE_THROUGH,
            )
        } {
            Ok(()) => return Ok(to),
            Err(_) if to.symlink_metadata().is_ok() => {}
            Err(_) => return Err(std::io::Error::last_os_error().into()),
        }
    }
    Err(say("There are too many files with this name"))
}
fn put(b: &[u8], dir: &Path, name: &str, ext: &str) -> Res<PathBuf> {
    let h = half(dir);
    std::fs::write(&h.0, b)?;
    keep(h, dir, name, ext)
}
/// A new folder for many results. If something goes wrong it disappears again, with only what was put in here.
struct Many {
    dir: PathBuf,
    files: Vec<PathBuf>,
    done: bool,
}
impl Many {
    fn new(beside: &Path, name: &str) -> Res<Many> {
        for n in names(name, "") {
            let dir = beside.join(n);
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    return Ok(Many {
                        dir,
                        files: vec![],
                        done: false,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(say("There are too many folders with this name"))
    }
    fn add(&mut self, b: &[u8], name: &str, ext: &str) -> Res<()> {
        let f = put(b, &self.dir, name, ext)?;
        self.files.push(f);
        Ok(())
    }
    fn end(mut self) -> PathBuf {
        self.done = true;
        self.dir.clone()
    }
}
impl Drop for Many {
    fn drop(&mut self) {
        if !self.done {
            for f in &self.files {
                let _ = std::fs::remove_file(f);
            }
            let _ = std::fs::remove_dir(&self.dir);
        }
    }
}

// ---- Converting
/// How far it is: this file's part, 0 to 1.
type Step<'a> = &'a mut dyn FnMut(f32);
pub struct How<'a> {
    pub q: u8,
    pub cuts: &'a [u32],
}
pub fn bench(helper: u32) -> PathBuf {
    std::env::temp_dir().join(format!("quanta-{helper}"))
}
/// A place for files in between. It goes away by itself.
struct Bench(PathBuf);
impl Bench {
    fn new() -> Res<Bench> {
        let d = bench(std::process::id());
        std::fs::create_dir_all(&d)?;
        Ok(Bench(d))
    }
}
impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn doc(p: &Path, step: Step) -> Res<words::Doc> {
    let d = match (sort(p), ext(p).as_str()) {
        (Some(Sort::Pdf), _) => lines::read(p, |i, n| step(i as f32 / n as f32 * 0.8))?,
        (_, "docx") => locked(p).and_then(|()| words::docx(p))?,
        (_, "pptx") => locked(p).and_then(|()| words::pptx(p))?,
        (_, "doc" | "ppt") => {
            let b = Bench::new()?;
            let (app, e) = if ext(p) == "doc" {
                (App::Word, "docx")
            } else {
                (App::Point, "pptx")
            };
            let to = b.0.join(format!("new.{e}"));
            office::save(app, p, &to, true)?;
            if e == "docx" {
                words::docx(&to)?
            } else {
                words::pptx(&to)?
            }
        }
        (_, "md") => words::from_md(&words::text_of(&std::fs::read(p)?), p.parent()),
        _ => words::from_text(&words::text_of(&std::fs::read(p)?)),
    };
    step(0.8);
    go()?;
    Ok(d)
}
/// The new Office files are packed. With a password they look different.
fn locked(p: &Path) -> Res<()> {
    let mut b = [0; 4];
    let _ = std::io::Read::read(&mut std::fs::File::open(p)?, &mut b);
    if b == [0xD0, 0xCF, 0x11, 0xE0] {
        Err(say("This file has a password"))
    } else {
        Ok(())
    }
}
fn picture(p: &Path) -> Res<pics::Img> {
    if sort(p) == Some(Sort::Svg) {
        pics::svg(p)
    } else {
        pics::load(p)
    }
}
/// Any file as a PDF, written to this place.
fn as_pdf(p: &Path, to: &Path, step: Step) -> Res<()> {
    match sort(p) {
        Some(Sort::Pic) => {
            let mut d = pdf::picture(p, &ext(p))?;
            let f = std::fs::File::create(to)?;
            d.compress();
            d.save_to(&mut std::io::BufWriter::new(f))?
        }
        Some(Sort::Svg) => std::fs::write(to, pics::svg_pdf(p)?)?,
        Some(Sort::Text) => paper::print(&doc(p, step)?, to)?,
        Some(Sort::Word) => office::save(App::Word, p, to, false)?,
        Some(Sort::Point) => office::save(App::Point, p, to, false)?,
        Some(Sort::Excel) => office::save(App::Excel, p, to, false)?,
        _ => return Err(say("This can't become a PDF")),
    }
    go()
}
/// One file becomes one new file, or a folder of them.
pub fn one(p: &Path, to: To, how: &How, step: Step) -> Res<PathBuf> {
    let (dir, name) = (folder(p)?, stem(p));
    step(0.05);
    go()?;
    match to {
        Keep => Err(say("")),
        Pdf => {
            let b = Bench::new()?;
            let f = b.0.join("new.pdf");
            as_pdf(p, &f, step)?;
            let h = half(dir);
            std::fs::copy(&f, &h.0)?;
            keep(h, dir, &name, "pdf")
        }
        Word => put(&words::to_docx(&doc(p, step)?)?, dir, &name, "docx"),
        Text => put(words::to_text(&doc(p, step)?).as_bytes(), dir, &name, "txt"),
        Md => put(words::to_md(&doc(p, step)?).as_bytes(), dir, &name, "md"),
        Epub => put(&words::to_epub(&doc(p, step)?, &name)?, dir, &name, "epub"),
        Png => put(&pics::png(&picture(p)?)?, dir, &name, "png"),
        Jpg => put(&pics::jpg(&picture(p)?, 0.92)?, dir, &name, "jpg"),
        Webp => put(&pics::webp(&picture(p)?, 0.86)?, dir, &name, "webp"),
        Svg => put(pics::trace(&pics::load(p)?)?.as_bytes(), dir, &name, "svg"),
        Mp4 | Mp3 | M4a | Wav | Flac => {
            let h = half(dir);
            media::make(p, &h.0, to, how.q, step)?;
            let f = keep(h, dir, &name, to.key())?;
            if sort(p) == Some(Sort::Sound) {
                let _ = media::names(p, &f);
            }
            Ok(f)
        }
        Small if sort(p) == Some(Sort::Video) => {
            let h = half(dir);
            media::make(p, &h.0, to, how.q, step)?;
            if h.0.metadata()?.len() >= p.metadata()?.len() {
                return Err(say("This video is already small"));
            }
            keep(h, dir, &format!("{name} (small)"), "mp4")
        }
        Small if sort(p) == Some(Sort::Pdf) => {
            // The look at the end takes a moment too.
            let b = pdf::Slim::open(p)?.write(how.q, &mut |k| step(k * 0.8))?;
            if b.len() as u64 >= p.metadata()?.len() {
                return Err(say("This PDF can't get smaller"));
            }
            let h = half(dir);
            std::fs::write(&h.0, b)?;
            if !pdf::alike(p, &h.0)? {
                return Err(say("This PDF can't get smaller without losing something"));
            }
            keep(h, dir, &format!("{name} (small)"), "pdf")
        }
        Small => {
            let was = p.metadata()?.len();
            let (b, e) = pics::small(&pics::load(p)?, &ext(p), how.q, was)?;
            if b.len() as u64 >= was {
                return Err(say("This picture is already small"));
            }
            put(&b, dir, &format!("{name} (small)"), &e)
        }
        Csv => csv(p, dir, &name),
        Split => {
            let mut m = Many::new(dir, &format!("{name} (split)"))?;
            let n = how.cuts.len() as f32 + 1.0;
            pdf::split(p, how.cuts, |a, b, v| {
                let t = if a == b {
                    format!("{name}, page {a}")
                } else {
                    format!("{name}, pages {a} to {b}")
                };
                m.add(&v, &t, "pdf")?;
                step(m.files.len() as f32 / n);
                go()
            })?;
            Ok(m.end())
        }
        Pics => {
            let b = Bench::new()?;
            let mut from = p.to_path_buf();
            if sort(p) == Some(Sort::Point) {
                from = b.0.join("new.pdf");
                as_pdf(p, &from, step)?
            }
            let d = pdf::Pages::open(&from)?;
            let n = d.count();
            // As sharp as a good print, and never a giant picture.
            let sharp = |long: f32| (long * 2.0).clamp(1600.0, 5000.0);
            if n == 1 {
                return put(&d.png(0, sharp)?, dir, &name, "png");
            }
            let word = if sort(p) == Some(Sort::Point) {
                "slide"
            } else {
                "page"
            };
            let wide = n.to_string().len();
            let mut m = Many::new(dir, &format!("{name} (pictures)"))?;
            for i in 0..n {
                go()?;
                m.add(
                    &d.png(i, sharp)?,
                    &format!("{name}, {word} {:0wide$}", i + 1),
                    "png",
                )?;
                step((i + 1) as f32 / n as f32)
            }
            Ok(m.end())
        }
        One => Err(say("This needs more than one file")),
    }
}
/// All of them in one PDF, in this order. It is named after the first one.
pub fn merged(f: &[PathBuf], step: &mut dyn FnMut(usize)) -> Res<PathBuf> {
    let b = Bench::new()?;
    let mut all = vec![];
    for (i, p) in f.iter().enumerate() {
        step(i);
        go()?;
        let name = |e: Fail| {
            if e.0.is_empty() {
                e
            } else {
                say(&format!(
                    "{}: {}",
                    p.file_name().unwrap_or_default().to_string_lossy(),
                    e.0
                ))
            }
        };
        all.push(match sort(p) {
            Some(Sort::Pdf) => pdf::open(p).map_err(name)?,
            Some(Sort::Pic) => pdf::picture(p, &ext(p)).map_err(name)?,
            _ => {
                let to = b.0.join(format!("{i}.pdf"));
                as_pdf(p, &to, &mut |_| {}).map_err(name)?;
                pdf::open(&to).map_err(name)?
            }
        })
    }
    let v = pdf::join(all)?;
    let first = f.first().ok_or_else(|| say("There is no file"))?;
    put(
        &v,
        folder(first)?,
        &format!("{} (merged)", stem(first)),
        "pdf",
    )
}
/// Each sheet becomes one file. Only the values, no colours and no sums.
fn csv(p: &Path, dir: &Path, name: &str) -> Res<PathBuf> {
    use calamine::{Data, Reader};
    if ext(p) == "xlsx" {
        locked(p)?
    }
    let bad = |e: calamine::Error| {
        say(if format!("{e:?}").contains("Password") {
            "This file has a password"
        } else {
            "This Excel file is damaged"
        })
    };
    let mut w = calamine::open_workbook_auto(p).map_err(bad)?;
    let mut all = vec![];
    for s in w.sheet_names() {
        let r = w.worksheet_range(&s).map_err(bad)?;
        if r.is_empty() {
            continue;
        }
        // Excel knows by this mark that Urdu and other letters are saved the new way.
        let mut o = String::from("\u{FEFF}");
        // Cells before the first full one count too, or the columns move.
        let (top, left) = r.start().unwrap_or_default();
        o += &"\r\n".repeat(top as usize);
        for row in r.rows() {
            o += &",".repeat(left as usize);
            for (i, c) in row.iter().enumerate() {
                if i > 0 {
                    o.push(',')
                }
                let t = match c {
                    Data::DateTime(d) if d.is_datetime() => {
                        let (y, m, d, h, i, s, _) = d.to_ymd_hms_milli();
                        if (h, i, s) == (0, 0, 0) {
                            format!("{y:04}-{m:02}-{d:02}")
                        } else {
                            format!("{y:04}-{m:02}-{d:02} {h:02}:{i:02}:{s:02}")
                        }
                    }
                    c => c.to_string(),
                };
                if t.contains([',', '"', '\n', '\r']) {
                    o += &format!("\"{}\"", t.replace('"', "\"\""))
                } else {
                    o += &t
                }
            }
            o += "\r\n"
        }
        all.push((s, o))
    }
    match &all[..] {
        [] => Err(say("There is nothing in this file")),
        [(_, o)] => put(o.as_bytes(), dir, name, "csv"),
        _ => {
            let mut m = Many::new(dir, &format!("{name} (sheets)"))?;
            for (s, o) in &all {
                // A sheet's name can hold signs that a file's name can't.
                let s: String = s
                    .chars()
                    .map(|c| {
                        if "<>:\"/\\|?*".contains(c) || c.is_control() {
                            ' '
                        } else {
                            c
                        }
                    })
                    .collect();
                m.add(
                    o.as_bytes(),
                    &format!("{name}, {}", s.trim().trim_end_matches('.')),
                    "csv",
                )?
            }
            Ok(m.end())
        }
    }
}

// ---- The helper program
fn tell(t: String) {
    let mut o = std::io::stdout().lock();
    // Nobody listens any more: the work ends at the next step.
    if o.write_all((t + "\n").as_bytes())
        .and_then(|()| o.flush())
        .is_err()
    {
        STOP.store(true, SeqCst)
    }
}
pub fn helper() {
    use windows::Win32::System::Com::*;
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines() {
            let Ok(l) = l else { break };
            if tx.send(l).is_err() {
                break;
            }
        }
        STOP.store(true, SeqCst);
        drop(tx);
        // Office finishes what it does and closes by itself. If it hangs, it is ended.
        std::thread::sleep(std::time::Duration::from_secs(25));
        office::kill();
        std::process::exit(1)
    });
    listen(rx);
    std::process::exit(0)
}
/// What the dial looks at while you turn it.
enum Dial {
    Pic(pics::Img),
    Video(media::Look),
    Pdf(pdf::Slim),
}
impl Dial {
    fn open(p: &Path) -> Res<Dial> {
        Ok(match sort(p) {
            Some(Sort::Video) => Dial::Video(media::look(p)?),
            Some(Sort::Pdf) => Dial::Pdf(pdf::Slim::open(p)?),
            _ => Dial::Pic(pics::load(p)?),
        })
    }
    /// How big the file gets at this place.
    fn size(&mut self, p: &Path, q: u8) -> Res<u64> {
        Ok(match self {
            Dial::Pic(i) => pics::small(i, &ext(p), q, p.metadata()?.len())?.0.len() as u64,
            Dial::Video(l) => l.guess(q),
            Dial::Pdf(s) => s.guess(q),
        })
    }
}
fn listen(rx: Receiver<String>) {
    let mut wait: VecDeque<String> = VecDeque::new();
    let mut dial: Option<(PathBuf, Dial)> = None;
    // Pictures you still wait to see. Everything else goes first.
    let mut looks: VecDeque<PathBuf> = VecDeque::new();
    loop {
        let next = match wait.pop_front() {
            Some(l) => Ok(l),
            None if looks.is_empty() => rx.recv().map_err(|_| TryRecvError::Disconnected),
            None => rx.try_recv(),
        };
        let l = match next {
            Ok(l) => l,
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {
                let p = looks.pop_front().unwrap_or_default();
                if let Ok(i) = picture(&p).map(|i| i.fit(260)) {
                    tell(format!(
                        "look\t{}\t{}\t{}\t{}",
                        i.w,
                        i.h,
                        hex(&i.px),
                        p.display()
                    ))
                }
                continue;
            }
        };
        let a: Vec<&str> = l.split('\t').collect();
        let paths = |from: usize| {
            a.get(from..)
                .unwrap_or_default()
                .iter()
                .map(PathBuf::from)
                .collect::<Vec<_>>()
        };
        match a[0] {
            // How many pages a PDF has.
            "about" => {
                for p in paths(1) {
                    let n = if ext(&p) == "pdf" {
                        pdf::Pages::open(&p).map_or(0, |d| d.count())
                    } else {
                        0
                    };
                    if n > 0 {
                        tell(format!("about\t{n}\t{}", p.display()))
                    }
                    if matches!(sort(&p), Some(Sort::Pic | Sort::Svg)) {
                        looks.push_back(p)
                    }
                }
            }
            // Small pictures of all pages, for Split.
            "pages" => {
                let r = paths(1).first().map(|p| pdf::Pages::open(p));
                match r {
                    Some(Ok(d)) => {
                        // shortcut: only the first 400 pages get a picture, the rest stay white.
                        for i in 0..d.count().min(400) {
                            if STOP.load(SeqCst) {
                                return;
                            }
                            // A new wish is more important than more pictures.
                            if let Ok(l) = rx.try_recv() {
                                wait.push_back(l);
                                break;
                            }
                            let Ok(p) = d.png(i, |_| 130.0).and_then(|b| pics::read(&b)) else {
                                continue;
                            };
                            tell(format!("page\t{i}\t{}\t{}\t{}", p.w, p.h, hex(&p.px)))
                        }
                    }
                    Some(Err(e)) => tell(format!("fail\t{}", e.0)),
                    None => {}
                }
            }
            // How small the file gets at this place of the dial.
            "size" => {
                let (Some(q), Some(p)) = (a.get(1).and_then(|q| q.parse::<u8>().ok()), a.get(2))
                else {
                    continue;
                };
                // While you turn, only the newest place counts.
                let more: Vec<String> = rx.try_iter().collect();
                if !more.is_empty() {
                    wait.extend(newest(l.clone(), more));
                    continue;
                }
                let p = PathBuf::from(p);
                let mut d = match dial.take().filter(|d| d.0 == p) {
                    Some((_, d)) => Ok(d),
                    None => Dial::open(&p),
                };
                match d
                    .as_mut()
                    .map_err(|e| e.clone())
                    .and_then(|d| d.size(&p, q))
                {
                    Ok(n) => tell(format!("size\t{q}\t{n}")),
                    Err(e) => tell(format!("fail\t{}", e.0)),
                }
                dial = d.ok().map(|d| (p, d))
            }
            "run" => {
                dial = None;
                looks.clear();
                let (Some(to), Some(q), Some(cuts)) = (
                    a.get(1).and_then(|k| To::of(k)),
                    a.get(2).and_then(|q| q.parse().ok()),
                    a.get(3),
                ) else {
                    continue;
                };
                let cuts: Vec<u32> = cuts.split(',').filter_map(|c| c.parse().ok()).collect();
                work(&paths(4), to, &How { q, cuts: &cuts })
            }
            _ => {}
        }
    }
}
/// Of many places of the dial only the last one stays, and none when the work itself begins. Every other line keeps its turn.
fn newest(first: String, more: Vec<String>) -> Vec<String> {
    let all: Vec<String> = [first].into_iter().chain(more).collect();
    let dial = |l: &String| l.starts_with("size\t");
    let run = all.iter().any(|l| l.starts_with("run\t"));
    let last = all.iter().rposition(dial).filter(|_| !run);
    let it = all.into_iter().enumerate();
    it.filter(|(i, l)| !dial(l) || Some(*i) == last)
        .map(|x| x.1)
        .collect()
}
fn hex(b: &[u8]) -> String {
    use std::fmt::Write as _;
    b.iter()
        .fold(String::with_capacity(b.len() * 2), |mut o, x| {
            let _ = write!(o, "{x:02x}");
            o
        })
}
fn work(f: &[PathBuf], to: To, how: &How) {
    // A long video must not end because the laptop falls asleep.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
    let n = f.len();
    let (mut done, mut bad) = (vec![], vec![]);
    if to == One {
        match merged(f, &mut |i| {
            tell(format!("step\t{:.3}\t{}\t{n}", i as f32 / n as f32, i + 1))
        }) {
            Ok(p) => done.push(p),
            Err(e) => bad.push(e),
        }
    } else {
        for (i, p) in f.iter().enumerate() {
            let mut last: f32 = -1.0;
            let mut step = |k: f32| {
                // Two hundred lines are enough for any progress ring. A video can start again.
                if (k - last).abs() > 0.005 || k >= 1.0 {
                    last = k;
                    tell(format!(
                        "step\t{:.3}\t{}\t{n}",
                        (i as f32 + k) / n as f32,
                        i + 1
                    ))
                }
            };
            match one(p, to, how, &mut step) {
                Ok(p) => done.push(p),
                Err(e) => bad.push(e),
            }
            if go().is_err() {
                return;
            }
        }
    }
    let Some(first) = done.first() else {
        let e = bad.first().map_or(String::new(), |e| e.0.clone());
        return tell(format!("fail\t{e}"));
    };
    let size: u64 = done.iter().map(|p| weight(p)).sum();
    tell(format!(
        "done\t{size}\t{}\t{}\t{}",
        done.len(),
        bad.len(),
        first.display()
    ))
}
/// How big a file is, or all files in a folder that was made here.
fn weight(p: &Path) -> u64 {
    match std::fs::read_dir(p) {
        Ok(d) => d
            .flatten()
            .filter_map(|e| e.metadata().ok())
            .map(|m| m.len())
            .sum(),
        Err(_) => p.metadata().map_or(0, |m| m.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(n: &[&str]) -> Vec<PathBuf> {
        n.iter().map(PathBuf::from).collect()
    }
    #[test]
    fn choices_of_files() {
        let all = |n: &[&str]| choices_with(&f(n), |_| true);
        let pdf = [Word, Text, Md, Epub, Pics, Split, Small];
        assert_eq!(all(&["a.PDF"]), pdf);
        assert_eq!(all(&["a.png"]), [Pdf, Jpg, Webp, Svg, Small]);
        assert_eq!(all(&["a.png", "b.jpg"]), [One, Webp, Svg, Small]);
        assert_eq!(all(&["a.png", "b.pdf", "c.docx"]), [One]);
        assert_eq!(all(&["a.png", "b.pdf"]), [One]);
        assert_eq!(all(&["a.mp4"]), [Small, Mp3]);
        assert_eq!(all(&["a.MKV", "b.mp4"]), [Small, Mp3]);
        assert_eq!(all(&["a.mov", "b.avi"]), [Mp4, Small, Mp3]);
        assert_eq!(all(&["a.mp3"]), [M4a, Wav, Flac]);
        assert_eq!(all(&["a.mp4", "b.wav"]), [Mp3]);
        assert!(all(&["a.mp4", "b.pdf"]).is_empty());
        assert!(all(&["a.ogg"]).is_empty());
        // Without Office only what Quanta can do alone.
        let none = |n: &[&str]| choices_with(&f(n), |_| false);
        assert_eq!(none(&["a.docx"]), [Text, Md, Epub]);
        assert!(none(&["a.doc"]).is_empty());
        assert_eq!(none(&["a.pptx"]), [Text]);
        assert_eq!(none(&["a.xlsx"]), [Csv]);
        assert_eq!(none(&["a.pdf", "b.docx"]), [Text, Md, Epub]);
        for (t, k) in ALL {
            assert_eq!(To::of(k), Some(t))
        }
    }
    #[test]
    fn dial_forgets_only_old_places() {
        let s = |v: &[&str]| v.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        let go = |a: &str, v| newest(a.into(), s(v));
        let two = go("size\t1\ta", &["about\tb", "size\t2\ta"]);
        assert_eq!(two, s(&["about\tb", "size\t2\ta"]));
        assert_eq!(go("size\t1\ta", &["look\tb"]), s(&["size\t1\ta", "look\tb"]));
        assert_eq!(go("size\t1\ta", &["run\tpdf"]), s(&["run\tpdf"]))
    }
    #[test]
    fn nothing_is_replaced() {
        let d = std::env::temp_dir().join(format!("quanta-test-keep-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.txt"), "old").unwrap();
        let p = put(b"new", &d, "a", "txt").ok().unwrap();
        assert_eq!(p, d.join("a (2).txt"));
        assert_eq!(std::fs::read(d.join("a.txt")).unwrap(), b"old");
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(&d).unwrap()
    }
}
