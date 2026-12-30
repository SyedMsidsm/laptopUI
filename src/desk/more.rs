//! The desktop, second half: Alt+Tab, the smaller panels, and what you can do with a logo on the strip.
use super::*;
use crate::{
    flip::{self, Flip},
    keys::*,
    sheet::{Menu, Sheet, Want},
    spaces::{self, Way},
};
use std::collections::HashMap;

/// A logo in your hand.
struct Held {
    key: String,
    /// Where the mouse went down, and where it is.
    from: f32,
    y: f32,
    moves: bool,
}
/// A window in its real place, while everything else is dark.
struct Big {
    s: Surface,
    h: isize,
    thumb: isize,
}
/// Volume or brightness, beside the strip.
struct Sign {
    s: Surface,
    bright: bool,
    v: u8,
    began: Instant,
    gone: Instant,
    dirty: bool,
}
#[derive(Default)]
pub struct More {
    flip: Option<Flip>,
    flip_at: Option<Instant>,
    big: Option<Big>,
    big_at: Option<(Instant, isize)>,
    held: Option<Held>,
    /// Windows that want you, and since when.
    pub calls: HashMap<isize, Instant>,
    /// You hold a file over this logo.
    over: Option<(String, Instant)>,
    sign: Option<Sign>,
    /// Waits until the other window has the keyboard.
    words: Option<(String, Instant)>,
    /// Until when you can say that you see the changed screens.
    screens: Option<Instant>,
    shot: Option<crate::shot::Shot>,
    pub film: Option<crate::record::Film>,
    pub load: crate::load::Shared,
    /// The picture is on its way to the disk.
    pub shooting: Option<std::sync::mpsc::Receiver<(Option<PathBuf>, bool)>>,
    pub job: Option<crate::files::Job>,
    pub sides: Vec<super::second::Side>,
    pub glance: Option<super::second::Glance>,
    pub letting: Option<std::sync::mpsc::Receiver<String>>,
    /// The drives there are.
    pub letters: Option<u32>,
}
/// The name of a new picture or film: what it is, and when it was made.
pub fn named(what: &str) -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{what} {}-{:02}-{:02} {:02}.{:02}.{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}
/// A window asks for you: its mark blinks three times.
pub fn blink(t: &Instant) -> f32 {
    let t = t.elapsed().as_secs_f32();
    if t > 1.8 {
        1.0
    } else {
        0.5 - 0.5 * (t / 0.6 * std::f32::consts::TAU).cos()
    }
}
fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

/// What a logo shows: a download, and how many things wait.
pub struct Badge {
    done: Option<f32>,
    pic: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    count: usize,
}
pub fn draw_mark(g: &Gfx, m: &Badge, b: Rect, bg: u32) {
    if let Some(d) = m.done {
        let r = Rect::new(b.x, b.y + b.h + 3.0, b.w, 3.0);
        g.pill(r, 1.5, (WHITE, 0.2));
        g.pill(
            Rect::new(r.x, r.y, (r.w * d).max(3.0), r.h),
            1.5,
            (WHITE, 1.0),
        )
    }
    let (x, y) = (b.x + b.w - 1.0, b.y + 2.0);
    if let Some(p) = &m.pic {
        g.dot(x, y, 8.5, (bg, 1.0));
        g.picture(p, Rect::new(x - 7.0, y - 7.0, 14.0, 14.0), 1.0)
    } else if m.count > 0 {
        let t = if m.count > 99 {
            "99".into()
        } else {
            m.count.to_string()
        };
        let w = (g.width(&t, 10.0, 600) + 7.0).max(14.0);
        g.pill(
            Rect::new(x - w / 2.0 - 1.5, y - 8.5, w + 3.0, 17.0),
            8.5,
            (bg, 1.0),
        );
        let r = Rect::new(x - w / 2.0, y - 7.0, w, 14.0);
        g.pill(r, 7.0, (WHITE, 1.0));
        g.text(&t, r, 10.0, 600, Align::Center, (0x08090A, 1.0))
    }
}
/// Under the previews: what plays, and back, play and next.
pub fn draw_song(p: &mut Page, s: &Song, r: Rect) {
    let (g, y) = (p.g, r.y + r.h - SONG - 4.0);
    let x = r.x + r.w - 14.0 - 3.0 * 34.0;
    let t = if s.by.is_empty() {
        s.title.clone()
    } else {
        format!("{}, {}", s.title, s.by)
    };
    // With one window there is only room for the buttons.
    if x - r.x > 90.0 {
        let b = Rect::new(r.x + 18.0, y, x - r.x - 26.0, 32.0);
        g.text(&t, b, 12.0, 400, Align::Left, (DIM, 1.0))
    }
    let play = if s.on {
        ("Pause", "M7 5v10M13 5v10")
    } else {
        ("Play", "M7 4.6v10.8L15.4 10z")
    };
    for (i, (name, d)) in [
        ("Back", "M14.5 5v10L7.5 10zM5.5 5v10"),
        play,
        ("Next", "M5.5 5v10l7-5zM14.5 5v10"),
    ]
    .into_iter()
    .enumerate()
    {
        let b = Rect::new(x + i as f32 * 34.0, y, 32.0, 32.0);
        let l = p.item(Act::Do(PLAY, i), b, &format!("{name}, {t}"), Kind::Button);
        p.light(b, 10.0, l * 1.4);
        let (a, c) = b.mid();
        g.icon(d, a, c, 17.0, 1.6, (mix(SOFT, WHITE, l), 1.0), false)
    }
}

impl Desk {
    pub fn more_stale(&self) -> bool {
        self.more.flip.as_ref().is_some_and(Flip::stale)
    }
    /// The signs of all logos on the strip, in their order.
    pub fn marks(&mut self) -> Vec<Badge> {
        let mail = self.mail.share();
        let mail = mail.lock().unwrap_or_else(|e| e.into_inner());
        let one = |a: &apps::App| {
            let m = tray::mark(&a.wins);
            let h = a.wins.first().map_or(0, |h| h.0 as isize);
            let pic = (m.icon != 0)
                .then(|| self.album.sign(&self.g, h, &m))
                .flatten();
            let id =
                |n: &&crate::notify::New| !a.id.is_empty() && n.key.eq_ignore_ascii_case(&a.id);
            Badge {
                done: m.done,
                pic: pic.map(|p| p.full.clone()),
                count: mail.list.iter().filter(id).count(),
            }
        };
        self.apps.list.iter().map(one).collect()
    }
    // ---- Time
    pub fn more_next(&self) -> Option<Instant> {
        let m = &self.more;
        let soon = m.flip.as_ref().is_some_and(|f| f.shown && f.dirty)
            || m.sign
                .as_ref()
                .is_some_and(|s| s.began.elapsed().as_millis() < 150);
        [
            (soon || m.shot.as_ref().is_some_and(|s| s.dirty))
                .then(|| Instant::now() + Duration::from_millis(8)),
            m.film.as_ref().and_then(|f| f.wake()),
            m.screens,
            m.words
                .is_some()
                .then(|| Instant::now() + Duration::from_millis(20)),
            m.flip_at,
            m.big_at.map(|b| b.0),
            m.sign.as_ref().map(|s| s.gone),
            self.cards_wake(),
            self.panel.as_ref().and_then(|p| match &p.what {
                What::Sheet(s) => s.wake(),
                _ => None,
            }),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    pub fn more_moving(&self) -> bool {
        self.shown
            && self
                .more
                .calls
                .values()
                .any(|t| t.elapsed().as_secs_f32() < 1.8)
    }
    pub fn more_time(&mut self) -> Result<()> {
        if let Some((_, h)) = self.more.big_at.take_if(|b| b.0 <= Instant::now()) {
            self.look_big(h)?
        }
        if self
            .more
            .sign
            .as_ref()
            .is_some_and(|s| s.gone <= Instant::now())
        {
            self.more.sign = None
        }
        if due(&mut self.more.screens) {
            // You said nothing, so you may see nothing.
            if let Some((old, _)) = crate::screens::waits() {
                crate::screens::undo(old)
            }
            if self.with_sheet(|s| s.name() == "Second screen") == Some(true) {
                self.close()
            }
        }
        self.cards_time()?;
        if let Some((t, at)) = self.more.words.take() {
            let there =
                unsafe { GetForegroundWindow() } == self.front && at.elapsed().as_millis() > 40;
            if there {
                apps::type_in(&t)
            } else if at.elapsed().as_millis() < 1500 {
                self.more.words = Some((t, at))
            }
        }
        let wake = self.with_sheet(|s| s.wake()).flatten();
        if wake.is_some_and(|t| t <= Instant::now()) {
            self.panel_dirty = true;
            self.fit_sheet()?
        }
        Ok(())
    }
    pub fn draw_more(&mut self) -> Result<()> {
        if due(&mut self.more.flip_at)
            || self.more.flip.as_ref().is_some_and(|f| f.shown && f.dirty)
        {
            let f = self.more.flip.as_mut().unwrap();
            let id = f.s.hwnd.0 as isize;
            let mine =
                |x: &Option<(isize, Act)>| x.as_ref().filter(|x| x.0 == id).map(|x| x.1.clone());
            let list = &self.apps.list;
            f.draw(&mut self.light, mine(&self.hover), mine(&self.down), |k| {
                list.iter().find(|a| a.key == k)?.pics.as_ref()
            })?
        }
        if let Some(s) = &mut self.more.shot {
            s.draw(&mut self.light)?
        }
        if let Some(f) = &mut self.more.film {
            f.draw(&mut self.light)?
        }
        let peek = matches!(
            &self.panel,
            Some(Panel {
                what: What::Peek { .. },
                closing: None,
                ..
            })
        );
        self.more.big.take_if(|_| !peek);
        self.draw_cards()?;
        self.draw_sign()
    }

    // ---- What happens
    /// Gives the event back when it was meant for something else.
    pub fn on_more(&mut self, e: Ev) -> Result<Option<Ev>> {
        let Some(e) = self.on_shot(e)? else {
            return Ok(None);
        };
        let Some(e) = self.on_film(e) else {
            return Ok(None);
        };
        let Some(e) = self.on_cards(e)? else {
            return Ok(None);
        };
        let flip = self.more.flip.as_ref().map(|f| f.s.hwnd.0 as isize);
        let strip = self.strip.hwnd.0 as isize;
        match e {
            Ev::Hot(k) => self.hot(k)?,
            Ev::Calls(h) => self.called(h),
            Ev::Move(h, x, y) if Some(h) == flip => {
                self.at = h;
                let hit = ui::hit(h, x, y).map(|i| (h, i.act));
                let f = self.more.flip.as_mut().unwrap();
                if f.drag(x, y) {
                    return Ok(None);
                }
                if hit != self.hover {
                    self.hover = hit.clone();
                    f.dirty = true
                }
                if mouse() != f.rest
                    && let Some((_, Act::Window(w) | Act::CloseIt(w))) = hit
                {
                    f.choose(w)
                }
            }
            Ev::Leave(h) if Some(h) == flip => {
                self.hover = None;
                self.more.flip.as_mut().unwrap().dirty = true
            }
            Ev::Down(h, x, y) if Some(h) == flip => {
                self.down = ui::hit(h, x, y).map(|i| (h, i.act));
                let f = self.more.flip.as_mut().unwrap();
                if let Some((_, Act::Window(w))) = self.down {
                    f.grab(w, x, y)
                }
                f.dirty = true
            }
            Ev::Up(h, x, y, right) if Some(h) == flip => {
                let down = self.down.take();
                let hit = ui::hit(h, x, y).map(|i| (h, i.act));
                let (to, news) = (self.strip.hwnd.0 as isize, ui::NEWS);
                let f = self.more.flip.as_mut().unwrap();
                f.dirty = true;
                if let Some(carried) = f.drop() {
                    if let Some((w, id)) = carried {
                        spaces::go(Way::Bring(w, id), to, news)
                    }
                    return Ok(None);
                }
                if !right && hit == down {
                    match hit {
                        Some((_, Act::Window(w))) => {
                            self.more.flip.as_mut().unwrap().choose(w);
                            self.end_flip(true)
                        }
                        Some((_, Act::CloseIt(w))) => apps::close(hwnd(w)),
                        Some((_, Act::Do(what, i))) => {
                            let id = f.space(i);
                            match (what, id) {
                                (flip::MAKE, _) => spaces::go(Way::Make, to, news),
                                (flip::AWAY, Some(id)) => spaces::go(Way::Remove(id), to, news),
                                (_, Some(id)) => {
                                    self.end_flip(false);
                                    spaces::go(Way::Go(id), to, news)
                                }
                                _ => {}
                            }
                        }
                        None if f.view() => self.end_flip(false),
                        _ => {}
                    }
                }
            }
            Ev::Wheel(h, n) if Some(h) == flip => self
                .more
                .flip
                .as_mut()
                .unwrap()
                .step(if n > 0.0 { -1 } else { 1 }),
            // The mouse went off the small picture, into the dark.
            Ev::Move(h, ..)
                if self
                    .more
                    .big
                    .as_ref()
                    .is_some_and(|b| b.s.hwnd.0 as isize == h) =>
            {
                self.more.big = None;
                self.close()
            }
            Ev::Down(h, x, y) if h == strip => {
                if let Some(Item {
                    act: Act::App(key), ..
                }) = ui::hit(h, x, y)
                {
                    self.more.held = Some(Held {
                        key,
                        from: y,
                        y,
                        moves: false,
                    })
                }
                return Ok(Some(e));
            }
            Ev::Move(h, _, y) if h == strip && self.more.held.is_some() => {
                self.carry_logo(y);
                if !self.more.held.as_ref().unwrap().moves {
                    return Ok(Some(e));
                }
            }
            Ev::Up(h, _, _, right) if h == strip => {
                let held = self.more.held.take();
                if let Some(Held { moves: true, .. }) = held {
                    self.dirty = true;
                    self.down = None;
                    if self.apps.keep_order().is_err() {
                        self.say(
                            "Your order could not be saved. Is the disk full?".into(),
                            200.0,
                        )
                    }
                    return Ok(None);
                }
                if let (Some(Held { key, .. }), false) = (held, right)
                    && unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0
                {
                    self.down = None;
                    self.once_more(&key);
                    return Ok(None);
                }
                return Ok(Some(e));
            }
            Ev::Middle(h, x, y) if h == strip => {
                if let Some(Item {
                    act: Act::App(k), ..
                }) = ui::hit(h, x, y)
                {
                    self.close();
                    self.once_more(&k)
                }
            }
            Ev::Middle(..) => {}
            _ => return Ok(Some(e)),
        }
        Ok(None)
    }
    pub fn hot(&mut self, k: usize) -> Result<()> {
        match k {
            NEXT => return self.flip(1),
            PREV => return self.flip(-1),
            WEST | EAST | UP | DOWN => {
                if let Some(f) = &mut self.more.flip {
                    match k {
                        WEST => f.step(-1),
                        EAST => f.step(1),
                        _ => f.up_down(k == DOWN),
                    }
                    self.more.flip_at.get_or_insert(Instant::now());
                }
            }
            GO => self.end_flip(true),
            DROP => self.end_flip(false),
            SHUT => {
                if let Some(h) = self.more.flip.as_ref().and_then(Flip::window) {
                    apps::close(h)
                }
            }
            VIEW => {
                keys::FLIP.store(2, SeqCst);
                self.flip(0)?;
                self.more.flip_at = self.more.flip.as_ref().map(|_| Instant::now())
            }
            LOUD | LESS | MUTE => self.loud(k)?,
            RUN => self.tool(|| Box::new(crate::run::Run::new()))?,
            EMOJI => self.tool(|| Box::new(crate::emoji::Emoji::new()))?,
            SCREENS => self.tool(|| Box::new(crate::screens::Screens::new()))?,
            SNAP => {
                if let Some(s) = crate::snap::Snap::new(unsafe { GetForegroundWindow() }) {
                    self.sheet(Box::new(s))?
                }
            }
            EXPERT => self.tool(|| Box::new(Menu::expert(40.0)))?,
            START => {
                self.act(Act::Start, None)?;
            }
            TASKS => {
                self.act(Act::Load, None)?;
            }
            TIME => self.switch_times()?,
            QUICK => {
                self.act(Act::Quick, None)?;
            }
            NUMBER..AGAIN => self.number(k - NUMBER, false),
            AGAIN..50 => self.number(k - AGAIN, true),
            BRIGHT.. => {
                let v = (k - BRIGHT) as u8;
                if self.sys.bright != Some(v) {
                    self.sys.bright = Some(v);
                    self.panel_dirty = true;
                    // While you move the slider you see it there.
                    if self.with_quick(|_, _| ()).is_none() {
                        self.sign(true, v)?
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    // ---- Pictures of the screen
    pub fn shoots(&self) -> bool {
        self.more.shot.is_some()
    }
    /// You choose an area or a window, and then it is filmed.
    pub fn choose_film(&mut self) -> Result<()> {
        self.on_shot(Ev::Hot(SHOT))?;
        if let Some(s) = &mut self.more.shot {
            s.film()
        }
        Ok(())
    }
    pub fn on_shot(&mut self, e: Ev) -> Result<Option<Ev>> {
        let Some(s) = &mut self.more.shot else {
            if matches!(e, Ev::Hot(SHOT)) {
                let s = crate::shot::Shot::new(
                    &self.g,
                    &self.monitors,
                    mouse(),
                    self.more.film.is_none(),
                    (self.set.sound, self.set.mic),
                )?;
                let h = s.window();
                self.more.shot = Some(s);
                keys::PANEL.store(true, SeqCst);
                // It must be there before it can take the keyboard.
                self.draw_more()?;
                take_front(h);
                return Ok(None);
            }
            return Ok(Some(e));
        };
        let done = match e {
            Ev::Move(h, x, y) if s.mine(h) => {
                s.mouse(h, x, y);
                return Ok(None);
            }
            Ev::Down(h, x, y) if s.mine(h) => {
                s.down(h, x, y);
                return Ok(None);
            }
            Ev::Up(h, _, _, true) if s.mine(h) => None,
            Ev::Up(h, x, y, _) if s.mine(h) => match s.up(h, x, y) {
                None => return Ok(None),
                r => r,
            },
            Ev::Hot(SHOT) | Ev::Key(VK_RETURN, _) => Some(s.whole()),
            Ev::Use(a) => match s.act(&a) {
                None => return Ok(None),
                r => r,
            },
            Ev::Key(VK_TAB, _) => {
                s.other();
                return Ok(None);
            }
            Ev::Escape | Ev::Start => None,
            Ev::Shut(h) if s.mine(h) => None,
            // Another window came in front.
            Ev::Lost(h) if s.mine(h) => {
                let now = unsafe { GetForegroundWindow() }.0 as isize;
                if now == 0 || s.mine(now) {
                    return Ok(None);
                }
                None
            }
            Ev::Key(..) | Ev::Char(_) => return Ok(None),
            _ => return Ok(Some(e)),
        };
        let done = done.map(|r| (r, (!s.video).then(|| s.picture(&r))));
        let hears = (s.sound, s.mic);
        self.more.shot = None;
        if hears != (self.set.sound, self.set.mic) {
            (self.set.sound, self.set.mic) = hears;
            self.set.save();
        }
        keys::PANEL.store(self.has_panel() || self.has_more(), SeqCst);
        self.give_back_mine();
        if let Some((r, i)) = done {
            let n = named(if i.is_some() { "Screenshot" } else { "Recording" });
            let Some(i) = i else {
                return self.film(&r, &n).map(|_| None);
            };
            self.more.shooting = Some(crate::shot::save(
                i,
                n,
                self.strip.hwnd.0 as isize,
                ui::NEWS,
            ))
        }
        Ok(None)
    }
    /// Records this part of the screen.
    pub fn film(&mut self, r: &RECT, name: &str) -> Result<()> {
        use crate::{record::Film, shot};
        let at = POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        };
        let on = self.monitors.iter();
        let on = on
            .copied()
            .find(|m| unsafe { PtInRect(&m.0, at) }.as_bool())
            .unwrap_or(self.monitors[0]);
        let hears = (self.set.sound, self.set.mic);
        let tell = self.strip.hwnd.0 as isize;
        self.more.film = shot::folder(&windows::Win32::UI::Shell::FOLDERID_AppCaptures)
            .and_then(|d| shot::free(&d, name, "mp4"))
            .and_then(|f| Film::start(&self.g, r, &on, hears, f, tell, ui::NEWS).ok());
        if self.more.film.is_none() {
            return self.film_card("bad", PathBuf::new());
        }
        Ok(())
    }
    pub fn film_card(&mut self, how: &str, file: PathBuf) -> Result<()> {
        let (title, text) = match how {
            "done" => (
                "Recording saved",
                "It is in Videos, in the folder Captures. Click to open it.",
            ),
            "cut" => (
                "Recording stopped early",
                "Your screen changed or the disk is full. Click to open what is there.",
            ),
            "left" => (
                "Recording not finished",
                "Windows could not close the film. What there is stays in Videos, in Captures.",
            ),
            "deaf" => (
                "No microphone",
                "It did not open. The recording goes on without your voice.",
            ),
            _ => ("No recording", "Windows could not record this. Try it again."),
        };
        let key = if ["done", "cut", "left"].contains(&how) {
            file.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        self.own_card("Recording", title.into(), text.into(), key)
    }
    pub fn film_news(&mut self) -> Result<()> {
        while let Some(f) = &mut self.more.film {
            let Ok(t) = f.news.try_recv() else { break };
            if t == "on" {
                f.on();
                continue;
            }
            let file = f.file.clone();
            if t != "deaf" {
                self.more.film = None
            }
            self.film_card(&t, file)?
        }
        Ok(())
    }
    fn on_film(&mut self, e: Ev) -> Option<Ev> {
        let Some(f) = &mut self.more.film else {
            return Some(e);
        };
        let (id, to) = (f.window(), mouse());
        match e {
            Ev::Move(h, x, y) if h == id => {
                self.at = h;
                self.hover = None;
                f.mouse(x, y, to)
            }
            Ev::Leave(h) if h == id => f.leave(),
            Ev::Down(h, x, y) if h == id => f.press(x, y, to),
            Ev::Up(h, x, y, false) if h == id => f.let_go(x, y, to),
            Ev::Use(a) if crate::record::Film::knows(&a) => f.act(&a),
            e => return Some(e),
        }
        None
    }
    /// After a start too: changed screens can start Quanta again.
    pub fn ask_screens(&mut self) -> Result<()> {
        let Some((_, until)) = crate::screens::waits() else {
            return Ok(());
        };
        self.more.screens = Some(until);
        self.sheet(Box::new(crate::screens::Screens::new()))
    }
    /// The same key again closes it.
    fn tool(&mut self, new: impl FnOnce() -> Box<dyn Sheet>) -> Result<()> {
        let s = new();
        let same = self.with_sheet(|o| o.name() == s.name()) == Some(true);
        self.close();
        if same {
            self.give_back();
            return Ok(());
        }
        self.sheet(s)
    }

    // ---- Alt+Tab
    fn flip(&mut self, by: i32) -> Result<()> {
        let view = keys::FLIP.load(SeqCst) == 2 && by == 0;
        if view && self.more.flip.is_some() {
            // Win+Tab again closes it.
            self.end_flip(false);
            return Ok(());
        }
        if let Some(f) = &mut self.more.flip {
            f.step(by);
            // You press Tab again, so you want to see where you are.
            self.more.flip_at.get_or_insert(Instant::now());
            return Ok(());
        }
        self.close();
        self.more.big = None;
        self.refresh();
        let all = apps::windows();
        if all.is_empty() && !view {
            keys::FLIP.store(0, SeqCst);
            return Ok(());
        }
        // Too little memory for the picture, for example. Then there is no picture, and the desktop goes on.
        let Ok(mut f) = self.new_flip(all, view) else {
            keys::FLIP.store(0, SeqCst);
            return Ok(());
        };
        // The window you use stands first. A desktop without one in front begins at the first.
        let there = f.window() == Some(unsafe { GetForegroundWindow() });
        f.step(if there || by < 0 { by } else { 0 });
        self.more.flip = Some(f);
        // A quick tap goes over without a picture, as in Windows.
        self.more.flip_at = ms(if self.still { 0 } else { 110 });
        Ok(())
    }
    fn new_flip(&self, all: Vec<HWND>, view: bool) -> Result<Flip> {
        let key = |h: HWND| {
            let a = self.apps.list.iter().find(|a| a.wins.contains(&h));
            a.map_or(String::new(), |a| a.key.clone())
        };
        Flip::new(&self.g, all, key, self.screen, self.scale, mouse(), view)
    }
    fn end_flip(&mut self, go: bool) {
        keys::FLIP.store(0, SeqCst);
        self.more.flip_at = None;
        if let Some(f) = self.more.flip.take() {
            self.hover = None;
            if let Some(h) = f.window().filter(|_| go) {
                apps::front(h)
            }
        }
    }
    /// A window opened or closed meanwhile.
    pub fn more_refresh(&mut self, all: &[HWND]) {
        let front = self.front.0 as isize;
        let n = self.more.calls.len();
        self.more
            .calls
            .retain(|h, _| *h != front && all.iter().any(|w| w.0 as isize == *h));
        self.dirty |= n != self.more.calls.len();
        let Some(f) = &self.more.flip else { return };
        let now: Vec<_> = f.windows().collect();
        if now.len() == all.len() && now.iter().all(|h| all.contains(h)) && !f.stale() {
            return;
        }
        let mut new: Vec<_> = now.into_iter().filter(|h| all.contains(h)).collect();
        new.extend(
            all.iter()
                .filter(|h| !new.contains(h))
                .copied()
                .collect::<Vec<_>>(),
        );
        let (at, rest, view) = (f.at, f.rest, f.view());
        if new.is_empty() && !view {
            return self.end_flip(false);
        }
        if let Ok(mut f) = self.new_flip(new, view) {
            f.rest = rest;
            f.step(at as i32);
            if at >= f.windows().count() {
                f.step(-1)
            }
            self.more.flip = Some(f);
            self.more.flip_at = Some(Instant::now())
        }
    }

    // ---- Logos
    /// The middle of a logo on the strip.
    fn logo_y(&self, key: &str) -> f32 {
        let i = self
            .apps
            .list
            .iter()
            .position(|a| a.key == key)
            .unwrap_or(0);
        TOP + (i as f32 + 0.5) * CELL - self.scroll
    }
    /// Which logo is in your hand, and where.
    pub fn held(&self) -> Option<(String, f32)> {
        self.more
            .held
            .as_ref()
            .filter(|h| h.moves)
            .map(|h| (h.key.clone(), h.y))
    }
    fn carry_logo(&mut self, y: f32) {
        let Some(h) = &mut self.more.held else { return };
        h.y = y;
        if !h.moves && (y - h.from).abs() < 7.0 {
            return;
        }
        h.moves = true;
        let key = h.key.clone();
        self.dirty = true;
        self.tip.now = None;
        self.peek_at = None;
        if self.panel.is_some() {
            self.close()
        }
        let n = self.apps.list.len();
        let to = (((y - TOP + self.scroll) / CELL).max(0.0) as usize).min(n.max(1) - 1);
        if let Some(from) = self.apps.list.iter().position(|a| a.key == key) {
            self.apps.shift(from, to)
        }
    }
    /// What opens one more window of it.
    fn fresh(&self, key: &str) -> Option<PathBuf> {
        let a = self.apps.list.iter().find(|a| a.key == key)?;
        if !a.again.is_empty() {
            return Some(PathBuf::from(&a.again));
        }
        if let Some(p) = &a.pin {
            return Some(p.clone());
        }
        if a.id.contains('!') || a.id.contains("_crx_") {
            return Some(format!("shell:AppsFolder\\{}", a.id).into());
        }
        (!key.starts_with("pid")).then(|| key.into())
    }
    fn once_more(&mut self, key: &str) {
        if start::own(key) {
            return;
        }
        if let Some(p) = self.fresh(key) {
            apps::open(&p)
        }
    }
    /// Win+1 to 9.
    fn number(&mut self, i: usize, more: bool) {
        let Some(a) = self.apps.list.get(i) else {
            return;
        };
        let key = a.key.clone();
        if more {
            return self.once_more(&key);
        }
        let mut all = a.wins.clone();
        all.sort_by_key(|h| h.0 as isize);
        if let (Some(i), true) = (all.iter().position(|h| *h == self.front), all.len() > 1) {
            return apps::front(all[(i + 1) % all.len()]);
        }
        let _ = self.act(Act::App(key), None);
    }
    /// The right mouse button on the strip.
    pub fn strip_menu(&mut self, a: Act) -> Result<()> {
        self.close();
        if a == Act::Start {
            return self.sheet(Box::new(Menu::expert(40.0)));
        }
        if let Act::App(key) = a {
            let y = self.logo_y(&key);
            let Some(new) = self.fresh(&key) else {
                return Ok(());
            };
            let id = self
                .apps
                .list
                .iter()
                .find(|a| a.key == key)
                .map(|a| a.id.clone());
            let mut id = id.unwrap_or_default();
            if id.is_empty() {
                // Windows gives a program without a name of its own one made from its place.
                id = crate::jump::name_of(&key)
            }
            if let Some(m) = Menu::logo(&self.apps, &key, &id, new, y) {
                self.sheet(Box::new(m))?
            }
        }
        Ok(())
    }
    pub fn peek_menu(&mut self, h: isize, x: f32) -> Result<()> {
        let w = hwnd(h);
        let y = self.panel.as_ref().map_or(0.0, |p| p.r.y + p.r.h / 2.0);
        let top = self.panel.as_ref().map_or(0.0, |p| self.panel_y(p));
        let (big, small) = unsafe { (IsZoomed(w).as_bool(), IsIconic(w).as_bool()) };
        let m = Menu::window(apps::title(w), h, big, small, STRIP + x, y + top);
        self.sheet(Box::new(m))
    }
    /// How far down the screen a panel's window begins.
    fn panel_y(&self, p: &Panel) -> f32 {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(p.s.hwnd, &mut r) };
        (r.top - self.screen.top) as f32 / self.scale
    }
    fn called(&mut self, h: isize) {
        let front = unsafe { GetForegroundWindow() };
        let known = self.apps.list.iter().any(|a| a.wins.contains(&hwnd(h)));
        if front.0 as isize == h || !known || self.more.calls.contains_key(&h) {
            return;
        }
        self.more.calls.insert(h, Instant::now());
        self.dirty = true;
        // The strip comes out for a moment, so that you see it.
        if self.open && !self.full && !self.shown {
            self.stay = true;
            self.hide_at = ms(4000);
            self.follow()
        }
    }
    /// You carry a file from another program and hold it over a logo.
    pub fn file_over(&mut self, (x, y): (i32, i32)) {
        let x = (x - self.screen.left) as f32 / self.scale;
        let y = (y - self.screen.top) as f32 / self.scale;
        if !(0.0..STRIP).contains(&x) || !(0.0..self.h).contains(&y) {
            if self.more.over.take().is_some() {
                self.dirty = true;
                self.hide_at = ms(280)
            }
            return;
        }
        if !self.shown && x < 2.0 && !self.full {
            self.stay = true;
            self.follow()
        }
        let key = match ui::hit(self.strip.hwnd.0 as isize, x, y).map(|i| i.act) {
            Some(Act::App(k)) if self.shown => k,
            _ => String::new(),
        };
        match &self.more.over {
            Some((k, t)) if *k == key => {
                if !key.is_empty() && t.elapsed().as_millis() > 600 {
                    let a = self.apps.list.iter().find(|a| a.key == key);
                    let w = a.and_then(|a| a.wins.first()).copied();
                    self.more.over = Some((String::new(), Instant::now()));
                    if let Some(w) = w.filter(|w| *w != self.front) {
                        apps::front(w)
                    }
                }
            }
            _ => {
                self.more.over = Some((key, Instant::now()));
                self.dirty = true
            }
        }
    }
    pub fn lit(&self) -> Option<&String> {
        self.more.over.as_ref().map(|o| &o.0)
    }

    // ---- The big look
    /// The mouse came to a window's small picture, or left it.
    pub fn may_look(&mut self, h: Option<isize>) {
        if self.more.big.is_some() {
            // Once it is open, the next one comes at once.
            self.more.big_at = h.map(|h| (Instant::now() + Duration::from_millis(60), h));
            if h.is_none() {
                self.more.big = None
            }
        } else {
            self.more.big_at = h.map(|h| (Instant::now() + Duration::from_millis(700), h))
        }
    }
    fn look_big(&mut self, h: isize) -> Result<()> {
        if !matches!(
            &self.panel,
            Some(Panel {
                what: What::Peek { .. },
                closing: None,
                ..
            })
        ) {
            return Ok(());
        }
        let w = hwnd(h);
        let r = apps::stands(w);
        let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let on = self
            .monitors
            .iter()
            .find(|(m, _)| cx >= m.left && cx < m.right && cy >= m.top && cy < m.bottom);
        let (screen, dpi) = *on.unwrap_or(&self.monitors[0]);
        if self.more.big.as_ref().is_some_and(|b| b.h == h) {
            return Ok(());
        }
        let s = Surface::new(
            &self.g,
            w!("QuantaBig"),
            Some(ui::proc),
            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("Quanta"),
            screen,
            dpi as f32 / 96.0,
        )?;
        ui::never_focus(s.hwnd);
        let thumb = unsafe { DwmRegisterThumbnail(s.hwnd, w) }.unwrap_or(0);
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
            rcDestination: RECT {
                left: r.left - screen.left,
                top: r.top - screen.top,
                right: r.right - screen.left,
                bottom: r.bottom - screen.top,
            },
            fVisible: TRUE,
            ..Default::default()
        };
        let _ = unsafe { DwmUpdateThumbnailProperties(thumb, &p) };
        s.draw(false, |g| {
            g.fill(Rect::new(0.0, 0.0, 9999.0, 9999.0), (0x050607, 0.86))
        })?;
        s.show(screen.left, screen.top);
        // The strip and the small pictures stay above the dark.
        for h in [Some(self.strip.hwnd), self.panel.as_ref().map(|p| p.s.hwnd)]
            .into_iter()
            .flatten()
        {
            let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, f) };
        }
        self.more.big = Some(Big { s, h, thumb });
        Ok(())
    }
    // ---- Volume and brightness
    fn loud(&mut self, k: usize) -> Result<()> {
        self.out = Sound::output().or(self.out.take());
        let Some(o) = &self.out else { return Ok(()) };
        if k == MUTE {
            o.mute(!o.muted())
        } else {
            let v = o.level() as i32 + if k == LOUD { 2 } else { -2 };
            o.set_level(v.clamp(0, 100) as u8);
            if k == LOUD && o.muted() {
                o.mute(false)
            }
        }
        self.listen();
        // The slider moves in quick settings, so no second sign.
        if self.with_quick(|_, _| ()).is_some() {
            return Ok(());
        }
        self.sign(false, self.vol.unwrap_or(0))
    }
    fn sign(&mut self, bright: bool, v: u8) -> Result<()> {
        if self.full {
            return Ok(());
        }
        let (now, k) = (Instant::now(), self.scale);
        if self.more.sign.is_none() {
            let x = if self.shown { STRIP + 6.0 } else { 10.0 };
            let y = (self.h - 330.0).max(10.0);
            let px = |v: f32| (v * k) as i32;
            let at = RECT {
                left: self.screen.left + px(x),
                top: self.screen.top + px(y),
                right: self.screen.left + px(x + 92.0),
                bottom: self.screen.top + px(y + 250.0),
            };
            let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE;
            let s = Surface::new(
                &self.g,
                w!("QuantaSign"),
                Some(ui::proc),
                ex,
                w!("Quanta"),
                at,
                k,
            )?;
            ui::never_focus(s.hwnd);
            self.more.sign = Some(Sign {
                s,
                bright,
                v,
                began: now,
                gone: now,
                dirty: true,
            })
        }
        let s = self.more.sign.as_mut().unwrap();
        s.gone = now + Duration::from_millis(1700);
        s.dirty = true;
        (s.bright, s.v) = (bright, v);
        Ok(())
    }
    fn draw_sign(&mut self) -> Result<()> {
        let Some(s) = &mut self.more.sign else {
            return Ok(());
        };
        let t = s.began.elapsed().as_millis();
        if !s.dirty && t > 200 {
            return Ok(());
        }
        let first = t < 20 || s.dirty;
        s.dirty = false;
        let a = if self.still {
            1.0
        } else {
            ease([0.05, 0.7, 0.1, 1.0], t as f32 / 130.0)
        };
        let (v, bright) = (s.v, s.bright);
        s.s.draw(false, |g| {
            g.fade(a, || {
                let r = Rect::new(14.0 - 8.0 * (1.0 - a), 14.0, 52.0, 214.0);
                g.panel(r, 18.0, sky::light());
                let x = r.x + 26.0;
                g.text(
                    &v.to_string(),
                    Rect::new(r.x, r.y + 12.0, r.w, 20.0),
                    14.0,
                    500,
                    Align::Center,
                    (INK, 1.0),
                );
                let b = Rect::new(x - 3.0, r.y + 42.0, 6.0, 122.0);
                g.pill(b, 3.0, (WHITE, 0.16));
                let h = b.h * v as f32 / 100.0;
                g.pill(Rect::new(b.x, b.y + b.h - h, b.w, h), 3.0, (INK, 1.0));
                if v > 0 {
                    g.dot(x, b.y + b.h - h + 3.0, 5.0, (GREEN, 1.0))
                }
                let icon = if bright { quick::SUN } else { horn(v) };
                g.icon(icon, x, r.y + r.h - 24.0, 21.0, 1.5, (INK, 1.0), false)
            })
        })?;
        if first {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(s.s.hwnd, &mut r) };
            s.s.show(r.left, r.top)
        }
        Ok(())
    }

    // ---- The smaller panels
    pub fn with_sheet<T>(&mut self, f: impl FnOnce(&mut dyn Sheet) -> T) -> Option<T> {
        match &mut self.panel {
            Some(Panel {
                what: What::Sheet(s),
                closing: None,
                ..
            }) => Some(f(&mut **s)),
            _ => None,
        }
    }
    pub fn sheet(&mut self, s: Box<dyn Sheet>) -> Result<()> {
        let r = s.place(self.w, self.h);
        let (from, focus) = (s.from(&r), s.first());
        let name = HSTRING::from(s.name());
        self.window(What::Sheet(s), r, from, PCWSTR(name.as_ptr()), true)?;
        if let Some(p) = &mut self.panel {
            p.focus = focus
        }
        self.panel_dirty = true;
        Ok(())
    }
    /// It needs more or less room than before.
    pub fn fit_sheet(&mut self) -> Result<()> {
        let (w, h) = (self.w, self.h);
        let Some(new) = self.with_sheet(|s| s.place(w, h)) else {
            return Ok(());
        };
        let p = self.panel.as_ref().unwrap();
        if (p.r.w - new.w).abs() < 0.5 && (p.r.h - new.h).abs() < 0.5 {
            return Ok(());
        }
        let Some(Panel {
            what: What::Sheet(s),
            focus,
            keys,
            ..
        }) = self.panel.take_if(|_| true)
        else {
            return Ok(());
        };
        self.sheet(s)?;
        if let Some(p) = &mut self.panel {
            p.focus = focus;
            p.keys = keys;
            p.began -= Duration::from_secs(1)
        }
        Ok(())
    }
    pub fn run_sheet(&mut self, all: Vec<Want>) -> Result<bool> {
        self.panel_dirty = true;
        for w in all {
            match w {
                Want::Close => {
                    self.close();
                    self.give_back()
                }
                Want::Gone => self.close(),
                Want::Type(t) => {
                    self.close();
                    self.give_back();
                    self.more.words = Some((t, Instant::now()))
                }
                Want::Key(k) => self.hot(k)?,
                Want::Power => {
                    self.act(Act::Start, None)?;
                    self.act(Act::Power, None)?;
                }
                Want::Ask => self.ask_screens()?,
                Want::Cast => sys::press(&[VK_LWIN, VK_K]),
                Want::Open(p) => {
                    self.close();
                    apps::open(&p)
                }
                Want::Run(file, args, place) => {
                    self.close();
                    apps::run(&file, &args, &place)
                }
                Want::Mail(a) => self.mail.ask(a),
                Want::Scene(n) => {
                    self.set.scene = n;
                    self.set.save();
                    self.scenes()
                }
                Want::Moves(follow, rest) => {
                    (self.set.follow, self.set.rest) = (follow, rest);
                    self.set.save();
                    self.scenes()
                }
                Want::Focus(a) => {
                    if let Some(p) = &mut self.panel {
                        p.focus = Some(a)
                    }
                }
                Want::Strip { key, name, open } => {
                    self.close();
                    let y = self.logo_y(&key);
                    if self.apps.switch(&self.g, &key, &name, &open).is_err() {
                        self.say("This could not be saved. Is the disk full?".into(), y)
                    }
                    self.dirty = true;
                    self.give_back()
                }
                Want::Shut(v) => v.into_iter().for_each(|h| apps::close(hwnd(h))),
                Want::Kill(v) => {
                    let mut all: Vec<u32> = v.iter().map(|h| apps::owner(hwnd(*h))).collect();
                    all.sort();
                    all.dedup();
                    all.into_iter().filter(|p| *p != 0).for_each(apps::end)
                }
                Want::Window(h, what) => unsafe {
                    let w = hwnd(h);
                    let _ = PostMessageW(Some(w), WM_SYSCOMMAND, WPARAM(what as usize), LPARAM(0));
                    if matches!(what, SC_RESTORE | SC_MAXIMIZE) {
                        self.front = w
                    }
                },
            }
        }
        self.fit_sheet()?;
        Ok(true)
    }
}
impl Drop for Big {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.thumb) };
        ui::forget(self.s.hwnd)
    }
}
