//! The games you play most. Steam keeps the hours of its own games in a file on this laptop.
//! Other games Quanta counts itself, while you play them. Nothing of it leaves the laptop.
use crate::{
    apps,
    bits::{self, Entry},
    deep::Key,
    gfx::Gfx,
    safety,
};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::{Com::*, Registry::HKEY_CURRENT_USER},
    UI::WindowsAndMessaging::PostMessageW,
};

const FILE: &str = "games.txt";
/// Minecraft runs inside Java, so its program says nothing about it.
const MINECRAFT: &str = "minecraft";
const SHOWN: usize = 3;

type Pixels = Option<(Vec<u8>, u32, u32)>;
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    /// What starts it: an address of Steam, or the program.
    pub go: String,
    pub name: String,
    pub minutes: u64,
    /// It is on this laptop, so you can play it now.
    pub here: bool,
}
impl Game {
    pub fn hours(&self) -> String {
        match self.minutes {
            m @ ..60 => format!("{m} min"),
            m => (m / 60).to_string(),
        }
    }
}
/// A game that is not from Steam, and the seconds you played it.
#[derive(Clone, Debug, PartialEq)]
struct Own {
    program: String,
    name: String,
    seconds: u64,
}

pub struct Games {
    pub list: Vec<(Game, Option<apps::Pics>)>,
    /// Another number each time the list is new.
    pub turn: u32,
    ask: Sender<Vec<Own>>,
    news: Receiver<Vec<(Game, Pixels)>>,
    own: Vec<Own>,
    /// The programs that Windows takes for games.
    known: Vec<String>,
    known_at: Option<Instant>,
    playing: Option<(usize, Instant)>,
    saved: Instant,
}
impl Games {
    pub fn new(tell: isize, message: u32) -> Games {
        let (ask, asked) = channel::<Vec<Own>>();
        let (say, news) = channel();
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let mut last = None;
            while let Ok(own) = asked.recv() {
                let top = top(own);
                if last.as_ref() == Some(&top) {
                    continue;
                }
                last = Some(top.clone());
                let all = top.into_iter().map(|(g, pic)| {
                    let p = match &pic {
                        Some(p) if p.extension().is_some_and(|x| x == "jpg") => {
                            apps::thumbnail(&p.to_string_lossy())
                        }
                        Some(p) => apps::shell_pixels(&p.to_string_lossy()),
                        None => None,
                    };
                    (g, p)
                });
                if say.send(all.collect()).is_err() {
                    return;
                }
                let _ = unsafe {
                    PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0))
                };
            }
        });
        let g = Games {
            list: vec![],
            turn: 0,
            ask,
            news,
            own: bits::load(FILE).map_or(vec![], |t| read(&t)),
            known: vec![],
            known_at: None,
            playing: None,
            saved: Instant::now(),
        };
        g.count();
        g
    }
    /// Looks up all hours again.
    pub fn count(&self) {
        let _ = self.ask.send(self.own.clone());
    }
    /// True: there is something new to show.
    pub fn collect(&mut self, g: &Gfx) -> bool {
        let Some(all) = self.news.try_iter().last() else {
            return false;
        };
        let pics = |p: Pixels| p.and_then(|(px, w, h)| apps::both(g, &px, w, h));
        self.list = all.into_iter().map(|(g, p)| (g, pics(p))).collect();
        self.turn += 1;
        true
    }
    /// Which window is in front now? It comes every few seconds, and whenever you go to another window.
    pub fn look(&mut self, front: HWND, entries: &[Entry]) {
        let now = self.which(front, entries);
        if let Some((i, since)) = self.playing {
            // A longer time means the laptop slept.
            let new = since.elapsed().as_secs();
            if new > 0 || now != Some(i) {
                self.own[i].seconds += if new < 60 { new } else { 0 };
                self.playing = Some((i, Instant::now()))
            }
        }
        let was = self.playing.map(|p| p.0);
        if was != now {
            self.playing = now.map(|i| (i, Instant::now()))
        }
        if was.is_some() && (was != now || self.saved.elapsed() > Duration::from_secs(300)) {
            self.saved = Instant::now();
            if let Err(e) = bits::save(FILE, &write(&self.own)) {
                eprintln!("games: {e}")
            }
            self.count()
        }
    }
    fn which(&mut self, front: HWND, entries: &[Entry]) -> Option<usize> {
        let program = apps::program(safety::pid(front));
        let low = program.to_lowercase();
        // Steam counts its own games.
        if low.is_empty() || low.contains("\\steamapps\\") {
            return None;
        }
        let (program, name) = if low.ends_with("\\javaw.exe") || low.ends_with("\\java.exe") {
            if !apps::title(front).starts_with("Minecraft") {
                return None;
            }
            (MINECRAFT.into(), "Minecraft".into())
        } else {
            if self.known_at.is_none_or(|t| t.elapsed().as_secs() > 60) {
                self.known_at = Some(Instant::now());
                self.known = known()
            }
            if !self.known.contains(&low) {
                return None;
            }
            let named = entries.iter().find(|e| e.target.to_lowercase() == low);
            let name = named.map_or_else(|| apps::describe(&program), |e| e.name.clone());
            (program, name)
        };
        let i = self.own.iter().position(|o| o.program == program);
        Some(i.unwrap_or_else(|| {
            self.own.push(Own {
                program,
                name,
                seconds: 0,
            });
            self.own.len() - 1
        }))
    }
    pub fn play(&self, i: usize, entries: &[Entry]) {
        let Some((g, _)) = self.list.get(i) else {
            return;
        };
        let own = |e: &&Entry| match g.go == MINECRAFT {
            true => e.low.contains(MINECRAFT) || e.low.contains("tlauncher"),
            false => e.target.eq_ignore_ascii_case(&g.go),
        };
        match entries.iter().find(own) {
            Some(e) => apps::open(Path::new(&e.id)),
            None if g.go != MINECRAFT => apps::open(Path::new(&g.go)),
            None => {}
        }
    }
}

fn read(t: &str) -> Vec<Own> {
    let one = |l: &str| {
        let mut p = l.splitn(3, '\t');
        Some(Own {
            seconds: p.next()?.parse().ok()?,
            program: p.next()?.into(),
            name: p.next()?.into(),
        })
    };
    t.lines().filter_map(one).collect()
}
fn write(all: &[Own]) -> String {
    let clean = |s: &str| s.replace(char::is_control, " ");
    let line = |o: &Own| format!("{}\t{}\t{}\n", o.seconds, clean(&o.program), clean(&o.name));
    all.iter().map(line).collect()
}
fn text(k: &Key, name: &str) -> Option<String> {
    let v = k.values();
    let b = &v.iter().find(|v| v.0.eq_ignore_ascii_case(name))?.1;
    let u: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(apps::wide(&u))
}
/// Windows writes down which programs its Game Bar takes for games.
fn known() -> Vec<String> {
    let place = "System\\GameConfigStore\\Children";
    let Some(all) = Key::open(HKEY_CURRENT_USER, place) else {
        return vec![];
    };
    let one = |k: String| {
        let k = Key::open(HKEY_CURRENT_USER, &format!("{place}\\{k}"))?;
        text(&k, "MatchedExeFullPath").map(|p| p.to_lowercase())
    };
    all.keys().into_iter().filter_map(one).collect()
}
/// The games with the most hours, and where their picture is.
fn top(own: Vec<Own>) -> Vec<(Game, Option<PathBuf>)> {
    let mut all = steam().unwrap_or_default();
    all.extend(own.into_iter().map(|o| {
        let there = o.program == MINECRAFT || Path::new(&o.program).exists();
        let pic = (o.program != MINECRAFT && there).then(|| PathBuf::from(&o.program));
        let g = Game {
            here: there,
            go: o.program,
            name: o.name,
            minutes: o.seconds / 60,
        };
        (g, pic)
    }));
    all.retain(|g| g.0.minutes > 0);
    all.sort_by(|a, b| b.0.minutes.cmp(&a.0.minutes).then(a.0.name.cmp(&b.0.name)));
    all.truncate(SHOWN);
    all
}

// ---- Steam
fn steam() -> Option<Vec<(Game, Option<PathBuf>)>> {
    let home = PathBuf::from(text(
        &Key::open(HKEY_CURRENT_USER, "Software\\Valve\\Steam")?,
        "SteamPath",
    )?);
    let mut time: HashMap<u32, u64> = HashMap::new();
    for user in fs::read_dir(home.join("userdata")).ok()?.flatten() {
        if let Ok(b) = fs::read(user.path().join("config/localconfig.vdf")) {
            for (id, m) in played(&String::from_utf8_lossy(&b)) {
                *time.entry(id).or_default() += m
            }
        }
    }
    let mut most: Vec<_> = time.into_iter().filter(|t| t.1 > 0).collect();
    most.sort_by_key(|t| std::cmp::Reverse(*t));
    // A few more than you see, because some are not games.
    most.truncate(SHOWN + 20);
    let ids: Vec<u32> = most.iter().map(|m| m.0).collect();
    let about = File::open(home.join("appcache/appinfo.vdf"))
        .ok()
        .and_then(|f| about(BufReader::new(f), &ids))
        .unwrap_or_default();
    let mut places = vec![home.clone()];
    if let Ok(t) = fs::read_to_string(home.join("steamapps/libraryfolders.vdf")) {
        lines(&t, |_, k, v| {
            if k == "path" {
                places.push(v.into())
            }
        })
    }
    let one = |(id, minutes): (u32, u64)| {
        let a = about.get(&id).filter(|a| a.game)?;
        let file = format!("steamapps/appmanifest_{id}.acf");
        let here = places.iter().any(|p| p.join(&file).exists());
        // One that is gone opens its page in Steam, where you can get it back.
        let how = if here {
            "rungameid"
        } else {
            "nav/games/details"
        };
        let pic = home.join(format!("appcache/librarycache/{id}/{}.jpg", a.icon));
        let g = Game {
            go: format!("steam://{how}/{id}"),
            name: a.name.clone(),
            minutes,
            here,
        };
        // Steam writes its place with slashes, and Windows' pictures do not take those.
        let pic = PathBuf::from(pic.to_string_lossy().replace('/', "\\"));
        Some((g, pic.exists().then_some(pic)))
    };
    Some(most.into_iter().filter_map(one).collect())
}
/// Steam's own text files: names and values in quotes, groups in curly brackets.
fn lines(t: &str, mut each: impl FnMut(&[String], &str, &str)) {
    let (mut path, mut name): (Vec<String>, Option<String>) = (vec![], None);
    let mut c = t.chars();
    while let Some(x) = c.next() {
        match x {
            '"' => {
                let mut s = String::new();
                while let Some(x) = c.next().filter(|x| *x != '"') {
                    s.extend(if x == '\\' { c.next() } else { Some(x) })
                }
                match name.take() {
                    Some(n) => each(&path, &n, &s),
                    None => name = Some(s),
                }
            }
            '{' => path.push(name.take().unwrap_or_default()),
            '}' => {
                path.pop();
                name = None
            }
            _ => {}
        }
    }
}
/// The minutes of each game.
fn played(t: &str) -> Vec<(u32, u64)> {
    let mut v = vec![];
    lines(t, |path, k, x| {
        if let ([.., all, id], "Playtime") = (path, k) {
            if let (true, Ok(id), Ok(m)) = (all == "apps", id.parse(), x.parse()) {
                v.push((id, m))
            }
        }
    });
    v
}
#[derive(Default, Debug, PartialEq)]
struct About {
    name: String,
    icon: String,
    game: bool,
}
/// Names and pictures are in one packed file. It can be big, so only the wanted parts are read.
fn about(mut f: impl Read + Seek, want: &[u32]) -> Option<HashMap<u32, About>> {
    fn n<const N: usize>(f: &mut impl Read) -> Option<[u8; N]> {
        let mut b = [0; N];
        f.read_exact(&mut b).ok()?;
        Some(b)
    }
    let kind = u32::from_le_bytes(n(&mut f)?);
    n::<4>(&mut f)?;
    // The newest kind keeps all names of its fields at the end.
    let mut words = vec![];
    match kind {
        0x07564428 => {}
        0x07564429 => {
            let end = u64::from_le_bytes(n(&mut f)?);
            let back = f.stream_position().ok()?;
            f.seek(SeekFrom::Start(end)).ok()?;
            let mut b = vec![];
            f.by_ref().take(16 << 20).read_to_end(&mut b).ok()?;
            words = b.get(4..)?.split(|b| *b == 0).map(<[u8]>::to_vec).collect();
            f.seek(SeekFrom::Start(back)).ok()?;
        }
        _ => return None,
    }
    let mut all = HashMap::new();
    while all.len() < want.len() {
        let Some(id) = n(&mut f).map(u32::from_le_bytes).filter(|i| *i != 0) else {
            break;
        };
        let size = u32::from_le_bytes(n(&mut f)?);
        if want.contains(&id) && size < 8 << 20 {
            let mut b = vec![0; size as usize];
            f.read_exact(&mut b).ok()?;
            // Sixty bytes of dates and checksums come first.
            all.insert(
                id,
                b.get(60..).map(|b| fields(b, &words)).unwrap_or_default(),
            );
        } else {
            f.seek_relative(size as i64).ok()?
        }
    }
    Some(all)
}
fn fields(b: &[u8], words: &[Vec<u8>]) -> About {
    fn cut<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (a, rest) = b.split_at_checked(n)?;
        *b = rest;
        Some(a)
    }
    fn word<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
        let n = b.iter().position(|x| *x == 0)?;
        let w = cut(b, n)?;
        cut(b, 1)?;
        Some(w)
    }
    let mut a = About::default();
    let (mut b, mut path) = (b, vec![]);
    let mut go = || {
        let kind = cut(&mut b, 1)?[0];
        if kind == 8 {
            return path.pop().map(|_: Vec<u8>| ());
        }
        let name = if words.is_empty() {
            word(&mut b)?
        } else {
            let i = u32::from_le_bytes(cut(&mut b, 4)?.try_into().ok()?);
            words.get(i as usize)?
        };
        match kind {
            0 => path.push(name.to_vec()),
            1 => {
                let v = String::from_utf8_lossy(word(&mut b)?).into_owned();
                if let [_, p] = &path[..] {
                    match (&p[..], name) {
                        (b"common", b"name") => a.name = v,
                        (b"common", b"icon") => a.icon = v,
                        (b"common", b"type") => a.game = v.eq_ignore_ascii_case("game"),
                        _ => {}
                    }
                }
            }
            2 | 3 | 4 | 6 => drop(cut(&mut b, 4)?),
            7 | 10 => drop(cut(&mut b, 8)?),
            _ => return None,
        }
        Some(())
    };
    while go().is_some() {}
    // It becomes part of a path.
    if !a.icon.chars().all(|c| c.is_ascii_alphanumeric()) {
        a.icon.clear()
    }
    a.game &= !a.name.is_empty();
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steam_hours() {
        let t = "\"User\"\n{\n\"Software\" { \"apps\" { \"10\" { \"LastPlayed\" \"5\" \"Playtime\" \"125\" } \"20\" { \"Playtime2wks\" \"9\" } \"x\" { \"Playtime\" \"3\" } } }\n\"other\" { \"30\" { \"Playtime\" \"7\" } } }";
        assert_eq!(played(t), [(10, 125)]);
        let mut p = vec![];
        lines(r#""f" { "0" { "path" "D:\\Games\\S" } }"#, |_, k, v| {
            p.push((k.to_string(), v.to_string()))
        });
        assert_eq!(p, [("path".into(), "D:\\Games\\S".into())]);
        // Half a file must not hang or crash.
        assert_eq!(played("\"a\" { \"apps\" { \"1\" { \"Playtime"), []);
        assert_eq!(played("}}}{{\"\\"), [])
    }
    /// A small file as Steam packs it, in the new and the old kind.
    fn pack(new: bool) -> Vec<u8> {
        let words = ["appinfo", "common", "name", "type", "icon", "id"];
        let key = |b: &mut Vec<u8>, kind: u8, w: &str| {
            b.push(kind);
            if new {
                let i = words.iter().position(|x| *x == w).unwrap() as u32;
                b.extend(i.to_le_bytes())
            } else {
                b.extend(w.bytes().chain([0]))
            }
        };
        let mut f = (0x07564428u32 + new as u32).to_le_bytes().to_vec();
        f.extend(1u32.to_le_bytes());
        if new {
            f.extend([0; 8])
        }
        for (id, name, kind) in [
            (7u32, "One", "game"),
            (8, "Tool", "Application"),
            (9, "Two", "Game"),
        ] {
            let mut b = vec![0u8; 60];
            key(&mut b, 0, "appinfo");
            key(&mut b, 2, "id");
            b.extend(id.to_le_bytes());
            key(&mut b, 0, "common");
            for (k, v) in [("name", name), ("type", kind), ("icon", "ab12")] {
                key(&mut b, 1, k);
                b.extend(v.bytes().chain([0]))
            }
            b.extend([8, 8, 8]);
            f.extend(id.to_le_bytes());
            f.extend((b.len() as u32).to_le_bytes());
            f.extend(b)
        }
        f.extend([0; 4]);
        if new {
            let end = f.len() as u64;
            f[8..16].copy_from_slice(&end.to_le_bytes());
            f.extend((words.len() as u32).to_le_bytes());
            words.iter().for_each(|w| f.extend(w.bytes().chain([0])))
        }
        f
    }
    #[test]
    fn steam_names() {
        for new in [true, false] {
            let f = pack(new);
            let a = about(std::io::Cursor::new(&f), &[8, 9]).unwrap();
            assert_eq!(a.len(), 2);
            assert!(!a[&8].game);
            assert_eq!(
                (a[&9].name.as_str(), a[&9].icon.as_str(), a[&9].game),
                ("Two", "ab12", true)
            );
            // A file that ends too soon, at every place.
            for n in 0..f.len() {
                let _ = about(std::io::Cursor::new(&f[..n]), &[7, 9]);
            }
        }
        assert!(about(std::io::Cursor::new(b"something else"), &[1]).is_none())
    }
    #[test]
    fn own_games() {
        let all = vec![Own {
            program: "C:\\G\\a.exe".into(),
            name: "A\tgame".into(),
            seconds: 3700,
        }];
        let back = read(&write(&all));
        assert_eq!((back[0].name.as_str(), back[0].seconds), ("A game", 3700));
        assert_eq!(read("x\ty\tz\n\n12\tonly"), []);
        let g = |minutes| Game {
            go: String::new(),
            name: String::new(),
            minutes,
            here: true,
        };
        assert_eq!(
            (g(59).hours(), g(21957).hours()),
            ("59 min".into(), "365".into())
        )
    }
}
