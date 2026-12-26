//! Folders: groups for what is on your desktop. A group is only a list of names; the files stay where they are.
//! Real files change only through files.rs and the Recycle Bin. Undo takes back each of those; only "Empty" is for good, and it always asks first.
use crate::{
    bits::*,
    clips,
    files::{self, Disk, Plan, Why, recycle},
    find,
    gfx::*,
    ui::*,
};
use std::{
    collections::HashSet,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering::SeqCst},
        mpsc::{Receiver, channel},
    },
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const WIDE: f32 = 460.0;
const HEAD: f32 = 72.0;
const FOOT: f32 = 57.0;
const NEW: &str = "New folder";
const MARK: &str = "quanta folders 1";

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub items: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Groups(pub Vec<Group>);
impl Groups {
    fn text(&self) -> String {
        let mut s = format!("{MARK}\n");
        for g in &self.0 {
            s += &format!("folder\t{}\t{}\n", g.id, g.name);
            for i in &g.items {
                s += &format!("item\t{i}\n")
            }
        }
        s
    }
    fn parse(s: &str) -> Option<Groups> {
        let mut l = s.lines();
        if l.next()? != MARK {
            return None;
        }
        let mut v: Vec<Group> = vec![];
        for x in l {
            if let Some(i) = x.strip_prefix("item\t") {
                v.last_mut()?.items.push(i.into())
            } else {
                let (id, name) = x.strip_prefix("folder\t")?.split_once('\t')?;
                v.push(Group {
                    id: id.parse().ok()?,
                    name: name.into(),
                    items: vec![],
                })
            }
        }
        Some(Groups(v))
    }
    fn get(&self, id: u32) -> Option<&Group> {
        self.0.iter().find(|g| g.id == id)
    }
    fn home(&self, item: &str) -> Option<&Group> {
        self.0.iter().find(|g| g.items.iter().any(|i| i == item))
    }
    /// Out of the group it is in.
    fn out(&mut self, item: &str) {
        for g in &mut self.0 {
            g.items.retain(|i| i != item)
        }
    }
    fn put_in(&mut self, item: &str, id: u32) {
        self.out(item);
        if let Some(g) = self.0.iter_mut().find(|g| g.id == id) {
            g.items.push(item.into())
        }
    }
    /// A file has another name or place now.
    fn moved(&mut self, from: &str, to: &str) {
        for i in self.0.iter_mut().flat_map(|g| &mut g.items) {
            if i == from {
                *i = to.into()
            }
        }
    }
    fn make(&mut self, items: &[String]) -> u32 {
        let id = self.0.iter().map(|g| g.id).max().unwrap_or(0) + 1;
        items.iter().for_each(|i| self.out(i));
        self.0.push(Group {
            id,
            name: NEW.into(),
            items: items.to_vec(),
        });
        id
    }
    fn rename(&mut self, id: u32, name: &str) -> bool {
        let n = name.split_whitespace().collect::<Vec<_>>().join(" ");
        match self.0.iter_mut().find(|g| g.id == id) {
            Some(g) if !n.is_empty() && g.name != n => {
                g.name = n;
                true
            }
            _ => false,
        }
    }
}
/// None: there is a file, but it cannot be read as a list of folders.
fn load_groups() -> Option<Groups> {
    match load("folders.txt") {
        Some(t) => Groups::parse(&t),
        None => Some(Groups::default()),
    }
}

// ---- The desktop
pub fn desktops() -> Vec<PathBuf> {
    // Tests bring a desktop of their own.
    if let Some(d) = std::env::var_os("QUANTA_DESK") {
        return vec![d.into()];
    }
    [FOLDERID_Desktop, FOLDERID_PublicDesktop]
        .iter()
        .filter_map(|f| unsafe {
            let p = SHGetKnownFolderPath(f, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            s.map(PathBuf::from)
        })
        .collect()
}
/// What is on the desktop: path and name, sorted as `setup::SORTS` says. Hidden things stay hidden.
fn on(places: &[PathBuf], sort: u8) -> Vec<(String, String)> {
    let mut v: Vec<((i64, String), (String, String))> = places
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.path(), e.metadata().ok()?)))
        .filter(|(_, m)| m.file_attributes() & 6 == 0)
        .map(|(p, m)| {
            let ending = p.extension().unwrap_or_default().to_string_lossy();
            // New and big things come first, folders before files.
            let key = match sort {
                1 => (-(m.last_write_time() as i64), String::new()),
                2 if !m.is_dir() => (1, ending.to_lowercase()),
                3 if !m.is_dir() => (-(m.len() as i64), String::new()),
                3 => (i64::MIN, String::new()),
                _ => (0, String::new()),
            };
            (key, (p.to_string_lossy().into_owned(), name_of(&p)))
        })
        .collect();
    v.sort_by_cached_key(|(k, x)| (k.clone(), find::fold(&x.1), x.0.clone()));
    v.into_iter().map(|x| x.1).collect()
}
fn name_of(p: &Path) -> String {
    let n = if p.is_dir() {
        p.file_name()
    } else {
        p.file_stem()
    };
    n.unwrap_or_default().to_string_lossy().into_owned()
}

// ---- The Recycle Bin
/// The same as "Restore" in the Recycle Bin. Gives how many came back.
fn bring_back(items: &[IShellItem], owner: HWND) -> Result<usize> {
    unsafe {
        // Windows gives the plain file inside the bin. Only the same thing seen through the Recycle Bin knows where it came from.
        let path = |i: &IShellItem| {
            let p = i.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string().unwrap_or_default().to_lowercase();
            CoTaskMemFree(Some(p.0.cast()));
            Ok::<_, Error>(s)
        };
        let want: HashSet<String> = items.iter().filter_map(|i| path(i).ok()).collect();
        let bin: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = bin.BindToHandler(None, &BHID_EnumItems)?;
        let mut found = vec![];
        while found.len() < want.len() {
            let mut one = [None];
            all.Next(&mut one, None)?;
            let [Some(i)] = one else { break };
            if path(&i).is_ok_and(|p| want.contains(&p)) {
                found.push(i)
            }
        }
        let back = |item: &IShellItem| {
            let m: IContextMenu = item.BindToHandler(None, &BHID_SFUIObject)?;
            // Without a menu made first, Windows does not know the word "undelete".
            let menu = CreatePopupMenu()?;
            let r = m
                .QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL)
                .ok()
                .and_then(|_| {
                    m.InvokeCommand(&CMINVOKECOMMANDINFO {
                        cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
                        hwnd: owner,
                        lpVerb: s!("undelete"),
                        nShow: SW_SHOWNORMAL.0,
                        ..Default::default()
                    })
                });
            let _ = DestroyMenu(menu);
            r
        };
        Ok(found.iter().filter(|i| back(i).is_ok()).count())
    }
}
/// How many are in the Recycle Bin, as far as we know. Counting a full one takes a quarter of a second, so that happens elsewhere.
static IN_BIN: AtomicI64 = AtomicI64::new(-1);
static COUNTING: AtomicBool = AtomicBool::new(false);
fn count() {
    if !COUNTING.swap(true, SeqCst) {
        std::thread::spawn(|| {
            IN_BIN.store(in_bin(), SeqCst);
            COUNTING.store(false, SeqCst)
        });
    }
}
fn items(n: i64) -> String {
    if n == 1 {
        "1 item".into()
    } else {
        format!("{n} items")
    }
}
fn in_bin() -> i64 {
    let mut i = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { SHQueryRecycleBinW(None, &mut i) };
    i.i64NumItems
}
/// Tells how many are still in it afterwards.
fn empty_bin() -> Receiver<i64> {
    let (say, left) = channel();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SHEmptyRecycleBinW(
            None,
            None,
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        );
        let n = in_bin();
        IN_BIN.store(n, SeqCst);
        let _ = say.send(n);
    });
    left
}

// ---- The panel
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open(String),
    Convert(Vec<String>),
    Show(String),
    Card(u32),
    Rename(u32),
    Delete(u32),
    /// Asks which folder.
    Move(Vec<String>),
    Into(Vec<String>, u32),
    Make(Vec<String>),
    Out(Vec<String>),
    Bin(Vec<String>),
    OpenBin,
    AskEmpty,
    /// A real folder, looked into here.
    Look(String),
    Name(String),
    Take(Vec<String>, bool),
    /// Where the files of the clipboard go.
    Paste,
    With(String),
    About(String),
    LetGo(String),
    Work(Plan),
    Stop,
}
/// The open folder is a real one, not one of your groups.
const LOOK: u32 = u32::MAX;
enum Undo {
    Groups(Groups),
    Files(Groups, Vec<IShellItem>),
    Name(Groups, String, String),
    Went(Groups, Vec<(String, String)>, bool),
}
struct Drag {
    /// The one you hold. When it is selected, everything selected comes along.
    id: String,
    from: (f32, f32),
    at: (f32, f32),
    grip: (f32, f32),
    w: f32,
    live: bool,
}
/// The picture on its way to where you let go, or back home.
struct Fly {
    id: String,
    a: Rect,
    b: Rect,
    gone: bool,
    began: Instant,
}
pub struct Folders {
    groups: Groups,
    places: Vec<PathBuf>,
    desk: Vec<(String, String)>,
    /// In a group, but not on the laptop right now. Kept, not shown.
    missing: HashSet<String>,
    picked: Picked,
    card: Option<u32>,
    card_at: Instant,
    closing: bool,
    tile: Rect,
    drag: Option<Drag>,
    fly: Option<Fly>,
    over: Option<Act>,
    pub menu: Option<Menu<Do>>,
    menu_at: (f32, f32),
    naming: Option<(u32, Text)>,
    /// A file whose name you type.
    file: Option<(String, Text)>,
    /// The real folders you went into, the last one is open.
    trail: Vec<String>,
    there: Vec<(String, String)>,
    disks: Vec<Disk>,
    letters: u32,
    looks: u32,
    /// What is on its way, in words, and how much of 100.
    pub busy: Option<(String, u32)>,
    /// How many are left in the Recycle Bin, once Windows has emptied it.
    emptying: Option<Receiver<i64>>,
    title: Option<Text>,
    asking: bool,
    bin: i64,
    pub note: Option<Note>,
    undo: Option<Undo>,
    list: List,
    inner: List,
    pub sel: Option<Act>,
    /// How big the pictures are, and what they are sorted by.
    side: f32,
    sort: u8,
    /// Scrolls to what is selected once everything has its place.
    pub see: bool,
}
fn grid(w: f32, each: f32) -> (usize, f32) {
    let c = (w / each).floor().max(1.0);
    (c as usize, w / c)
}

impl Folders {
    pub fn new(size: u8, sort: u8) -> Folders {
        let groups = load_groups().unwrap_or_else(|| {
            aside(&crate::safety::mine().join("folders.txt"));
            Groups::default()
        });
        let places = desktops();
        let mut f = Folders {
            sel: groups.0.first().map(|g| Act::Card(g.id)),
            groups,
            places,
            desk: vec![],
            missing: HashSet::new(),
            picked: Picked::default(),
            card: None,
            card_at: Instant::now(),
            closing: false,
            tile: Rect::default(),
            drag: None,
            fly: None,
            over: None,
            menu: None,
            menu_at: (0.0, 0.0),
            naming: None,
            file: None,
            trail: vec![],
            there: vec![],
            disks: vec![],
            letters: 0,
            looks: 0,
            busy: None,
            emptying: None,
            title: None,
            asking: false,
            bin: 0,
            note: None,
            undo: None,
            list: List::default(),
            inner: List::default(),
            side: [60.0, 44.0, 32.0][size.min(2) as usize],
            sort,
            see: false,
        };
        f.look();
        f.bin = IN_BIN.load(SeqCst);
        count();
        f
    }
    /// Looks at the desktop again. True: something changed.
    pub fn look(&mut self) -> bool {
        let now = on(&self.places, self.sort);
        let there: HashSet<&String> = now.iter().map(|x| &x.0).collect();
        let missing: HashSet<String> = self
            .groups
            .0
            .iter()
            .flat_map(|g| &g.items)
            .filter(|i| !there.contains(i) && !Path::new(i).exists())
            .cloned()
            .collect();
        let mut new = now != self.desk || missing != self.missing;
        if let Some(d) = self.trail.last() {
            let there = on(&[PathBuf::from(d)], self.sort);
            new |= there != self.there;
            self.there = there
        }
        // How full they are changes slowly.
        let letters = files::letters();
        if letters != self.letters || self.looks % 10 == 0 {
            let d = files::disks(letters);
            new |= d != self.disks;
            self.disks = d;
            self.letters = letters
        }
        self.looks += 1;
        self.picked
            .ids
            .retain(|i| there.contains(i) || Path::new(i).exists());
        self.desk = now;
        self.missing = missing;
        new
    }
    pub fn count_bin(&mut self, again: bool) -> bool {
        let new = std::mem::replace(&mut self.bin, IN_BIN.load(SeqCst)) != self.bin;
        if again {
            count()
        }
        let Some(n) = self.emptying.as_ref().and_then(|r| r.try_recv().ok()) else {
            return new;
        };
        self.emptying = None;
        self.bin = n;
        let text = match n {
            0 => "The Recycle Bin is empty.".into(),
            n => format!("{} could not be deleted.", items(n)),
        };
        self.note = Note::new(text, self.undo.is_some());
        true
    }
    fn more_in_bin(&mut self, n: i64) {
        self.bin = (self.bin.max(0) + n).max(0);
        IN_BIN.store(self.bin, SeqCst)
    }
    fn loose(&self) -> Vec<(String, String)> {
        let taken: HashSet<&String> = self.groups.0.iter().flat_map(|g| &g.items).collect();
        self.desk
            .iter()
            .filter(|x| !taken.contains(&x.0))
            .cloned()
            .collect()
    }
    fn name(&self, id: &str) -> String {
        self.desk
            .iter()
            .find(|x| x.0 == id)
            .map_or_else(|| name_of(Path::new(id)), |x| x.1.clone())
    }
    fn inside(&self, id: u32) -> Vec<String> {
        self.groups.get(id).map_or(vec![], |g| {
            g.items
                .iter()
                .filter(|i| !self.missing.contains(*i))
                .cloned()
                .collect()
        })
    }
    pub fn moving(&self) -> bool {
        self.menu.as_ref().is_some_and(Menu::moving)
            || self.fly.is_some()
            || self.closing
            || self.card.is_some() && self.card_at.elapsed().as_millis() < 300
    }
    pub fn wake(&self) -> Option<Instant> {
        let blink = self
            .naming
            .as_ref()
            .map(|n| &n.1)
            .or(self.file.as_ref().map(|n| &n.1))
            .or(self.title.as_ref())
            .map(Text::blink);
        [blink, self.note.as_ref().map(|n| n.until)]
            .into_iter()
            .flatten()
            .min()
    }
    pub fn scroll(&mut self, by: f32) {
        if self.menu.is_none() {
            if self.card.is_some() {
                self.inner.move_by(by)
            } else {
                self.list.move_by(by)
            }
        }
    }

    // ---- Changes. Each one is saved at once and can be taken back once.
    fn save(&mut self) {
        if save("folders.txt", &self.groups.text()).is_err() {
            self.note = Note::new(
                "This change could not be saved. Is the disk full?".into(),
                false,
            )
        }
    }
    fn say(&mut self, text: String, undo: Option<Undo>) {
        self.note = Note::new(text, undo.is_some());
        self.undo = undo;
        self.menu = None;
        self.picked.clear()
    }
    /// How a sentence about these begins.
    fn are(&self, v: &[String]) -> String {
        match v {
            [i] => format!("{} is", self.name(i)),
            v => format!("{} items are", v.len()),
        }
    }
    /// What you hold in your hand.
    fn hand(&self) -> Vec<String> {
        match &self.drag {
            Some(d) if self.picked.has(&d.id) => self.picked.ids.clone(),
            Some(d) => vec![d.id.clone()],
            None => vec![],
        }
    }
    fn change(&mut self, note: String, f: impl FnOnce(&mut Groups)) {
        let old = self.groups.clone();
        f(&mut self.groups);
        self.say(note, Some(Undo::Groups(old)));
        self.save()
    }
    fn make(&mut self, items: &[String]) {
        let id = self.groups.make(items);
        self.note = None;
        self.undo = None;
        self.card = None;
        self.picked.clear();
        self.naming = Some((id, Text::new(NEW, 40)));
        self.sel = Some(Act::Card(id));
        self.save()
    }
    pub fn keep_name(&mut self) {
        if let Some((from, t)) = self.file.take() {
            self.name_it(from, &t.s)
        }
        let a = self.naming.take().map(|(id, t)| (id, t.s));
        let b = self.title.take().and_then(|t| Some((self.card?, t.s)));
        for (id, n) in [a, b].into_iter().flatten() {
            if self.groups.rename(id, &n) {
                self.save()
            }
        }
    }
    /// A real file gets another name.
    fn name_it(&mut self, from: String, name: &str) {
        if name.trim() == name_of(Path::new(&from)) {
            return;
        }
        match files::rename(&from, name) {
            Err(why) => self.say(why.into(), None),
            Ok(to) => {
                let old = self.groups.clone();
                self.groups.moved(&from, &to);
                self.save();
                self.look();
                self.sel = Some(Act::Thing(to.clone()));
                let text = format!("It is called {} now.", name_of(Path::new(&to)));
                self.say(text, Some(Undo::Name(old, from, to)))
            }
        }
    }
    /// Into a real folder, or one further in.
    pub fn look_into(&mut self, dir: String) {
        self.keep_name();
        if self.card != Some(LOOK) {
            self.trail.clear();
            self.card_at = Instant::now();
            self.tile = Rect::new(
                self.list.view.x + 180.0,
                self.list.view.y + 160.0,
                84.0,
                84.0,
            );
            for (a, r) in &self.list.spots {
                if *a == Act::Thing(dir.clone()) || matches!(a, Act::Disk(c) if dir.starts_with(*c))
                {
                    let y = self.list.view.y + r.y - self.list.scroll + 11.0;
                    self.tile = Rect::new(self.list.view.x + r.x + r.w / 2.0 - 42.0, y, 84.0, 84.0)
                }
            }
        }
        self.trail.push(dir);
        self.card = Some(LOOK);
        self.closing = false;
        self.inner = List::default();
        self.note = None;
        self.picked.clear();
        self.there.clear();
        self.look();
        self.sel = Some(Act::BackAll)
    }
    /// Where something pasted goes: the real folder you look into, or your desktop.
    fn here(&self) -> Option<String> {
        let d = self
            .trail
            .last()
            .filter(|_| self.card == Some(LOOK))
            .cloned();
        d.or_else(|| Some(self.places.first()?.to_string_lossy().into_owned()))
    }
    /// A copy or a move is over.
    pub fn done(&mut self, p: &Plan, went: Vec<(String, String)>) {
        self.busy = None;
        let old = self.groups.clone();
        let n = went.len();
        let left = p.ways.len().saturating_sub(n);
        for (from, to) in &went {
            self.groups.moved(from, to);
            if let Why::Paste(Some(g)) = p.why {
                self.groups.put_in(to, g)
            }
        }
        if self.groups != old {
            self.save()
        }
        self.look();
        let mut text = match (&went[..], p.why) {
            ([], _) => "Nothing was moved or copied.".to_string(),
            ([(_, to)], Why::Back) => format!("{} is back.", name_of(Path::new(to))),
            (_, Why::Back) => format!("{n} items are back."),
            ([(_, to)], _) => format!("{} is here now.", name_of(Path::new(to))),
            _ => format!("{n} items are here now."),
        };
        if left > 0 && n > 0 {
            text += &format!(" {left} could not go.")
        }
        if let Some((_, to)) = went.last() {
            self.sel = Some(Act::Thing(to.clone()))
        }
        let undo = (n > 0 && p.why != Why::Back).then_some(Undo::Went(old, went, p.cut));
        self.say(text, undo)
    }
    fn close_card(&mut self) {
        if self.card == Some(LOOK) && self.trail.len() > 1 && !self.closing {
            self.keep_name();
            let from = self.trail.pop().unwrap();
            self.inner = List::default();
            self.picked.clear();
            self.look();
            self.sel = Some(Act::Thing(from));
            self.see = true;
            return;
        }
        if self.card.is_some() && !self.closing {
            self.keep_name();
            self.picked.clear();
            self.closing = true;
            self.card_at = Instant::now();
            self.sel = match (self.card, self.trail.pop()) {
                (Some(LOOK), Some(d)) if d.len() < 4 => Some(Act::Disk(d.chars().next().unwrap())),
                (Some(LOOK), Some(d)) => Some(Act::Thing(d)),
                (c, _) => c.map(Act::Card),
            }
        }
    }
    /// Does what a menu row or a drop asks. Gives back what the desktop has to do itself.
    pub fn run(&mut self, d: Do, owner: HWND, room: Rect) -> Option<Do> {
        match d {
            Do::Card(id) => {
                self.keep_name();
                if let Some((_, r)) = self.list.spots.iter().find(|s| s.0 == Act::Card(id)) {
                    self.tile = Rect::new(
                        self.list.view.x + r.x + r.w / 2.0 - 42.0,
                        self.list.view.y + r.y - self.list.scroll + 11.0,
                        84.0,
                        84.0,
                    )
                }
                self.card = Some(id);
                self.card_at = Instant::now();
                self.closing = false;
                self.inner = List::default();
                self.note = None;
                self.picked.clear();
                self.sel = Some(Act::BackAll)
            }
            Do::Rename(id) => {
                let n = self.groups.get(id)?.name.clone();
                self.naming = Some((id, Text::new(&n, 40)))
            }
            Do::Delete(id) => {
                let g = self.groups.get(id)?.clone();
                let note = if g.items.is_empty() {
                    format!("{} is gone.", g.name)
                } else {
                    format!("{} is gone. What was in it is below.", g.name)
                };
                self.change(note, |v| v.0.retain(|x| x.id != id))
            }
            Do::Move(v) => {
                // What is selected together is also in the same place.
                let home = self.groups.home(v.first()?).map(|g| g.id);
                // shortcut: no more folders than fit in the panel, let the menu scroll when someone has more
                let mut rows: Vec<(String, Do)> = self
                    .groups
                    .0
                    .iter()
                    .filter(|g| Some(g.id) != home)
                    .take(14)
                    .map(|g| (g.name.clone(), Do::Into(v.clone(), g.id)))
                    .collect();
                let line = !rows.is_empty();
                rows.push((NEW.into(), Do::Make(v.clone())));
                let (x, y) = self.menu_at;
                let of = Act::Thing(v[0].clone());
                // Asked from the foot, it opens above it.
                let up = y >= room.y + room.h - FOOT - 6.0;
                self.menu = Some(Menu::new(of, rows, line, x, y, up, room))
            }
            Do::Into(v, id) => {
                let note = format!("{} in {}.", self.are(&v), self.groups.get(id)?.name);
                self.change(note, |g| v.iter().for_each(|i| g.put_in(i, id)))
            }
            Do::Make(v) => self.make(&v),
            Do::Out(v) => {
                let note = format!("{} out of the folder.", self.are(&v));
                self.change(note, |g| v.iter().for_each(|i| g.out(i)))
            }
            Do::Bin(v) => {
                let items = recycle(&v, owner).unwrap_or_default();
                let (stay, gone): (Vec<_>, Vec<_>) = v
                    .into_iter()
                    .partition(|i| Path::new(i).try_exists().unwrap_or(true));
                if gone.is_empty() {
                    let text = match &stay[..] {
                        [i] => {
                            format!("{} could not be moved. Is it open somewhere?", self.name(i))
                        }
                        v => format!("The {} items could not be moved.", v.len()),
                    };
                    self.say(text, None);
                    return None;
                }
                let mut text = format!("{} in the Recycle Bin", self.are(&gone));
                text += &match stay.len() {
                    0 => ".".into(),
                    n => format!(", {n} could not go."),
                };
                let old = self.groups.clone();
                gone.iter().for_each(|i| self.groups.out(i));
                self.save();
                self.look();
                self.more_in_bin(gone.len() as i64);
                let undo = (!items.is_empty()).then_some(Undo::Files(old, items));
                self.say(text, undo)
            }
            Do::Look(d) => self.look_into(d),
            Do::Name(i) => {
                self.keep_name();
                let mut t = Text::new(&name_of(Path::new(&i)), 200);
                t.key(VK_A, true);
                self.sel = Some(Act::Thing(i.clone()));
                self.file = Some((i, t))
            }
            Do::Take(v, cut) => {
                let text = match clips::take(&v, cut) {
                    true if cut => {
                        format!("{} ready to move. Paste where you want it.", self.are(&v))
                    }
                    true => format!("{} copied.", self.are(&v)),
                    false => "Another program holds the clipboard. Try it again.".into(),
                };
                self.say(text, None)
            }
            Do::Paste => {
                let group = self.card.filter(|c| *c != LOOK);
                let plan = self.here().and_then(|d| files::paste(&d, group));
                if let Some(p) = plan {
                    return Some(Do::Work(p));
                }
                self.say("There is no file to paste.".into(), None)
            }
            Do::AskEmpty => {
                self.asking = true;
                self.sel = Some(Act::EmptyNo)
            }
            d => return Some(d),
        }
        None
    }
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }
    fn undo(&mut self, owner: HWND) -> Option<Do> {
        self.note = None;
        self.naming = None;
        self.file = None;
        match self.undo.take() {
            Some(Undo::Name(g, was, now)) => {
                if files::rename(&now, &name_of(Path::new(&was))).is_ok_and(|n| n == was) {
                    self.groups = g;
                    self.save();
                    self.look();
                    self.sel = Some(Act::Thing(was))
                } else {
                    self.say("The old name could not come back.".into(), None)
                }
            }
            Some(Undo::Went(g, went, true)) => {
                // Other files may still be on their way. Until these are back, you can ask again.
                self.undo = Some(Undo::Went(g, went.clone(), true));
                let back = |(was, now): (String, String)| {
                    let p = Path::new(&was);
                    let dir = p.parent()?.to_string_lossy().into_owned();
                    Some((now, dir, p.file_name()?.to_string_lossy().into_owned()))
                };
                let ways = went.into_iter().filter_map(back).collect();
                return Some(Do::Work(Plan {
                    ways,
                    cut: true,
                    why: Why::Back,
                }));
            }
            Some(Undo::Went(g, went, false)) => {
                // Only the copies go, and only into the Recycle Bin.
                let v: Vec<String> = went.into_iter().map(|w| w.1).collect();
                let _ = recycle(&v, owner);
                self.groups = g;
                self.save();
                self.look();
                self.more_in_bin(v.len() as i64);
                let text = if v.iter().any(|p| Path::new(p).exists()) {
                    "Not every copy could go."
                } else {
                    "The copies are in the Recycle Bin."
                };
                self.say(text.into(), None)
            }
            Some(Undo::Groups(g)) => {
                self.groups = g;
                self.save()
            }
            Some(Undo::Files(g, items)) => {
                let back = bring_back(&items, owner).unwrap_or(0);
                // Windows shows a small window of its own meanwhile, and that one has the keyboard now.
                let _ = unsafe { SetForegroundWindow(owner) };
                if back > 0 {
                    // One that did not come back stays in its folder as a missing thing, and shows up again when you restore it yourself.
                    self.groups = g;
                    self.save();
                    self.look();
                    self.more_in_bin(-(back as i64))
                }
                if back < items.len() {
                    let text = match items.len() {
                        1 => "Windows could not bring it back. It is still in the Recycle Bin."
                            .into(),
                        n => format!("{} of {n} are still in the Recycle Bin.", n - back),
                    };
                    self.say(text, None)
                }
            }
            None => {}
        }
        None
    }

    // ---- Mouse
    pub fn grab(&mut self, a: &Act, r: Rect, x: f32, y: f32) {
        let Act::Thing(id) = a else { return };
        let w = self.side + if self.card.is_some() { 10.0 } else { 0.0 };
        let (left, top) = (r.x + (r.w - w) / 2.0, r.y + 11.0);
        self.drag = Some(Drag {
            id: id.clone(),
            from: (x, y),
            at: (x, y),
            grip: (x - left, y - top),
            w,
            live: false,
        })
    }
    /// True while something is in your hand.
    pub fn drag(&mut self, x: f32, y: f32, hit: Option<&Item>) -> bool {
        let card = self.card.is_some();
        let Some(d) = &mut self.drag else {
            return false;
        };
        d.at = (x, y);
        if !d.live {
            if (x - d.from.0).hypot(y - d.from.1) < 6.0 {
                return false;
            }
            d.live = true;
            if !self.picked.has(&d.id) {
                self.picked.clear()
            }
            self.note = None;
            self.undo = None
        }
        let hand = self.hand();
        self.over = hit.map(|i| i.act.clone()).filter(|a| match a {
            Act::Thing(t) => !hand.contains(t) && !card,
            Act::Card(_) | Act::NewFolder | Act::Bin | Act::TakeOut => true,
            _ => false,
        });
        true
    }
    /// You carry files out of the panel: they go to the converter, if that can read them.
    pub fn carried_out(&mut self, room: Rect) -> Option<Vec<String>> {
        let out = |p: (f32, f32)| {
            let r = Rect::new(room.x - 24.0, room.y - 24.0, room.w + 48.0, room.h + 48.0);
            !r.has(p.0, p.1)
        };
        self.drag.as_ref().filter(|d| d.live && out(d.at))?;
        let v = self.hand();
        if !crate::ring::fits(&v) {
            return None;
        }
        self.over = None;
        self.drag = None;
        Some(v)
    }
    /// Let go. True: it was a drag, not a press.
    pub fn drop(&mut self, owner: HWND, room: Rect) -> bool {
        let hand = self.hand();
        let Some(d) = self.drag.take().filter(|d| d.live) else {
            return false;
        };
        let over = self.over.take();
        let a = Rect::new(d.at.0 - d.grip.0, d.at.1 - d.grip.1, d.w, d.w);
        let list = if self.card.is_some() {
            &self.inner
        } else {
            &self.list
        };
        let to = over.clone().unwrap_or(Act::Thing(d.id.clone()));
        let b = list
            .spots
            .iter()
            .find(|s| s.0 == to)
            .map(|(_, r)| {
                let (x, _) = r.mid();
                Rect::new(
                    list.view.x + x - d.w / 2.0,
                    list.view.y + r.y - list.scroll + 11.0,
                    d.w,
                    d.w,
                )
            })
            .unwrap_or(Rect::new(a.x, a.y + 20.0, d.w, d.w));
        self.fly = Some(Fly {
            id: d.id.clone(),
            a,
            b,
            gone: over.is_some(),
            began: Instant::now(),
        });
        match over {
            Some(Act::Card(g)) => {
                if self.groups.home(&d.id).is_none_or(|h| h.id != g) {
                    self.run(Do::Into(hand, g), owner, room);
                }
            }
            Some(Act::Thing(o)) => self.make(&[vec![o], hand].concat()),
            Some(Act::NewFolder) => self.make(&hand),
            Some(Act::TakeOut) => {
                self.run(Do::Out(hand), owner, room);
            }
            Some(Act::Bin) => {
                self.run(Do::Bin(hand), owner, room);
            }
            _ => {}
        }
        true
    }
    /// A click with Ctrl or Shift held, or the same with keys. False: this cannot be selected.
    pub fn choose(&mut self, a: &Act, with: (bool, bool)) -> bool {
        let Act::Thing(i) = a else { return false };
        let l = if self.card.is_some() {
            &self.inner
        } else {
            &self.list
        };
        let all: Vec<&str> = l
            .spots
            .iter()
            .filter_map(|s| match &s.0 {
                Act::Thing(i) => Some(&**i),
                _ => None,
            })
            .collect();
        self.picked.pick(i, with, &all);
        self.sel = Some(a.clone());
        self.note = None;
        // "Delete 3 items for good?" is about the bin, never about what you select.
        self.asking = false;
        true
    }
    pub fn point(&mut self, a: Option<&Act>) {
        if let (Some(m), Some(Act::Choice(i))) = (&mut self.menu, a) {
            m.at = Some(*i)
        }
    }
    /// A press somewhere: a name you were typing is kept.
    pub fn press(&mut self, g: &Gfx, hit: Option<&Item>, x: f32) {
        if let (Some(t), Some(i)) = (&mut self.title, hit) {
            if i.act == Act::Title {
                return t.press(g, title_text(i.r), 19.0, 300, x);
            }
        }
        if let (Some((_, t)), Some(i)) = (&mut self.file, hit) {
            if i.act == Act::Naming {
                let w = (g.width(&t.s, 12.0, 400) + 2.0).min(i.r.w - 12.0);
                return t.press(
                    g,
                    Rect::new(i.r.x + (i.r.w - w) / 2.0, i.r.y, w, i.r.h),
                    12.0,
                    400,
                    x,
                );
            }
        }
        if !hit.is_some_and(|i| i.act == Act::Naming) {
            self.keep_name()
        }
        if hit.is_none() {
            self.picked.clear()
        }
    }

    // ---- Keys and presses
    /// Esc: one step back. False: nothing left to go back from.
    pub fn back(&mut self) -> bool {
        if self.menu.take().is_some() {
        } else if self.drag.take_if(|d| d.live).is_some() {
            self.over = None
        } else if self.naming.take().is_some()
            || self.title.take().is_some()
            || self.file.take().is_some()
        {
        } else if self.asking {
            self.asking = false;
            self.sel = Some(Act::Bin)
        } else if !self.picked.ids.is_empty() {
            self.picked.clear()
        } else if self.card.is_some() {
            self.close_card()
        } else {
            return false;
        }
        true
    }
    pub fn char(&mut self, c: char) {
        if let Some(t) = self.box_() {
            t.put(&c.to_string())
        }
    }
    pub fn typing(&self) -> bool {
        self.naming.is_some() || self.title.is_some() || self.file.is_some()
    }
    fn box_(&mut self) -> Option<&mut Text> {
        self.naming
            .as_mut()
            .map(|n| &mut n.1)
            .or(self.file.as_mut().map(|n| &mut n.1))
            .or(self.title.as_mut())
    }
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, owner: HWND, room: Rect) -> Option<Do> {
        if let Some(m) = &mut self.menu {
            match k {
                VK_DOWN => m.step(1),
                VK_UP => m.step(-1),
                VK_TAB => self.menu = None,
                VK_RETURN | VK_SPACE => {
                    if let Some(i) = m.at {
                        return self.act(&Act::Choice(i), owner, room);
                    }
                }
                _ => {}
            }
            return None;
        }
        if self.box_().is_some() {
            match k {
                VK_RETURN | VK_TAB => self.keep_name(),
                _ => {
                    self.box_().unwrap().key(k, ctrl);
                }
            }
            return None;
        }
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let side = match k {
            VK_DOWN => Some((0.0, 1.0)),
            VK_UP => Some((0.0, -1.0)),
            VK_LEFT => Some((-1.0, 0.0)),
            VK_RIGHT => Some((1.0, 0.0)),
            _ => None,
        };
        if let Some((x, y)) = side {
            let l = if self.card.is_some() {
                &mut self.inner
            } else {
                &mut self.list
            };
            if let Some(a) = l.nearest(self.sel.as_ref(), x, y) {
                l.reveal(&a);
                if shift {
                    if let Some(from) = self.sel.clone().filter(|_| self.picked.ids.is_empty()) {
                        self.choose(&from, (false, true));
                    }
                    self.choose(&a, (false, true));
                }
                self.sel = Some(a)
            }
            return None;
        }
        match k {
            VK_RETURN if ctrl => {
                if let Some(a) = self.sel.clone() {
                    self.choose(&a, (true, false));
                }
            }
            VK_RETURN | VK_SPACE => {
                let a = self.sel.clone()?;
                return self.act(&a, owner, room);
            }
            VK_F2 => {
                let d = match self.sel.clone()? {
                    Act::Card(id) => Do::Rename(id),
                    Act::Thing(i) => Do::Name(i),
                    _ => return None,
                };
                self.run(d, owner, room);
            }
            VK_V if ctrl => return self.run(Do::Paste, owner, room),
            VK_Z if ctrl => return self.undo(owner),
            VK_C | VK_X if ctrl => {
                let v = self.meant();
                if !v.is_empty() {
                    self.run(Do::Take(v, k == VK_X), owner, room);
                }
            }
            VK_DELETE => {
                let v = self.meant();
                if !v.is_empty() {
                    self.run(Do::Bin(v), owner, room);
                }
            }
            VK_BACK if self.card.is_some() => self.close_card(),
            VK_APPS => self.menu_for(None, room),
            VK_F10 if shift => self.menu_for(None, room),
            _ => {}
        }
        None
    }
    /// What a key is about: everything selected, or the one you are on.
    fn meant(&self) -> Vec<String> {
        match &self.sel {
            _ if !self.picked.ids.is_empty() => self.picked.ids.clone(),
            Some(Act::Thing(i)) => vec![i.clone()],
            _ => vec![],
        }
    }
    pub fn menu_for(&mut self, at: Option<(Act, f32, f32)>, room: Rect) {
        let list = if self.card.is_some() {
            &self.inner
        } else {
            &self.list
        };
        let (a, x, y, keys) = match at {
            Some((a, x, y)) => (a, x + 2.0, y + 2.0, false),
            None => {
                let Some(a) = self.sel.clone() else { return };
                let Some((_, r)) = list.spots.iter().find(|s| s.0 == a) else {
                    return;
                };
                (
                    a,
                    list.view.x + r.x + 50.0,
                    list.view.y + r.y - list.scroll + 50.0,
                    true,
                )
            }
        };
        let s = |t: &str| t.to_string();
        let (rows, line) = match &a {
            Act::Card(id) => (
                vec![
                    (s("Open"), Do::Card(*id)),
                    (s("Rename"), Do::Rename(*id)),
                    (s("Delete folder"), Do::Delete(*id)),
                ],
                true,
            ),
            Act::Thing(i) => {
                if !self.picked.has(i) {
                    self.picked.clear()
                }
                let all = if self.picked.ids.len() > 1 {
                    self.picked.ids.clone()
                } else {
                    vec![i.clone()]
                };
                let one = all.len() == 1;
                let home = self.groups.home(i).is_some();
                let mut v = vec![];
                let dir = one && Path::new(i).is_dir();
                if one {
                    v.push((
                        s("Open"),
                        if dir {
                            Do::Look(i.clone())
                        } else {
                            Do::Open(i.clone())
                        },
                    ))
                }
                if one
                    && !dir
                    && Path::new(i).extension().is_some_and(|e| {
                        !e.eq_ignore_ascii_case("lnk") && !e.eq_ignore_ascii_case("exe")
                    })
                {
                    v.push((s("Open with"), Do::With(i.clone())))
                }
                if crate::ring::fits(&all) {
                    v.push((
                        s(if one { "Convert" } else { "Convert together" }),
                        Do::Convert(all.clone()),
                    ))
                }
                v.push((s("Copy"), Do::Take(all.clone(), false)));
                v.push((s("Cut"), Do::Take(all.clone(), true)));
                if one {
                    v.push((s("Rename"), Do::Name(i.clone())))
                }
                if self.card != Some(LOOK) {
                    v.push((
                        s(if home {
                            "Move to another folder"
                        } else {
                            "Put in a folder"
                        }),
                        Do::Move(all.clone()),
                    ))
                }
                if home {
                    v.push((s("Take out of the folder"), Do::Out(all.clone())))
                }
                if one {
                    v.push((s("Show in File Explorer"), Do::Show(i.clone())));
                    v.push((
                        s(if dir {
                            "About this folder"
                        } else {
                            "About this file"
                        }),
                        Do::About(i.clone()),
                    ))
                }
                v.push((s("Move to Recycle Bin"), Do::Bin(all)));
                (v, true)
            }
            Act::Disk(c) => {
                let root = format!("{c}:\\");
                let mut v = vec![
                    (s("Open"), Do::Look(root.clone())),
                    (s("Open in File Explorer"), Do::Open(root.clone())),
                ];
                let stick = self.disks.iter().any(|d| d.root == root && d.stick);
                if stick {
                    v.push((s("Remove safely"), Do::LetGo(root)))
                }
                (v, stick)
            }
            Act::Folders => {
                let mut v = vec![(s("Paste"), Do::Paste)];
                if let (Some(LOOK), Some(d)) = (self.card, self.trail.last()) {
                    v.push((s("Open in File Explorer"), Do::Open(d.clone())))
                }
                (v, false)
            }
            Act::Bin => {
                let mut v = vec![(s("Open"), Do::OpenBin)];
                if self.bin > 0 {
                    v.push((s("Empty Recycle Bin"), Do::AskEmpty))
                }
                let line = v.len() > 1;
                (v, line)
            }
            _ => return,
        };
        self.keep_name();
        if a != Act::Folders {
            self.sel = Some(a.clone())
        }
        self.menu_at = (x, y);
        self.note = None;
        let mut m = Menu::new(a, rows, line, x, y, false, room);
        if keys {
            m.at = Some(0)
        }
        self.menu = Some(m)
    }
    pub fn act(&mut self, a: &Act, owner: HWND, room: Rect) -> Option<Do> {
        self.sel = Some(a.clone());
        match a {
            Act::Card(id) => return self.run(Do::Card(*id), owner, room),
            // A network folder that does not answer would stop everything, so Windows opens those.
            Act::Thing(i) if !i.starts_with("\\\\") && Path::new(i).is_dir() => {
                self.look_into(i.clone())
            }
            Act::Thing(i) => return Some(Do::Open(i.clone())),
            Act::Disk(c) => self.look_into(format!("{c}:\\")),
            Act::NewFolder => self.make(&[]),
            Act::BackAll => self.close_card(),
            Act::Title if self.card != Some(LOOK) => {
                let n = self.groups.get(self.card?)?.name.clone();
                self.title = Some(Text::new(&n, 40))
            }
            Act::Bin => return Some(Do::OpenBin),
            Act::EmptyNo => {
                self.asking = false;
                self.sel = Some(Act::Bin)
            }
            Act::EmptyYes => {
                self.asking = false;
                self.sel = Some(Act::Bin);
                self.emptying = Some(empty_bin());
                self.say("Emptying the Recycle Bin.".into(), None)
            }
            Act::Undo => return self.undo(owner),
            Act::Cancel if self.busy.is_some() => return Some(Do::Stop),
            Act::Many(n) => {
                let v = self.picked.ids.clone();
                self.sel = v.last().cloned().map(Act::Thing);
                let d = match n {
                    1 => Do::Convert(v),
                    2 => {
                        let foot = room.y + room.h - FOOT - 6.0;
                        self.menu_at = (room.x + (room.w - MENU) / 2.0, foot);
                        Do::Move(v)
                    }
                    3 => Do::Bin(v),
                    4 => Do::Take(v, false),
                    _ => {
                        self.picked.clear();
                        return None;
                    }
                };
                return self.run(d, owner, room);
            }
            Act::Choice(i) => {
                let m = self.menu.take()?;
                self.sel = Some(m.of.clone());
                let d = m.rows.into_iter().nth(*i)?.1;
                return self.run(d, owner, room);
            }
            _ => {}
        }
        None
    }

    // ---- Drawing
    pub fn paint(&mut self, p: &mut Page, shelf: &Shelf, r: Rect) {
        let g = p.g;
        g.text(
            "Folders",
            Rect::new(r.x + 31.0, r.y, 300.0, HEAD),
            20.0,
            300,
            Align::Left,
            (INK, 1.0),
        );
        if self.closing && (p.flow.still || self.card_at.elapsed().as_millis() >= 170) {
            self.closing = false;
            self.card = None
        }
        self.list.view = Rect::new(r.x, r.y + HEAD, r.w, r.h - HEAD - FOOT);
        let v = self.list.view;
        self.list.spots.clear();
        p.clip = Some(v);
        g.clip(v, || self.paint_list(p, shelf));
        p.clip = None;
        self.list.move_by(0.0);
        g.fade_ends(
            Rect::new(v.x + 1.0, v.y, v.w - 2.0, v.h),
            self.list.scroll > 2.0,
            self.list.scroll < self.list.most() - 2.0,
            PANEL,
        );
        if self.card.is_some() {
            // What lies under the open folder cannot be used.
            p.items.clear();
            self.paint_card(p, shelf, r)
        }
        self.paint_foot(p, r);
        if let Some(f) = &self.fly {
            let t = f.began.elapsed().as_secs_f32() / if f.gone { 0.13 } else { 0.17 };
            if t >= 1.0 || p.flow.still {
                self.fly = None
            } else {
                let e = ease([0.2, 0.0, 0.0, 1.0], t);
                let k = if f.gone {
                    1.08 - 0.68 * e
                } else {
                    1.08 - 0.08 * e
                };
                let (x, y) = (f.a.x + (f.b.x - f.a.x) * e, f.a.y + (f.b.y - f.a.y) * e);
                let (cx, cy, w) = (x + f.a.w / 2.0, y + f.a.w / 2.0, f.a.w * k);
                g.fade(if f.gone { 1.0 - 0.7 * e } else { 1.0 }, || {
                    shelf.draw(
                        g,
                        &f.id,
                        "",
                        Rect::new(cx - w / 2.0, cy - w / 2.0, w, w),
                        1.0,
                    )
                })
            }
        }
        if let Some(d) = self.drag.as_ref().filter(|d| d.live) {
            let w = d.w * 1.08;
            let b = Rect::new(
                d.at.0 - d.grip.0 - (w - d.w) / 2.0,
                d.at.1 - d.grip.1 - (w - d.w) / 2.0,
                w,
                w,
            );
            shelf.draw(g, &d.id, "", b, 1.0);
            let n = self.hand().len();
            if n > 1 {
                let r = Rect::new(b.x + w - 13.0, b.y - 9.0, 22.0, 22.0);
                g.pill(r, 11.0, (INK, 1.0));
                g.text(&n.to_string(), r, 12.0, 600, Align::Center, (PANEL, 1.0))
            }
        }
        if let Some(n) = &self.note {
            n.paint(p, r, 0x262B2D)
        }
        if let Some(m) = &self.menu {
            m.paint(p, 0x262B2D)
        }
    }
    /// Adds a thing at a place in a list. Gives where it is now, if it can be seen, how lit it is, and how much it is a place to drop on.
    fn put(
        &mut self,
        p: &mut Page,
        inner: bool,
        a: Act,
        spot: Rect,
        name: &str,
    ) -> Option<(Rect, f32, f32)> {
        let l = if inner {
            &mut self.inner
        } else {
            &mut self.list
        };
        let r = Rect::new(
            l.view.x + spot.x,
            l.view.y + spot.y - l.scroll,
            spot.w,
            spot.h,
        );
        let seen = r.y + r.h > l.view.y && r.y < l.view.y + l.view.h;
        l.spots.push((a.clone(), spot));
        if !seen {
            return None;
        }
        let over = p.flow.at(
            format!("over{a:?}"),
            (self.over.as_ref() == Some(&a)) as u8 as f32,
            140.0,
        );
        let of = self.menu.as_ref().is_some_and(|m| m.of == a);
        let dragging = self.drag.as_ref().is_some_and(|d| d.live);
        let mut lit = p.item(a, r, name, Kind::Button);
        if dragging {
            lit = 0.0
        }
        if of {
            lit = 1.0
        }
        Some((r, lit, ease([0.2, 0.0, 0.0, 1.0], over)))
    }
    fn high(g: &Gfx, names: &[String], w: f32, base: f32) -> f32 {
        base + if names.iter().any(|n| g.width(n, 12.0, 400) > w - 7.0) {
            30.0
        } else {
            15.0
        }
    }
    fn away(&self, id: &str) -> f32 {
        let hand = |d: &Drag| d.id == id || self.picked.has(&d.id) && self.picked.has(id);
        if self.drag.as_ref().is_some_and(|d| d.live && hand(d)) {
            0.22
        } else {
            1.0
        }
    }
    fn paint_list(&mut self, p: &mut Page, shelf: &Shelf) {
        let (g, v) = (p.g, self.list.view);
        let (cols, w) = grid(v.w - 44.0, 96.0);
        let groups = self.groups.0.clone();
        let mut y = 0.0;
        let names: Vec<String> = groups
            .iter()
            .map(|x| x.name.clone())
            .chain([NEW.to_string()])
            .collect();
        for (n, row) in names.chunks(cols).enumerate() {
            let h = Self::high(g, row, w, 112.0);
            for (i, name) in row.iter().enumerate() {
                let spot = Rect::new(22.0 + i as f32 * w, y, w, h);
                let group = groups.get(n * cols + i);
                let (a, say) = match group {
                    Some(x) => (Act::Card(x.id), format!("{name}, folder")),
                    None => (Act::NewFolder, NEW.into()),
                };
                let Some((r, lit, over)) = self.put(p, false, a.clone(), spot, &say) else {
                    continue;
                };
                let k = p.pressed(&a) * (1.0 + 0.07 * over);
                let side = 84.0 * k;
                let t = Rect::new(
                    r.x + (w - side) / 2.0,
                    r.y + 11.0 + (84.0 - side) / 2.0,
                    side,
                    side,
                );
                let open = group.is_some() && self.card == group.map(|x| x.id);
                match group {
                    Some(x) if !open => {
                        g.pill(
                            t,
                            22.0 * k,
                            (mix(0x1C2021, 0x2B3032, over.max(lit * 0.7)), 1.0),
                        );
                        for (j, i) in self.inside(x.id).iter().take(9).enumerate() {
                            let (cx, cy) = ((j % 3) as f32, (j / 3) as f32);
                            shelf.draw(
                                g,
                                i,
                                &self.name(i),
                                Rect::new(
                                    t.x + (9.0 + cx * 24.0) * k,
                                    t.y + (9.0 + cy * 24.0) * k,
                                    18.0 * k,
                                    18.0 * k,
                                ),
                                lit.max(over),
                            )
                        }
                    }
                    Some(_) => {}
                    None => {
                        if over > 0.0 {
                            g.pill(t, 22.0 * k, (0x2B3032, over))
                        }
                        g.dashes(t, 22.0 * k, 1.5, (WHITE, 0.26 + 0.24 * lit));
                        g.icon(
                            "M10 4.2v11.6M4.2 10h11.6",
                            t.x + side / 2.0,
                            t.y + side / 2.0,
                            22.0,
                            1.5,
                            (mix(REST, WHITE, lit.max(over)), 1.0),
                            false,
                        )
                    }
                }
                if over > 0.0 {
                    g.frame(t, 22.0 * k, 1.5, (WHITE, 0.75 * over))
                }
                let naming =
                    group.is_some_and(|x| self.naming.as_ref().is_some_and(|n| n.0 == x.id));
                if naming {
                    let b = Rect::new(r.x + 4.0, r.y + 99.0, w - 8.0, 23.0);
                    p.item(Act::Naming, b, "Folder name", Kind::Text);
                    g.pill(b, 7.0, (WHITE, 0.12));
                    let t = &self.naming.as_ref().unwrap().1;
                    let tw = (g.width(&t.s, 12.0, 400) + 2.0).min(w - 20.0);
                    t.paint(
                        g,
                        Rect::new(r.x + (w - tw) / 2.0, b.y, tw, b.h),
                        12.0,
                        400,
                        true,
                        GREEN,
                    )
                } else if !open {
                    g.caption(
                        name,
                        r.x + 3.0,
                        r.y + 103.0,
                        w - 6.0,
                        (mix(SOFT, WHITE, lit), 1.0),
                    )
                }
            }
            y += h + 4.0
        }
        y += 14.0;
        g.text(
            "Not in a folder",
            Rect::new(v.x + 31.0, v.y + y - self.list.scroll, 300.0, 20.0),
            13.0,
            500,
            Align::Left,
            (REST, 1.0),
        );
        y += 26.0;
        let loose = self.loose();
        if loose.is_empty() {
            g.words(
                "Everything is in a folder. Anything new on your desktop shows up here.",
                v.x + 31.0,
                v.y + y - self.list.scroll,
                v.w - 80.0,
                13.5,
                400,
                (DIM, 1.0),
            );
            y += 44.0
        }
        let side = self.side;
        let (cols, w) = grid(v.w - 44.0, side + 52.0);
        for row in loose.chunks(cols) {
            let names: Vec<String> = row.iter().map(|x| x.1.clone()).collect();
            let h = Self::high(g, &names, w, side + 28.0);
            for (i, (id, name)) in row.iter().enumerate() {
                let spot = Rect::new(22.0 + i as f32 * w, y, w, h);
                self.thing(p, shelf, false, id, name, spot, side)
            }
            y += h
        }
        y = self.paint_disks(p, y + 14.0);
        self.list.high = y + 18.0;
        if self.card.is_none() && std::mem::take(&mut self.see) {
            if let Some(a) = &self.sel {
                self.list.reveal(a)
            }
        }
    }
    /// Your drives. The ring shows how full each one is.
    fn paint_disks(&mut self, p: &mut Page, mut y: f32) -> f32 {
        let (g, v) = (p.g, self.list.view);
        let at = Rect::new(v.x + 31.0, v.y + y - self.list.scroll, 300.0, 20.0);
        g.text("Drives", at, 13.0, 500, Align::Left, (REST, 1.0));
        y += 26.0;
        let (cols, w) = grid(v.w - 44.0, 130.0);
        for (n, d) in self.disks.clone().iter().enumerate() {
            let spot = Rect::new(
                22.0 + (n % cols) as f32 * w,
                y + (n / cols) as f32 * 128.0,
                w,
                122.0,
            );
            let c = d.root.chars().next().unwrap();
            let free = format!("{} free", crate::ring::weigh(d.free));
            let say = format!(
                "{}, drive {c}, {free} of {}",
                d.name,
                crate::ring::weigh(d.all)
            );
            let Some((r, lit, _)) = self.put(p, false, Act::Disk(c), spot, &say) else {
                continue;
            };
            p.light(r, 16.0, lit);
            let (x, m) = (r.x + r.w / 2.0, r.y + 39.0);
            let full = 1.0 - d.free as f32 / d.all.max(1) as f32;
            g.ring(x, m, 25.0, 5.0, (WHITE, 0.12));
            g.arc(x, m, 25.0, full, 5.0, (mix(SOFT, WHITE, lit), 1.0));
            g.text(
                &format!("{c}:"),
                Rect::new(x - 20.0, m - 11.0, 40.0, 22.0),
                13.0,
                500,
                Align::Center,
                (mix(SOFT, WHITE, lit), 1.0),
            );
            let t = |t: &str, y: f32, c| {
                g.text(
                    t,
                    Rect::new(r.x + 4.0, r.y + y, r.w - 8.0, 18.0),
                    12.0,
                    400,
                    Align::Center,
                    (c, 1.0),
                )
            };
            t(&d.name, 76.0, mix(SOFT, WHITE, lit));
            t(&free, 94.0, REST)
        }
        y + self.disks.len().div_ceil(cols) as f32 * 128.0
    }
    fn thing(
        &mut self,
        p: &mut Page,
        shelf: &Shelf,
        inner: bool,
        id: &str,
        name: &str,
        spot: Rect,
        side: f32,
    ) {
        let g = p.g;
        let a = Act::Thing(id.into());
        let say = self.picked.say(id, name);
        let Some((r, lit, over)) = self.put(p, inner, a.clone(), spot, &say) else {
            return;
        };
        p.light(r, 16.0, lit);
        self.picked.mark(g, id, r, 15.0);
        let (cx, cy) = (r.x + r.w / 2.0, r.y + 11.0 + side / 2.0);
        // A folder starts to form around it while you hold something above.
        if over > 0.0 {
            let f = 64.0 * (0.7 + 0.3 * over);
            let b = Rect::new(cx - f / 2.0, cy - f / 2.0, f, f);
            g.pill(b, 18.0, (0x2B3032, over));
            g.frame(b, 18.0, 1.5, (WHITE, 0.75 * over))
        }
        let w = side * p.pressed(&a) * (1.0 - 0.34 * over);
        g.fade(self.away(id), || {
            shelf.draw(
                g,
                id,
                name,
                Rect::new(cx - w / 2.0, cy - w / 2.0, w, w),
                lit.max(over),
            );
            if self.file.as_ref().is_some_and(|f| f.0 == id) {
                return;
            }
            g.caption(
                name,
                r.x + 3.0,
                r.y + 19.0 + side,
                r.w - 6.0,
                (mix(SOFT, WHITE, lit), 1.0),
            )
        });
        if let Some((_, t)) = self.file.as_ref().filter(|f| f.0 == id) {
            let b = Rect::new(r.x + 2.0, r.y + 15.0 + side, r.w - 4.0, 23.0);
            p.item(Act::Naming, b, "File name", Kind::Text);
            g.pill(b, 7.0, (0x2B3032, 1.0));
            let w = (g.width(&t.s, 12.0, 400) + 2.0).min(b.w - 12.0);
            t.paint(
                g,
                Rect::new(b.x + (b.w - w) / 2.0, b.y, w, b.h),
                12.0,
                400,
                true,
                GREEN,
            )
        }
    }
    fn paint_card(&mut self, p: &mut Page, shelf: &Shelf, r: Rect) {
        let g = p.g;
        let id = self.card.unwrap();
        let real = self
            .trail
            .last()
            .filter(|_| id == LOOK)
            .map(|d| if d.len() < 4 { d.clone() } else { file_name(d) });
        let Some(name) = real.or_else(|| self.groups.get(id).map(|x| x.name.clone())) else {
            self.card = None;
            return;
        };
        let c = Rect::new(r.x + 10.0, r.y + 10.0, r.w - 20.0, r.h - 77.0);
        let ms = self.card_at.elapsed().as_secs_f32() * 1000.0;
        // 0: a tile, 1: open.
        let (e, seen) = if p.flow.still {
            (if self.closing { 0.0 } else { 1.0 }, 1.0)
        } else if self.closing {
            (
                1.0 - ease([0.3, 0.0, 0.5, 1.0], ms / 170.0),
                1.0 - (ms / 90.0).min(1.0),
            )
        } else {
            (
                ease([0.2, 0.65, 0.2, 1.0], ms / 260.0),
                (ms / 130.0).min(1.0),
            )
        };
        let t = self.tile;
        let b = Rect::new(
            t.x + (c.x - t.x) * e,
            t.y + (c.y - t.y) * e,
            t.w + (c.w - t.w) * e,
            t.h + (c.h - t.h) * e,
        );
        let k = b.w / c.w;
        g.pill(b, 22.0 + (14.0 - 22.0) * e, (0x1C2021, 1.0));
        g.fade(seen, || {
            g.clip(b, || {
                g.at(k, b.x - c.x * k, b.y - c.y * k, || {
                    self.paint_inside(p, shelf, c, id, &name)
                })
            })
        });
        if self.closing {
            p.items.clear()
        }
    }
    fn paint_inside(&mut self, p: &mut Page, shelf: &Shelf, c: Rect, id: u32, name: &str) {
        let g = p.g;
        let k = p.round_button(Act::BackAll, c.x + 10.0, c.y + 12.0, "Back to all folders");
        g.icon(
            "M12.4 4.8L7.2 10l5.2 5.2",
            c.x + 30.0,
            c.y + 32.0,
            20.0,
            1.6,
            (k, 1.0),
            false,
        );
        let real = id == LOOK;
        let top = self.trail.last().is_some_and(|d| d.len() < 4);
        let t = Rect::new(
            c.x + 52.0,
            if real && !top { c.y + 5.0 } else { c.y + 14.0 },
            c.w - 66.0,
            36.0,
        );
        if real && !top {
            let path = self.trail.last().map_or(String::new(), |d| {
                d.trim_end_matches('\\').replace('\\', "  ›  ")
            });
            let b = Rect::new(t.x + 10.0, c.y + 38.0, t.w - 14.0, 18.0);
            // Of a long one the end says more.
            let mut s = &path[..];
            while g.width(s, 12.0, 400) > b.w - 14.0 {
                let Some((_, rest)) = s.split_once("  ›  ") else {
                    break;
                };
                s = rest
            }
            let s = if s.len() < path.len() {
                format!("…  ›  {s}")
            } else {
                s.into()
            };
            g.text(&s, b, 12.0, 400, Align::Left, (DIM, 1.0))
        }
        let l = if real {
            0.0
        } else {
            p.item(Act::Title, t, &format!("Folder name, {name}"), Kind::Text)
        };
        p.light(t, 10.0, if self.title.is_some() { 1.0 } else { l });
        match &self.title {
            Some(x) => x.paint(g, title_text(t), 19.0, 300, true, GREEN),
            None => g.text(name, title_text(t), 19.0, 300, Align::Left, (WHITE, 1.0)),
        }
        let items: Vec<(String, String)> = if real {
            self.there.clone()
        } else {
            self.inside(id)
                .into_iter()
                .map(|i| (i.clone(), self.name(&i)))
                .collect()
        };
        let leaving = !real && self.drag.as_ref().is_some_and(|d| d.live);
        let v = Rect::new(
            c.x,
            c.y + 64.0,
            c.w,
            c.h - 64.0 - if leaving { 74.0 } else { 0.0 },
        );
        self.inner.view = v;
        self.inner.spots.clear();
        let w = (c.w - 28.0) / 3.0;
        p.clip = Some(v);
        g.clip(v, || {
            let mut y = 2.0;
            for row in items.chunks(3) {
                // A real folder can have thousands: measuring every name would take too long.
                let h = if real {
                    self.side + 68.0
                } else {
                    let names: Vec<String> = row.iter().map(|i| i.1.clone()).collect();
                    Self::high(g, &names, w, self.side + 38.0)
                };
                for (i, (id, name)) in row.iter().enumerate() {
                    let spot = Rect::new(14.0 + i as f32 * w, y, w, h);
                    self.thing(p, shelf, true, id, name, spot, self.side + 10.0)
                }
                y += h + 6.0
            }
            self.inner.high = y + 14.0
        });
        p.clip = None;
        if std::mem::take(&mut self.see) {
            if let Some(a) = &self.sel {
                self.inner.reveal(a)
            }
        }
        self.inner.move_by(0.0);
        g.fade_ends(
            v,
            self.inner.scroll > 2.0,
            self.inner.scroll < self.inner.most() - 2.0,
            0x1C2021,
        );
        if items.is_empty() {
            g.words(
                if real {
                    "Nothing in here that you can see."
                } else {
                    "This folder is empty. Drag something from your desktop onto it."
                },
                c.x + 24.0,
                c.y + 68.0,
                c.w - 60.0,
                13.5,
                400,
                (DIM, 1.0),
            );
        }
        if leaving {
            let b = Rect::new(c.x + 14.0, c.y + c.h - 74.0, c.w - 28.0, 60.0);
            p.item(Act::TakeOut, b, "Drop here to take it out", Kind::Button);
            let over = p.flow.at(
                "overout".into(),
                (self.over == Some(Act::TakeOut)) as u8 as f32,
                120.0,
            );
            if over > 0.0 {
                g.pill(b, 14.0, (0x2B3032, over))
            }
            g.dashes(b, 14.0, 1.5, (WHITE, 0.3 + 0.5 * over));
            g.text(
                "Drop here to take it out",
                b,
                13.5,
                400,
                Align::Center,
                (mix(SOFT, WHITE, over), 1.0),
            )
        }
    }
    fn paint_foot(&mut self, p: &mut Page, r: Rect) {
        let g = p.g;
        let y = r.y + r.h - FOOT;
        g.fill(Rect::new(r.x + 1.0, y, r.w - 2.0, 1.0), (WHITE, 0.08));
        let b = Rect::new(r.x + 12.0, y + 9.0, r.w - 24.0, 40.0);
        if let Some((text, part)) = &self.busy {
            let w = b.w - 100.0;
            g.text(
                text,
                Rect::new(b.x + 19.0, b.y + 2.0, w, 22.0),
                13.0,
                400,
                Align::Left,
                (INK, 1.0),
            );
            let q = Rect::new(b.x + 19.0, b.y + 28.0, w - 14.0, 4.0);
            g.pill(q, 2.0, (WHITE, 0.14));
            g.pill(
                Rect::new(q.x, q.y, (q.w * *part as f32 / 100.0).max(4.0), 4.0),
                2.0,
                (WHITE, 1.0),
            );
            p.button(
                Act::Cancel,
                Rect::new(b.x + b.w - 74.0, b.y + 2.0, 74.0, 36.0),
                "Stop",
                false,
            );
            return;
        }
        if self.asking {
            g.text(
                &format!("Delete {} for good?", items(self.bin)),
                Rect::new(b.x + 19.0, b.y, 240.0, 40.0),
                13.5,
                400,
                Align::Left,
                (INK, 1.0),
            );
            p.button(
                Act::EmptyNo,
                Rect::new(b.x + b.w - 156.0, b.y + 2.0, 74.0, 36.0),
                "Cancel",
                false,
            );
            p.button(
                Act::EmptyYes,
                Rect::new(b.x + b.w - 76.0, b.y + 2.0, 76.0, 36.0),
                "Delete",
                true,
            );
            return;
        }
        let over = p.flow.at(
            "overbin".into(),
            (self.over == Some(Act::Bin)) as u8 as f32,
            120.0,
        );
        let dropping = self.over == Some(Act::Bin);
        let count = if self.bin > 0 {
            items(self.bin)
        } else if self.bin < 0 {
            String::new()
        } else {
            "Empty".into()
        };
        let dragging = self.drag.as_ref().is_some_and(|d| d.live);
        if !dragging && !self.picked.ids.is_empty() {
            let all = [(1, "Convert"), (2, "Put in a folder"), (3, "Recycle Bin")];
            // What is in a real folder belongs there, so it can be copied instead.
            let all = if self.card == Some(LOOK) {
                [all[0], (4, "Copy"), all[2]]
            } else {
                all
            };
            let can = &all[!self.picked.fits as usize..];
            return self.picked.paint(p, r, None, "", can);
        }
        let l = p.item(
            Act::Bin,
            b,
            &format!("Recycle Bin, {}", count.to_lowercase()),
            Kind::Button,
        );
        let l = if dragging { over } else { l };
        p.light(b, 12.0, l * (1.0 + 0.6 * over));
        if over > 0.0 {
            g.frame(b, 12.0, 1.5, (WHITE, 0.75 * over))
        }
        let c = (mix(SOFT, WHITE, l), 1.0);
        g.icon(BIN, b.x + 28.0, b.y + 20.0, 22.0, 1.4, c, false);
        let text = if dropping {
            "Move to Recycle Bin"
        } else {
            "Recycle Bin"
        };
        g.text(
            text,
            Rect::new(b.x + 54.0, b.y, 200.0, 40.0),
            13.5,
            400,
            Align::Left,
            c,
        );
        if !dropping {
            g.text(
                &count,
                Rect::new(b.x + 69.0 + g.width(text, 13.5, 400), b.y, 120.0, 40.0),
                13.5,
                400,
                Align::Left,
                (REST, 1.0),
            )
        }
    }
}
fn title_text(t: Rect) -> Rect {
    Rect::new(t.x + 10.0, t.y, t.w - 20.0, t.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    #[test]
    fn groups_keep_everything() {
        let mut g = Groups::default();
        let a = g.make(&s(&["C:\\d\\a.txt", "C:\\d\\b.lnk"]));
        let b = g.make(&s(&["C:\\d\\کتاب.pdf"]));
        g.put_in("C:\\d\\a.txt", b);
        assert_eq!(g.get(a).unwrap().items, s(&["C:\\d\\b.lnk"]));
        assert_eq!(g.home("C:\\d\\a.txt").unwrap().id, b);
        // The same thing is never in two folders.
        g.put_in("C:\\d\\a.txt", b);
        assert_eq!(g.get(b).unwrap().items.len(), 2);
        assert!(g.rename(a, "  Uni\twork \n"));
        assert_eq!(g.get(a).unwrap().name, "Uni work");
        assert!(!g.rename(a, "   "));
        assert_eq!(Groups::parse(&g.text()), Some(g.clone()));
        g.out("C:\\d\\b.lnk");
        assert!(g.home("C:\\d\\b.lnk").is_none());
        assert_eq!(g.0.len(), 2);
    }
    #[test]
    fn broken_file_is_noticed() {
        assert_eq!(Groups::parse(""), None);
        assert_eq!(Groups::parse("something else"), None);
        assert_eq!(Groups::parse(&format!("{MARK}\nitem\tx")), None);
        assert_eq!(Groups::parse(&format!("{MARK}\n")), Some(Groups::default()));
    }
    #[test]
    fn sorted() {
        let d = std::env::temp_dir().join(format!("quanta-sort-{}", std::process::id()));
        std::fs::create_dir_all(d.join("m")).unwrap();
        for (i, (n, big)) in [("b.txt", 9), ("a.zip", 1), ("c.doc", 5)]
            .iter()
            .enumerate()
        {
            let f = std::fs::File::create(d.join(n)).unwrap();
            f.set_len(*big).unwrap();
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000 * i as u64);
            f.set_modified(t).unwrap()
        }
        let names = |sort| -> String {
            let v = on(std::slice::from_ref(&d), sort);
            v.into_iter().map(|x| x.1).collect()
        };
        assert_eq!([0, 1, 2, 3].map(names), ["abcm", "mcab", "mcba", "mbca"]);
        std::fs::remove_dir_all(d).unwrap()
    }
    /// With files made only for this test: into the Recycle Bin and back.
    #[test]
    fn bin_and_back() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let d = std::env::temp_dir().join(format!("quanta-bin-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a folder")).unwrap();
        let mut probes = vec![];
        for (name, inside) in [("quanta test.txt", false), ("a folder", true)] {
            let f = d.join(name);
            let probe = if inside {
                f.join("in it.txt")
            } else {
                f.clone()
            };
            std::fs::write(&probe, "still here").unwrap();
            probes.push((f, probe))
        }
        let paths = s(&[
            &probes[0].0.to_string_lossy(),
            &d.join("not there.txt").to_string_lossy(),
            &probes[1].0.to_string_lossy(),
        ]);
        let items = recycle(&paths, HWND::default()).unwrap();
        assert_eq!(items.len(), 2, "Windows says where both went");
        assert!(probes.iter().all(|p| !p.0.exists()));
        assert_eq!(bring_back(&items, HWND::default()).unwrap(), 2);
        let t = Instant::now();
        while !probes.iter().all(|p| p.1.exists()) && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(20))
        }
        for p in &probes {
            assert_eq!(std::fs::read_to_string(&p.1).unwrap(), "still here")
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
