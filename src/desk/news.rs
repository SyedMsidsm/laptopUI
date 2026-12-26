//! The desktop, third part: the panel behind the time, and the small cards that come with a new notification.
use super::*;
use crate::{
    notify::{Ask, New},
    time::{self, Times},
};

const WIDE: f32 = 334.0;
const HIGH: f32 = 66.0;
/// Small cards beside the strip, the newest at the bottom.
pub struct Cards {
    s: Surface,
    list: Vec<(New, Instant)>,
    dirty: bool,
    at: (i32, i32),
}
impl Desk {
    /// The lock page and the green, when you want them.
    pub fn dress(&self) {
        let r = self.screen;
        if self.set.lock {
            skin::lock(
                &self.g,
                (r.right - r.left) as u32,
                (r.bottom - r.top) as u32,
            )
        }
        if self.set.green {
            skin::paint()
        }
    }
    pub fn switch_times(&mut self) -> Result<()> {
        self.tip.now = None;
        let name = "Time and notifications";
        let was = self.with_sheet(|s| s.name() == name) == Some(true);
        self.close();
        if was {
            self.give_back();
            return Ok(());
        }
        self.cards = None;
        self.mail_seen = self
            .mail
            .look()
            .list
            .iter()
            .map(|n| n.at)
            .max()
            .unwrap_or(0);
        self.mail.ask(Ask::Near(true));
        self.sheet(Box::new(Times::new(self.mail.share())))
    }
    pub fn mail_news(&mut self) -> Result<()> {
        self.dirty = true;
        let fresh = std::mem::take(&mut self.mail.look().fresh);
        if self.with_sheet(|s| s.name() == "Time and notifications") == Some(true) {
            self.panel_dirty = true;
            return self.fit_sheet();
        }
        // Not over a film or a game. They wait behind the time.
        if fresh.is_empty() || self.full {
            return Ok(());
        }
        self.add_cards(fresh)
    }
    pub fn add_cards(&mut self, fresh: Vec<New>) -> Result<()> {
        // The one of a download stays until you have seen it.
        let until = |n: &New| {
            let s = if n.key == start::OWN_DOWNLOAD { 86_400 } else { 7 };
            Instant::now() + Duration::from_secs(s)
        };
        let mut list = self
            .cards
            .take()
            .map_or(vec![], |mut c| std::mem::take(&mut c.list));
        list.extend(fresh.into_iter().map(|n| {
            let t = until(&n);
            (n, t)
        }));
        let from = list.len().saturating_sub(3);
        self.show_cards(list.split_off(from))
    }
    /// The one card with this key: new, changed, or gone.
    pub fn one_card(&mut self, key: &str, now: Option<New>) -> Result<()> {
        let old = (self.cards.as_mut()).and_then(|c| c.list.iter_mut().find(|c| c.0.key == key));
        match (old, now) {
            (None, None) => Ok(()),
            (None, Some(n)) => self.add_cards(vec![n]),
            (Some(c), Some(n)) => {
                if c.0 != n {
                    c.0 = n;
                    self.cards.as_mut().unwrap().dirty = true
                }
                Ok(())
            }
            (Some(_), None) => {
                let mut list = std::mem::take(&mut self.cards.as_mut().unwrap().list);
                list.retain(|c| c.0.key != key);
                self.show_cards(list)
            }
        }
    }
    fn show_cards(&mut self, list: Vec<(New, Instant)>) -> Result<()> {
        self.cards = None;
        if list.is_empty() {
            return Ok(());
        }
        let k = self.scale;
        let px = |v: f32| (v * k) as i32;
        let x = if self.shown { STRIP + 4.0 } else { 6.0 };
        let high = list.len() as f32 * (HIGH + 8.0) + 24.0;
        let y = self.h - high;
        let at = RECT {
            left: self.screen.left + px(x),
            top: self.screen.top + px(y),
            right: self.screen.left + px(x + WIDE + 28.0),
            bottom: self.screen.top + px(y + high),
        };
        let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let (class, name) = (w!("QuantaCards"), w!("New notification"));
        let s = Surface::new(&self.g, class, Some(ui::proc), ex, name, at, k)?;
        ui::never_focus(s.hwnd);
        self.cards = Some(Cards {
            s,
            list,
            dirty: true,
            at: (at.left, at.top),
        });
        Ok(())
    }
    pub fn cards_wake(&self) -> Option<Instant> {
        let c = self.cards.as_ref()?;
        if c.dirty {
            return Some(Instant::now() + Duration::from_millis(8));
        }
        c.list.iter().map(|c| c.1).min()
    }
    pub fn cards_time(&mut self) -> Result<()> {
        let Some(c) = &mut self.cards else {
            return Ok(());
        };
        let now = Instant::now();
        let id = c.s.hwnd.0 as isize;
        if c.list.iter().all(|c| c.1 > now) {
            return Ok(());
        }
        // While you point at them they stay.
        if self.hover.as_ref().is_some_and(|h| h.0 == id) {
            c.list
                .iter_mut()
                .filter(|c| c.1 <= now)
                .for_each(|c| c.1 = now + Duration::from_secs(3));
            return Ok(());
        }
        let left = std::mem::take(&mut c.list)
            .into_iter()
            .filter(|c| c.1 > now)
            .collect();
        self.show_cards(left)
    }
    pub fn draw_cards(&mut self) -> Result<()> {
        let kit = Kit {
            shelf: &self.shelf,
            apps: &self.entries,
            pins: &self.pins,
            strip: &self.apps,
        };
        let Some(c) = &mut self.cards else {
            return Ok(());
        };
        if !std::mem::take(&mut c.dirty) {
            return Ok(());
        }
        let id = c.s.hwnd.0 as isize;
        let mine = |x: &Option<(isize, Act)>| x.as_ref().filter(|x| x.0 == id).map(|x| x.1.clone());
        let (hover, down) = (mine(&self.hover), mine(&self.down));
        let (list, light) = (&c.list, &mut self.light);
        let mut items = vec![];
        c.s.draw(false, |g| {
            let mut p = Page {
                g,
                flow: light,
                hover,
                down,
                items: vec![],
                clip: None,
            };
            for (i, (n, _)) in list.iter().enumerate() {
                let r = Rect::new(10.0, 10.0 + i as f32 * (HIGH + 8.0), WIDE, HIGH);
                // Its window is small, so the shadow is too.
                g.raised(r, 15.0, sky::light(), 0.7);
                time::card(&mut p, &kit, r, n, Act::Do(1, i), Act::Do(2, i))
            }
            items = p.items
        })?;
        c.s.show(c.at.0, c.at.1);
        // The light under the mouse is still on its way.
        c.dirty = self.light.moving;
        let v = View {
            name: "New notification".into(),
            items,
            scale: self.scale,
            focus: None,
        };
        ui::show(c.s.hwnd, v);
        Ok(())
    }
    pub fn on_cards(&mut self, e: Ev) -> Result<Option<Ev>> {
        let id = self.cards.as_ref().map(|c| c.s.hwnd.0 as isize);
        match e {
            Ev::Move(h, x, y) if Some(h) == id => {
                self.at = h;
                self.hover = ui::hit(h, x, y).map(|i| (h, i.act))
            }
            Ev::Leave(h) if Some(h) == id => self.hover = None,
            Ev::Down(h, x, y) if Some(h) == id => self.down = ui::hit(h, x, y).map(|i| (h, i.act)),
            Ev::Up(h, x, y, right) if Some(h) == id => {
                let hit = ui::hit(h, x, y).map(|i| (h, i.act));
                if let (Some((_, Act::Do(what, i))), true, false) =
                    (&hit, hit == self.down.take(), right)
                {
                    let mut list = std::mem::take(&mut self.cards.as_mut().unwrap().list);
                    if *i < list.len() {
                        let n = list.remove(*i).0;
                        if n.id != 0 {
                            self.mail.ask(Ask::Remove(n.id))
                        }
                        if *what == 1 && n.key.ends_with(":\\") {
                            self.hover = None;
                            self.show_cards(list)?;
                            return self.look_into(&n.key).map(|_| None);
                        }
                        if n.key == start::OWN_DOWNLOAD {
                            self.hover = None;
                            self.show_cards(list)?;
                            if *what == 1 {
                                self.show_load()?
                            } else {
                                self.load_off()
                            }
                            return Ok(None);
                        }
                        if *what == 1 && n.id == 0 && n.key.contains(":\\") {
                            apps::open(Path::new(&n.key))
                        } else if *what == 1 && !n.key.is_empty() {
                            apps::open(Path::new(&format!("shell:AppsFolder\\{}", n.key)))
                        }
                    }
                    self.hover = None;
                    return self.show_cards(list).map(|_| None);
                }
            }
            _ => return Ok(Some(e)),
        }
        if let Some(c) = &mut self.cards {
            c.dirty = true
        }
        Ok(None)
    }
}
impl Drop for Cards {
    fn drop(&mut self) {
        ui::forget(self.s.hwnd)
    }
}
