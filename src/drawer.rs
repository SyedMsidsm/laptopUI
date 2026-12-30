//! What lies in the notch: the files you put on its shelf, and what was downloaded today. The files themselves are never moved.
use crate::{bits, clips, shot};
use std::{
    collections::HashSet,
    fs,
    path::Path,
    sync::mpsc::*,
    thread,
    time::{Duration, SystemTime},
};
use windows::Win32::{Foundation::*, UI::Shell::FOLDERID_Downloads, UI::WindowsAndMessaging::PostMessageW};

/// More does not fit in the notch.
pub const MOST: usize = 10;
pub const ROWS: usize = 4;
const SHELF: &str = "shelf.txt";
/// Since when finished downloads count: you cleared the list then.
const CLEARED: &str = "cleared.txt";

#[derive(Clone, PartialEq, Debug)]
pub struct Got {
    pub name: String,
    pub path: String,
    pub size: u64,
    /// It is still on its way.
    pub part: bool,
    pub when: u64,
}
struct News {
    gone: HashSet<String>,
    loads: Vec<Got>,
}
pub struct Drawer {
    pub files: Vec<String>,
    /// Those that are not where they were.
    pub gone: HashSet<String>,
    pub loads: Vec<Got>,
    since: u64,
    news: Option<Receiver<News>>,
}
impl Drawer {
    pub fn load() -> Drawer {
        let files = bits::load(SHELF).unwrap_or_default();
        let files = files.lines().filter(|l| !l.is_empty()).take(MOST).map(String::from).collect();
        let since = bits::load(CLEARED).and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        Drawer { files, gone: HashSet::new(), loads: vec![], since, news: None }
    }
    /// Looks at the disk in a thread of its own: a slow one must not hold up the desktop.
    pub fn look(&mut self, tell: isize, message: u32) {
        if self.news.is_some() {
            return;
        }
        let (to, news) = channel();
        self.news = Some(news);
        let (files, since) = (self.files.clone(), self.since);
        thread::spawn(move || {
            let gone = files.into_iter().filter(|f| !Path::new(f).exists()).collect();
            let own = bits::load("downloads.txt").unwrap_or_default();
            let dir = shot::folder(&FOLDERID_Downloads);
            let loads = dir.map_or(vec![], |d| found(&d, &own, since.max(clips::now().saturating_sub(DAY))));
            let _ = to.send(News { gone, loads });
            let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
        });
    }
    /// True: something changed.
    pub fn hear(&mut self) -> bool {
        let Some(r) = &self.news else { return false };
        let n = match r.try_recv() {
            Ok(n) => n,
            Err(TryRecvError::Empty) => return false,
            Err(_) => {
                self.news = None;
                return false;
            }
        };
        self.news = None;
        let new = n.gone != self.gone || n.loads != self.loads;
        (self.gone, self.loads) = (n.gone, n.loads);
        new
    }
    fn save(&self) {
        let _ = bits::save(SHELF, &self.files.join("\n"));
    }
    /// Gives how many found no room.
    pub fn add(&mut self, new: Vec<String>) -> usize {
        let mut left = 0;
        for f in new {
            self.gone.remove(&f);
            if self.files.contains(&f) {
            } else if self.files.len() < MOST {
                self.files.push(f)
            } else {
                left += 1
            }
        }
        self.save();
        left
    }
    pub fn off(&mut self, i: usize) {
        if i < self.files.len() {
            self.files.remove(i);
            self.save()
        }
    }
    pub fn empty(&mut self) {
        self.files.clear();
        self.save()
    }
    /// Finished downloads leave the list. The files stay where they are.
    pub fn clear(&mut self) {
        self.since = clips::now();
        self.loads.retain(|l| l.part);
        let _ = bits::save(CLEARED, &self.since.to_string());
    }
}
const DAY: u64 = 86_400_000;
fn ms(t: std::io::Result<SystemTime>) -> u64 {
    let d = t.ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
    d.unwrap_or(Duration::ZERO).as_millis() as u64
}
/// Browsers give a file another ending until it is whole. Gives its real name.
fn unfinished(name: &str) -> Option<String> {
    let (n, end) = name.rsplit_once('.')?;
    let end = end.to_ascii_lowercase();
    if !matches!(&end[..], "crdownload" | "part" | "partial" | "opdownload") {
        return None;
    }
    // Chrome calls it this until you said where it goes.
    Some(if n.starts_with("Unconfirmed ") { "A new download".into() } else { n.into() })
}
/// `own`: the list of Quanta's own downloads, the newest at the end.
fn found(dir: &Path, own: &str, since: u64) -> Vec<Got> {
    let mut all: Vec<Got> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let part = unfinished(&name);
            let path = e.path();
            // The folder's own list is late about a file that still grows.
            let m = if part.is_some() { fs::metadata(&path).ok()? } else { e.metadata().ok()? };
            let when = if part.is_some() { ms(m.modified()) } else { ms(m.created()) };
            let (size, dull) = (m.len(), name.eq_ignore_ascii_case("desktop.ini") || name.starts_with('.'));
            let ok = m.is_file() && !dull && when > since && (size > 0 || part.is_some());
            ok.then(|| Got {
                part: part.is_some(),
                name: part.unwrap_or(name),
                path: path.to_string_lossy().into_owned(),
                size,
                when,
            })
        })
        .collect();
    for l in own.lines().rev().take(ROWS) {
        let w: Vec<&str> = l.split('\t').collect();
        for p in w.get(1..3).unwrap_or_default().iter().filter(|p| !p.is_empty()) {
            let Ok(m) = fs::metadata(p) else { continue };
            let when = ms(m.created());
            if when > since && !all.iter().any(|g| g.path == *p) {
                let size = if m.is_file() { m.len() } else { 0 };
                all.push(Got { name: bits::file_name(p), path: p.to_string(), size, part: false, when })
            }
        }
    }
    all.sort_by_key(|g| (!g.part, std::cmp::Reverse(g.when)));
    all.truncate(ROWS);
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_of_browsers() {
        assert_eq!(unfinished("film.zip.crdownload").as_deref(), Some("film.zip"));
        assert_eq!(unfinished("a.PART").as_deref(), Some("a"));
        assert_eq!(unfinished("Unconfirmed 81.crdownload").as_deref(), Some("A new download"));
        assert_eq!((unfinished("film.zip"), unfinished("part")), (None, None))
    }
    #[test]
    fn finds_downloads() {
        let d = std::env::temp_dir().join(format!("quanta-drawer-{}", std::process::id()));
        fs::create_dir_all(d.join("folder")).unwrap();
        for (n, b) in [("done.pdf", "abc"), ("big.zip.crdownload", "12345"), ("desktop.ini", "x"), ("empty.txt", "")] {
            fs::write(d.join(n), b).unwrap()
        }
        let mine = d.join("folder").to_string_lossy().into_owned();
        let own = format!("YouTube a\t{mine}\t\tA film\nYouTube b\tC:\\none\\x.mp4\t\tGone");
        let v = found(&d, &own, 1000);
        assert_eq!((v[0].name.as_str(), v[0].part, v[0].size), ("big.zip", true, 5));
        let mut rest: Vec<&str> = v[1..].iter().map(|g| g.name.as_str()).collect();
        rest.sort();
        assert_eq!(rest, ["done.pdf", "folder"]);
        assert!(found(&d, &own, clips::now() + 60_000).is_empty());
        fs::remove_dir_all(d).unwrap()
    }
}
