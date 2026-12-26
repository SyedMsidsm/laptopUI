//! The desktop, fourth part: files on their way, and drives that come and go.
use super::*;
use crate::{
    fetch::Link,
    files::{self, Job, Plan, Why},
    load::{self, Card, Load},
    notify::New,
};

impl Desk {
    pub fn work(&mut self, p: Plan) {
        if self.more.job.is_some() {
            self.with_folders(|f, _, _| {
                f.note = Note::new(
                    "One thing at a time. The first files are still on their way.".into(),
                    f.can_undo(),
                )
            });
            self.panel_dirty = true;
            return;
        }
        if !p.ways.is_empty() {
            if p.cut && matches!(p.why, Why::Paste(_)) {
                crate::clips::empty()
            }
            self.more.job = Some(Job::new(p, self.strip.hwnd.0 as isize, ui::NEWS));
            self.show_work()
        }
    }
    pub fn stop_work(&mut self) {
        if let Some(j) = &self.more.job {
            j.stop()
        }
    }
    /// How far it is, in the foot of the Folders panel. Short work never shows.
    fn show_work(&mut self) {
        let Some(j) = &self.more.job else { return };
        if j.began.elapsed().as_millis() < 400 {
            return;
        }
        let what = if j.plan.cut { "Moving" } else { "Copying" };
        let n = j.plan.ways.len();
        let one = || crate::bits::file_name(&j.plan.ways[0].0);
        let text = if n == 1 {
            format!("{what} {}", one())
        } else {
            format!("{what} {n} items")
        };
        let busy = Some((text, j.part()));
        self.panel_dirty |= self
            .with_folders(|f, _, _| std::mem::replace(&mut f.busy, busy.clone()) != busy)
            == Some(true)
    }
    pub fn files_news(&mut self) -> Result<()> {
        if let Some(went) = self.more.job.as_ref().and_then(Job::done) {
            let plan = self.more.job.take().unwrap().plan.clone();
            self.panel_dirty = true;
            if self
                .with_folders(|f, _, _| f.done(&plan, went.clone()))
                .is_none()
            {
                let n = went.len();
                let name = |w: &(String, String)| crate::bits::file_name(&w.1);
                let (title, text) = match (&went[..], plan.why) {
                    ([], _) => (
                        "Nothing was copied".into(),
                        "The file may be open, or the disk full.",
                    ),
                    ([w], Why::Keep) => (
                        name(w),
                        "It is on your desktop now. You find it in Folders.",
                    ),
                    (_, Why::Keep) => (
                        format!("{n} items"),
                        "They are on your desktop now. You find them in Folders.",
                    ),
                    ([w], _) => (name(w), "It is where you wanted it."),
                    _ => (format!("{n} items"), "They are where you wanted them."),
                };
                self.own_card("Files", title, text.into(), String::new())?
            }
        }
        if let Some((file, clip)) = self.more.shooting.as_ref().and_then(|r| r.try_recv().ok()) {
            self.more.shooting = None;
            let (title, text) = match (&file, clip) {
                (Some(_), true) => (
                    "Screenshot copied",
                    "It is also in your Screenshots folder. Click to open it.",
                ),
                (Some(_), false) => (
                    "Screenshot saved",
                    "Another program holds the clipboard. Click to open the picture.",
                ),
                (None, true) => (
                    "Screenshot copied",
                    "It could not be saved as a file. Is the disk full?",
                ),
                _ => (
                    "No screenshot",
                    "Windows did not give the picture. Try it again.",
                ),
            };
            let key = file.map_or(String::new(), |f| f.to_string_lossy().into_owned());
            self.own_card("Screenshot", title.into(), text.into(), key)?
        }
        if let Some(t) = self.more.letting.as_ref().and_then(|r| r.try_recv().ok()) {
            self.more.letting = None;
            let note = Note::new(t.clone(), false);
            self.panel_dirty = true;
            if self.with_folders(|f, _, _| f.note = note).is_none() {
                self.own_card("Drives", t, String::new(), String::new())?
            }
        }
        Ok(())
    }
    pub fn let_go(&mut self, root: &str) {
        let Some(d) = files::disks(files::letters())
            .into_iter()
            .find(|d| d.root == root)
        else {
            return;
        };
        let note = Note::new(format!("Letting go of {}", d.name), false);
        self.with_folders(|f, _, _| f.note = note);
        self.more.letting = Some(files::let_go(&d, self.strip.hwnd.0 as isize, ui::NEWS))
    }
    /// Once a second.
    pub fn stuff_time(&mut self) -> Result<()> {
        self.show_work();
        self.load_left()?;
        let now = files::letters();
        let was = self.more.letters.replace(now).unwrap_or(now);
        let Some(d) = files::disks(now & !was).into_iter().next() else {
            return Ok(());
        };
        let free = format!(
            "{} free of {}. Click to look into it.",
            crate::ring::weigh(d.free),
            crate::ring::weigh(d.all)
        );
        self.own_card(
            "Drives",
            format!("{} ({})", d.name, d.root.trim_end_matches('\\')),
            free,
            d.root,
        )
    }
    /// A click on the card of a drive.
    pub fn look_into(&mut self, root: &str) -> Result<()> {
        self.close();
        self.show_folders()?;
        self.with_folders(|f, _, _| f.look_into(root.into()));
        Ok(())
    }
    /// A link from Start or the clipboard. While one is on its way, that one shows up.
    pub fn load(&mut self, link: Link) -> Result<()> {
        let busy = self.more.load.borrow().as_ref().is_some_and(Load::busy);
        if !busy {
            // The old one is dropped, and stops.
            *self.more.load.borrow_mut() = Some(Load::new(link, self.strip.hwnd.0 as isize))
        }
        self.show_load()
    }
    /// You chose Download in the clipboard.
    pub fn bar_load(&mut self) -> Result<()> {
        match self.with_bar(|b, _, _, _| b.load.take()).flatten() {
            Some(l) => self.load(l),
            None => Ok(()),
        }
    }
    pub fn show_load(&mut self) -> Result<()> {
        self.close();
        self.sheet(Box::new(Card::new(self.more.load.clone())))
    }
    fn sees_load(&mut self) -> bool {
        self.with_sheet(|s| s.name() == load::NAME) == Some(true)
    }
    pub fn load_news(&mut self) -> Result<()> {
        if !self.more.load.borrow_mut().as_mut().is_some_and(Load::hear) {
            return Ok(());
        }
        if self.sees_load() {
            if let Some(l) = self.more.load.borrow_mut().as_mut() {
                l.news_due &= l.busy()
            }
            let first = self.with_sheet(|s| s.first()).flatten();
            if let Some(p) = &mut self.panel {
                // Another page has other buttons.
                if !p.keys || self.more.load.borrow().as_ref().is_some_and(|l| !l.busy()) {
                    p.focus = first
                }
            }
            self.panel_dirty = true;
            return self.fit_sheet();
        }
        self.load_left()
    }
    /// The card is closed: what has begun goes on, everything else ends.
    fn load_left(&mut self) -> Result<()> {
        if self.more.load.borrow().is_none() || self.sees_load() {
            return Ok(());
        }
        let (busy, end) = {
            let mut l = self.more.load.borrow_mut();
            let l = l.as_mut().unwrap();
            (l.busy().then(|| std::mem::replace(&mut l.told, true)), l.end())
        };
        let key = start::OWN_DOWNLOAD.to_string();
        match (busy, end) {
            (Some(true), _) => Ok(()),
            (Some(false), _) => {
                let t = "It goes on. Click to see how far it is.";
                self.own_card(load::NAME, "Downloading".into(), t.into(), key)
            }
            (None, end) => {
                let due = self.more.load.borrow_mut().take().is_some_and(|l| l.news_due);
                match end.filter(|_| due) {
                    Some((title, text, key)) => {
                        // The one that says it goes on is not true any more.
                        if let Some(c) = &mut self.cards {
                            c.drop_key(start::OWN_DOWNLOAD)
                        }
                        self.own_card(load::NAME, title, text, key)
                    }
                    None => Ok(()),
                }
            }
        }
    }
    pub fn own_card(&mut self, app: &str, title: String, text: String, key: String) -> Result<()> {
        self.add_cards(vec![New {
            id: 0,
            app: app.into(),
            key,
            title,
            text,
            at: 0,
        }])
    }
    /// Dropped on the stars, to stay. The old file stays too: it may belong to the other program.
    pub fn keep(&mut self, all: &[PathBuf]) {
        let Some(to) = folders::desktops().into_iter().next() else {
            return;
        };
        let to = to.to_string_lossy().into_owned();
        let ways = all
            .iter()
            .map(|f| (f.to_string_lossy().into_owned(), to.clone(), String::new()))
            .collect();
        self.work(Plan {
            ways,
            cut: false,
            why: Why::Keep,
        })
    }
}
