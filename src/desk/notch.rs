//! The desktop, fifth part: the notch at the top. It shows the pill, opens the tools, and does what you tell Quanta.
use super::*;
use crate::{
    files,
    hear::{self, Ears, Heard},
    keys::{HUSH, SHOT, TALK},
    notch::{self as look, Dl, Glide, Press, Runs},
    get::What as Download,
    load::Load,
    shot, snap, spaces,
    assist::{self, Frame, Is, Job, Thing, Assist},
};
use windows::Win32::UI::Shell::*;

/// The window is as big as the notch ever gets. Only the part you see is there for the mouse.
const ROOM: (f32, f32) = (480.0 + 2.0 * EDGE, 340.0);
/// Q for less than this long means: I want to type.
const TAP: Duration = Duration::from_millis(300);

/// What Quanta may only do after you said yes.
#[derive(Debug, PartialEq)]
enum Sure {
    Files(Vec<String>),
    /// The name, and each program with its birth: Windows uses numbers again.
    End(String, Vec<(u32, u64)>),
    Power(assist::Power),
}
pub struct Notch {
    s: Surface,
    size: Glide,
    flow: Flow,
    /// Its window is on the screen.
    there: bool,
    cut: RECT,
    /// Where the pill stands on the screen, and whether a window lies there.
    pub place: RECT,
    covered: bool,
    pub runs: Runs,
    ends: Option<Instant>,
    dirty: bool,
    wake: Option<Instant>,
    /// Since when it shows the pill, or Quanta.
    began: Instant,
    /// Films and screen sharing do not see it.
    hidden: bool,
    assist: Option<Assist>,
    ears: Option<Ears>,
    /// Since when you hold Win+Q, and whether you were typing then.
    talk: Option<(Instant, bool)>,
    glm: Option<Receiver<(assist::Reply, [u64; 2])>>,
    /// What you said last. After you put in your key, it goes to GLM.
    asked: String,
    /// What you asked before, for the arrow keys, and which one you are at.
    past: Option<Vec<String>>,
    back: usize,
    sure: Option<Sure>,
    /// This has to wait: until then, and until you let go of the Windows key.
    later: Option<(Job, Instant)>,
    /// "Downloaded" stands in the pill until then.
    landed: Option<Instant>,
    /// When the pill got its last speed.
    sped: Instant,
}
impl Notch {
    pub fn new(g: &Rc<Gfx>, screen: &RECT, k: f32) -> Result<Notch> {
        let mid = (screen.left + screen.right) / 2;
        let px = |v: f32| (v * k).round() as i32;
        let at = |w: f32, h: f32| RECT {
            left: mid - px(w / 2.0),
            top: screen.top,
            right: mid + px(w / 2.0),
            bottom: screen.top + px(h),
        };
        let r = at(ROOM.0, ROOM.1);
        let s = Surface::new(g, w!("QuantaNotch"), Some(ui::proc), WS_EX_TOPMOST, w!("Quanta notch"), r, k)?;
        ui::never_focus(s.hwnd);
        crate::bar::open_door(s.hwnd);
        Ok(Notch {
            s,
            size: Glide::at((look::LEAST, 0.0)),
            flow: Flow::new(false),
            there: false,
            cut: RECT::default(),
            place: at(look::LEAST + 40.0, look::PILL),
            covered: true,
            runs: Runs::default(),
            ends: None,
            dirty: true,
            wake: None,
            began: Instant::now(),
            hidden: false,
            assist: None,
            ears: None,
            talk: None,
            glm: None,
            asked: String::new(),
            past: None,
            back: 0,
            sure: None,
            later: None,
            landed: None,
            sped: Instant::now(),
        })
    }
    fn id(&self) -> isize {
        self.s.hwnd.0 as isize
    }
    /// Quanta is there.
    pub fn speaks(&self) -> bool {
        self.assist.is_some()
    }
    /// Quanta needs the keyboard.
    pub fn holds(&self) -> bool {
        self.assist.as_ref().is_some_and(Assist::holds)
    }
    pub fn moving(&self) -> bool {
        self.size.moving() || self.dirty || self.began.elapsed().as_millis() < 170 || self.fresh()
    }
    fn fresh(&self) -> bool {
        self.assist.as_ref().is_some_and(|u| u.since.elapsed().as_millis() < 170)
    }
    /// A window lies where the pill stands.
    pub fn under(&mut self, on: bool) {
        self.dirty |= self.covered != on;
        self.covered = on
    }
}
fn quiet() -> bool {
    std::env::var_os("QUANTA_QUIET").is_some()
}
fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}
fn short(t: &str, most: usize) -> String {
    let t = t.trim();
    if t.chars().count() <= most {
        return t.into();
    }
    format!("{}\u{2026}", t.chars().take(most).collect::<String>().trim_end())
}
fn first_big(t: &str) -> String {
    let mut c = t.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
/// The place of a folder you said, or None.
fn folder(name: &str) -> Option<(&'static str, GUID)> {
    let n = name.trim().trim_end_matches(" folder").trim_end_matches('s');
    Some(match n {
        "download" => ("Downloads", FOLDERID_Downloads),
        "document" => ("Documents", FOLDERID_Documents),
        "desktop" => ("Desktop", FOLDERID_Desktop),
        "picture" | "photo" => ("Pictures", FOLDERID_Pictures),
        "video" => ("Videos", FOLDERID_Videos),
        "music" => ("Music", FOLDERID_Music),
        "screenshot" => ("Screenshots", FOLDERID_Screenshots),
        _ => return None,
    })
}
fn tool(name: &str) -> Option<&'static str> {
    Some(match name.trim().replace('_', " ").as_str() {
        "teleprompter" => start::OWN_PROMPTER,
        "clipboard" => start::OWN_CLIPS,
        "task manager" => start::OWN_TASKS,
        "converter" => start::OWN_CONVERTER,
        "download" | "downloads" => start::OWN_DOWNLOAD,
        "settings" => start::OWN_SETTINGS,
        "pointer" => start::OWN_POINTER,
        "voice" | "quanta voice" | "voice settings" => start::OWN_VOICE,
        _ => return None,
    })
}
/// The question before something you can't take back: the question, why, and the word on the button.
fn question(s: &Sure) -> (String, &'static str, &'static str) {
    use assist::Power::*;
    let lost = "Work you have not saved can be lost.";
    match s {
        Sure::Files(v) if v.len() == 1 => (
            format!("Delete {}?", short(&bits::file_name(&v[0]), 60)),
            "It goes to the Recycle Bin.",
            "Delete",
        ),
        Sure::Files(v) => (format!("Delete {} files?", v.len()), "They go to the Recycle Bin.", "Delete"),
        Sure::End(n, _) => (format!("End {n}?"), lost, "End it"),
        Sure::Power(Lock) => ("Lock the laptop?".into(), "Your programs stay open.", "Lock"),
        Sure::Power(Sleep) => ("Put the laptop to sleep?".into(), "Your programs stay open.", "Sleep"),
        Sure::Power(Restart) => ("Restart the laptop?".into(), lost, "Restart"),
        Sure::Power(Off) => ("Shut down the laptop?".into(), lost, "Shut down"),
    }
}
/// Why Quanta can't hear you, and what helps.
fn deaf(why: &str) -> (&'static str, &'static str) {
    match why {
        "muted" => ("Your microphone is off", "Turn it on in the strip, or tap Win Q to type."),
        "none" => ("There is no microphone", "Tap Win Q to type instead."),
        "deaf" => ("The microphone did not open", "Another program may hold it. Tap Win Q to type."),
        "engine" => ("My ears are missing", "They come with the free program Handy. Tap Win Q to type."),
        "model" => ("My speech model is missing", "Handy downloads it at its first start. Tap Win Q to type."),
        _ => ("I could not listen", "Try it again, or tap Win Q to type."),
    }
}
/// What came of a job.
enum Came {
    Done(String),
    /// It did not work: why, and what helps.
    Bad(String, String),
    /// You see it yourself, so Quanta goes.
    Seen,
}
fn done(t: impl Into<String>) -> Result<Came> {
    Ok(Came::Done(t.into()))
}
fn bad(t: impl Into<String>, note: &str) -> Result<Came> {
    Ok(Came::Bad(t.into(), note.into()))
}

impl Desk {
    // ---- What it shows
    /// What runs now. Called before anything is drawn.
    pub fn look_runs(&mut self) {
        let focus = self.mail.look().focus;
        self.notch.ends = focus.map(|f| f.0);
        let own = self.more.load.borrow().as_ref().and_then(Load::row);
        let browser = self.drawer.fast;
        let mut load = match own.and_then(|o| o.pill) {
            Some(Dl::Fast(fast, part)) => Some(Dl::Fast(fast + browser, part)),
            _ if browser > 0 => Some(Dl::Fast(browser, None)),
            d => d,
        };
        if load.is_none() && self.notch.landed.is_some_and(|t| t > Instant::now()) {
            load = Some(Dl::Done)
        }
        // A new speed is drawn once a second at most.
        let was = self.notch.runs.load;
        let same = was.map(|d| std::mem::discriminant(&d)) == load.map(|d| std::mem::discriminant(&d));
        if same && self.notch.sped.elapsed() < Duration::from_millis(900) {
            load = was
        } else if load != was {
            self.notch.sped = Instant::now()
        }
        let runs = Runs {
            focus: focus.and_then(|f| Some((look::left(f.0)?, f.1.as_secs() / 60))),
            film: self.more.film.as_ref().map(|f| f.now()),
            sound: self.set.sound,
            mic: self.set.mic,
            load,
        };
        if runs != self.notch.runs {
            self.notch.runs = runs;
            self.notch.dirty = true;
            self.panel_dirty |= self.has_bar()
        }
    }
    /// A download is done: the pill says so for a moment.
    pub fn notch_tick(&mut self) {
        self.notch.landed = Some(Instant::now() + Duration::from_secs(4))
    }
    /// The pill is there, apart from what stands in its place.
    fn has_pill(&self) -> bool {
        let hung = self.prompter.as_ref().is_some_and(|p| p.at.1);
        !self.full && !hung && (self.notch.runs.any() || !self.notch.covered)
    }
    pub fn pill_size(&self) -> (f32, f32) {
        if self.has_pill() {
            look::pill_size(&self.g, &self.notch.runs)
        } else {
            (look::LEAST, 0.0)
        }
    }
    pub fn notch_next(&self) -> Option<Instant> {
        let n = &self.notch;
        let film = self.more.film.as_ref().and_then(|f| f.turns());
        let runs = [n.runs.focus.and(n.ends).map(look::turns), film].into_iter().flatten().min();
        let later = n.later.as_ref().map(|l| l.1.max(Instant::now() + Duration::from_millis(20)));
        let until = n.assist.as_ref().and_then(|u| u.until);
        let runs = runs.filter(|_| n.there || self.has_bar());
        let landed = n.landed.filter(|t| *t > Instant::now());
        [n.wake.filter(|_| n.there), later, until, runs, landed].into_iter().flatten().min()
    }
    pub fn draw_notch(&mut self) -> Result<()> {
        let (bar, pill, still, full) = (self.has_bar(), self.pill_size(), self.still, self.full);
        let seen = self.has_pill() && !bar;
        // The bar on its way back into the pill lies above it.
        let above = match &self.panel {
            Some(Panel { what: What::Clips(_), s, .. }) => Some(s.hwnd),
            _ => None,
        };
        let n = &mut self.notch;
        let speaks = n.speaks() && !full;
        if let Some(f) = &mut self.more.film {
            f.quiet(!full && (seen || bar || speaks))
        }
        if bar || full {
            if std::mem::take(&mut n.there) {
                n.s.hide()
            }
            n.size = Glide::at(if full { (look::LEAST, 0.0) } else { pill });
            n.dirty = false;
            return Ok(());
        }
        let to = match &n.assist {
            Some(u) => {
                let (w, h) = u.size(&self.g);
                (w, h.min(ROOM.1 - EDGE))
            }
            None => pill,
        };
        if !n.there && to.1 == 0.0 {
            n.size = Glide::at(to);
            n.dirty = false;
            return Ok(());
        }
        n.size.to(to, if still { 0.0 } else { look::GROW });
        let now = Instant::now();
        if to.1 == 0.0 && !n.size.moving() {
            n.there = false;
            n.dirty = false;
            n.s.hide();
            ui::show(n.s.hwnd, View { name: "Quanta".into(), scale: n.s.scale, ..Default::default() });
            return Ok(());
        }
        if n.there && !n.moving() && !n.wake.is_some_and(|t| t <= now) {
            return Ok(());
        }
        let hide = (speaks || n.runs.film.is_some()) && std::env::var_os("QUANTA_SEEN").is_none();
        if hide != n.hidden {
            n.hidden = hide;
            let how = if hide { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
            let _ = unsafe { SetWindowDisplayAffinity(n.s.hwnd, how) };
        }
        let (w, h) = n.size.now();
        let id = n.id();
        let mine = |x: &Option<(isize, Act)>| x.as_ref().filter(|x| x.0 == id).map(|x| x.1.clone());
        let (hover, down) = (mine(&self.hover), mine(&self.down));
        let mid = n.s.size().0 / 2.0;
        let whole = Rect::new(mid - to.0 / 2.0, 0.0, to.0, to.1);
        let mut items = vec![];
        let (flow, u, runs, began) = (&mut n.flow, &n.assist, &n.runs, n.began);
        flow.still = still;
        flow.moving = false;
        n.s.draw(false, |g| {
            look::body(g, Rect::new(mid - w / 2.0, 0.0, w, h), || {
                let mut page = Page { g, flow, hover, down, items: vec![], clip: None };
                g.fade(look::fades(began, still), || match u {
                    Some(u) => u.paint(&mut page, whole),
                    None => {
                        page.item(look::OPEN, whole, "Quanta tools", Kind::Button);
                        look::pill(g, runs, whole)
                    }
                });
                items = page.items
            })
        })?;
        n.dirty = n.flow.moving;
        n.wake = n.assist.as_ref().and_then(|u| u.wake());
        // Its shadow only counts while it is big: around the pill the windows below keep the mouse.
        let most = n.size.most();
        let edge = if n.speaks() || most.1 > look::PILL { EDGE } else { 0.0 };
        let px = |v: f32| (v * n.s.scale).round() as i32;
        let cut = RECT {
            left: px(mid - most.0 / 2.0 - edge),
            top: 0,
            right: px(mid + most.0 / 2.0 + edge),
            bottom: px(most.1 + edge),
        };
        if cut != n.cut {
            n.cut = cut;
            unsafe { SetWindowRgn(n.s.hwnd, Some(CreateRectRgnIndirect(&cut)), false) };
        }
        let u = n.assist.as_ref();
        ui::show(
            n.s.hwnd,
            View {
                name: u.map_or("Quanta".into(), |u| format!("Quanta. {} {}", u.main, u.note)),
                items,
                scale: n.s.scale,
                focus: u.filter(|u| u.holds()).map(|u| if u.types() { assist::FIELD } else { u.sel.clone() }),
            },
        );
        if !std::mem::replace(&mut n.there, true) {
            let f = SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let mut r = n.place;
            r.left = (r.left + r.right) / 2 - px(ROOM.0 / 2.0);
            let _ = unsafe { SetWindowPos(n.s.hwnd, above.or(Some(HWND_TOPMOST)), r.left, r.top, 0, 0, f) };
        }
        Ok(())
    }

    // ---- What happens
    /// Gives the event back when it was meant for something else.
    pub fn on_notch(&mut self, e: Ev) -> Result<Option<Ev>> {
        let (id, front) = (self.notch.id(), unsafe { GetForegroundWindow() }.0 as isize);
        let types = front == id && self.notch.holds();
        match e {
            Ev::Hot(TALK) => self.talk()?,
            Ev::Hot(HUSH) => self.hush()?,
            Ev::Hot(keys::TUNED) => self.tuned(),
            Ev::Near(on) => self.near(on, look::Tab::Files)?,
            Ev::NearLink => self.near(true, look::Tab::Loads)?,
            // A link, or a torrent file, goes into the link field. It starts only when you say so.
            Ev::Laid(f) if f.len() == 1 && Download::typed(&f[0]).is_some() => {
                self.near(true, look::Tab::Loads)?;
                self.with_bar(|b, _, _, _| {
                    b.put_link(&f[0]);
                    b.hangs(false)
                });
                self.look_drawer();
                self.panel_dirty = true
            }
            Ev::Laid(f) => {
                let left = self.drawer.add(f);
                self.with_bar(|b, _, _, _| b.hangs(false));
                self.look_drawer();
                self.panel_dirty = true;
                if left > 0 {
                    let t = format!("The shelf is full. {} found no room.", count(left, "file"));
                    self.own_card("Files", t, "Take something off it first.".into(), String::new())?
                }
            }
            Ev::News => {
                self.notch_news()?;
                return Ok(Some(e));
            }
            Ev::Move(h, x, y) if h == id => {
                self.at = h;
                let hit = ui::hit(h, x, y).map(|i| (h, i.act));
                if hit != self.hover {
                    self.hover = hit;
                    self.notch.dirty = true
                }
                if !self.notch.speaks() && self.panel.is_none() && self.drop_at.is_none() {
                    self.drop_at = ms(120)
                }
            }
            Ev::Leave(h) if h == id => {
                self.hover = None;
                self.drop_at = None;
                self.notch.dirty = true
            }
            Ev::Down(h, x, y) if h == id => {
                if !self.notch.speaks() {
                    self.close();
                    self.drop_at = ms(0);
                    return Ok(None);
                }
                let hit = ui::hit(h, x, y);
                if let (Some(Item { act: assist::FIELD, r, .. }), Some(u)) = (&hit, &mut self.notch.assist) {
                    let r = u.inside(*r);
                    if u.is == Is::Type {
                        u.text.press(&self.g, r, 14.5, 400, x)
                    }
                }
                self.down = hit.map(|i| (h, i.act));
                self.notch.dirty = true
            }
            Ev::Up(h, x, y, right) if h == id => {
                let (down, hit) = (self.down.take(), ui::hit(h, x, y).map(|i| (h, i.act)));
                self.notch.dirty = true;
                if let Some((_, a)) = hit.filter(|h| !right && Some(h) == down.as_ref()) {
                    self.assist_act(&a)?
                }
            }
            Ev::Use(a) if matches!(a, Act::Do(assist::ASSIST, _)) => self.assist_act(&a)?,
            Ev::Char(c) if types => {
                if let Some(u) = self.notch.assist.as_mut().filter(|u| u.types()) {
                    u.text.put(&c.to_string());
                    if u.is == Is::Key {
                        u.note.clear()
                    }
                }
                self.notch.dirty = true
            }
            Ev::Key(k, extra) if types => self.assist_key(k, extra)?,
            Ev::Escape if types => self.assist_no()?,
            Ev::Shut(h) if h == id => self.hang_up(),
            Ev::Lost(h) if h == id => {
                // You went on with something else, so nothing risky happens.
                if front != id && self.notch.holds() {
                    self.hang_up()
                }
            }
            e => return Ok(Some(e)),
        }
        Ok(None)
    }
    pub fn notch_time(&mut self) -> Result<()> {
        self.remind()?;
        let now = Instant::now();
        if self.notch.assist.as_ref().and_then(|u| u.until).is_some_and(|t| t <= now) {
            if self.notch.ears.take().is_some() | self.notch.glm.take().is_some() {
                self.trouble("That took too long", "Try it once more.")?
            } else {
                self.hang_up()
            }
        }
        if self.notch.later.as_ref().is_some_and(|l| l.1 <= now) && !keys::held() {
            let (j, _) = self.notch.later.take().unwrap();
            self.carry_on(j)?
        }
        Ok(())
    }
    /// A press on one of the tools. False: it was something else.
    pub fn tools(&mut self, a: &Act) -> Result<bool> {
        if crate::record::Film::knows(a) {
            if let Some(f) = &mut self.more.film {
                f.act(a)
            }
            self.panel_dirty = true;
            return Ok(true);
        }
        let Some(p) = look::meaning(a) else {
            return Ok(false);
        };
        self.panel_dirty = true;
        self.with_bar(|b, _, _, _| b.sel = Some(a.clone()));
        match p {
            Press::Open => self.show_bar(false)?,
            Press::Talk => {
                self.close();
                self.open_box(Is::Type)?
            }
            Press::Tab(t) => {
                self.with_bar(|b, c, _, _| b.turn(t, c));
                self.look_drawer()
            }
            Press::Focus(n) => self.mail.ask(crate::notify::Ask::Focus(n)),
            Press::Sound => {
                self.set.sound = !self.set.sound;
                self.set.save();
            }
            Press::Mic => {
                self.set.mic = !self.set.mic;
                self.set.save();
            }
            Press::What(n) => {
                self.with_bar(|b, _, _, _| b.what = n);
            }
            Press::File(i) => {
                if let Some(f) = self.drawer.files.get(i).cloned() {
                    self.close();
                    apps::open(Path::new(&f))
                }
            }
            Press::Off(i) => self.drawer.off(i),
            Press::Empty => self.drawer.empty(),
            Press::Load(i) => {
                if let Some(l) = self.drawer.loads.get(i).cloned() {
                    self.close();
                    apps::open(Path::new(&l.path))
                }
            }
            Press::Clear => self.drawer.clear(),
            Press::Place => {
                if let Some(d) = shot::folder(&FOLDERID_Downloads) {
                    self.close();
                    apps::open(&d)
                }
            }
            Press::Stop => self.load_stop()?,
            Press::Pause => self.load_pause()?,
            Press::Link => {}
            Press::LinkGo => {
                let t = self.with_bar(|b, _, _, _| b.link.s.clone()).unwrap_or_default();
                if t.trim().is_empty() {
                    return Ok(true);
                }
                match Download::typed(&t) {
                    Some(what) => {
                        self.close();
                        self.give_back_mine();
                        self.load(what)?
                    }
                    None => {
                        self.with_bar(|b, _, _, _| b.link_line = "That is not a link to download.");
                    }
                }
            }
            Press::Hush(0) => self.mute_out(),
            Press::Hush(i) => {
                if let Some(v) = self.sys.voices.get_mut(i - 1) {
                    // Silent because its slider is all the way down: a mute would change nothing.
                    if v.v == 0 {
                        v.v = 30;
                        self.helper.ask(Ask::Loud(v.file.clone(), 30));
                        v.mute = true
                    }
                    v.mute = !v.mute;
                    self.helper.ask(Ask::Hush(v.file.clone(), v.mute))
                }
            }
            Press::Done(i) => self.dues.done(i),
            Press::Field => {}
            Press::Add => {
                let t = self.with_bar(|b, _, _, _| b.due.s.trim().to_string()).unwrap_or_default();
                if t.is_empty() {
                    return Ok(true);
                }
                let t = crate::remind::wish(&t).unwrap_or(&t);
                let bad = match crate::remind::split(t, &crate::remind::Now::new()) {
                    Some(d) => self.dues.add(d).err().unwrap_or(""),
                    None => "Add a time, like \"at 17:30\"",
                };
                self.with_bar(|b, _, _, _| {
                    b.sel = Some(look::FIELD);
                    b.bad = bad;
                    if bad.is_empty() {
                        b.due = bits::Text::empty(200)
                    }
                });
            }
            Press::Film => {
                let what = self.with_bar(|b, _, _, _| b.what).unwrap_or(0);
                if self.more.film.is_some() {
                    return Ok(true);
                }
                // Gone at once, so that it is not in the picture.
                self.close();
                self.give_back_mine();
                self.drop_panel();
                self.clear_screen();
                self.follow();
                if what == 2 {
                    self.film(&self.screen.clone(), &more::named("Recording"))?
                } else {
                    self.choose_film()?
                }
            }
        }
        Ok(true)
    }
    // ---- The tools
    /// The tab you see is asked again: at once, and then every second or two.
    pub fn look_drawer(&mut self) {
        let to = self.strip.hwnd.0 as isize;
        match self.with_bar(|b, _, _, _| b.page) {
            Some(look::Tab::Files | look::Tab::Loads) => self.drawer.look(to, ui::NEWS),
            Some(look::Tab::Loud) if self.down.is_none() => self.helper.ask(Ask::Look(true)),
            _ => {}
        }
    }
    /// Files hang over the notch: it opens with the shelf.
    fn near(&mut self, on: bool, tab: look::Tab) -> Result<()> {
        if on && !self.has_bar() && !self.notch.speaks() {
            self.drop_at = None;
            self.show_bar(true)?
        }
        self.with_bar(|b, c, _, _| {
            if on {
                b.turn(tab, c)
            }
            b.hangs(on)
        });
        self.panel_dirty = true;
        Ok(())
    }
    /// A file from the shelf goes into another program. It stays on the shelf.
    pub fn carry_file(&mut self, i: usize) -> Result<()> {
        self.down = None;
        let Some(f) = self.drawer.files.get(i).filter(|f| !self.drawer.gone.contains(*f)).cloned() else {
            return Ok(());
        };
        let (Some(data), Some(p)) = (crate::clips::carry_files(std::slice::from_ref(&f)), &self.panel) else {
            return Ok(());
        };
        let _ = unsafe { ReleaseCapture() };
        // Not hidden: then the keyboard would go to another window.
        unsafe { SetWindowRgn(p.s.hwnd, Some(CreateRectRgn(0, 0, 0, 0)), false) };
        let k = self.scale;
        let size = |v: f32| (v * k) as i32;
        let at = RECT { left: 0, top: 0, right: size(190.0), bottom: size(64.0) };
        let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let s = Surface::new(&self.g, w!("QuantaTip"), Some(ui::proc), ex, w!("Quanta"), at, k)?;
        let name = bits::file_name(&f);
        s.draw(false, |g| {
            let r = Rect::new(8.0, 6.0, 174.0, 48.0);
            g.raised(r, 12.0, sky::light(), 0.4);
            self.shelf.draw(g, &f, &name, Rect::new(18.0, 17.0, 26.0, 26.0), 1.0);
            g.text(&name, Rect::new(54.0, 6.0, 120.0, 48.0), 13.0, 400, Align::Left, (INK, 1.0))
        })?;
        let (x, y) = mouse();
        let hold = (size(-10.0), size(-6.0));
        s.show(x - hold.0, y - hold.1);
        crate::bar::carry(&data, s.hwnd, hold, RECT::default());
        drop(s);
        self.give_back_mine();
        self.drop_panel();
        self.follow();
        Ok(())
    }
    /// A reminder whose time has come. It waits for a film, a game, and for what you ask just now.
    fn remind(&mut self) -> Result<()> {
        if self.notch.speaks() || self.full || self.has_bar() {
            return Ok(());
        }
        let Some(d) = self.dues.now().cloned() else {
            return Ok(());
        };
        let said = format!("Reminder, {}", crate::remind::say(d.at, crate::clips::now()));
        self.tell(Is::Due, &said, &short(&d.text, 120), "", "Done")?;
        if self.dues.rang.as_ref() != Some(&d) {
            let calm = self.mail.look().quiet == Some(true) || self.mail.look().focus.is_some();
            if !calm && !quiet() {
                sys::tone()
            }
            self.dues.rang = Some(d)
        }
        Ok(())
    }
    /// "Quanta voice" changed something.
    pub fn tuned(&mut self) {
        keys::LETTER.store(assist::Prefs::load().talk as u8, SeqCst);
        self.notch.past = None;
        // A key you copied must not stay among your clips.
        if let Some(k) = assist::key() {
            self.panel_dirty |= self.clips.drop_text(&k)
        }
    }
    pub fn show_tune(&mut self) {
        crate::tune::open()
    }

    /// The notch goes at once and comes back by itself. Windows takes it off the screen before the next picture.
    fn clear_screen(&mut self) {
        self.notch.size = Glide::at((look::LEAST, 0.0));
        self.notch.there = false;
        self.notch.s.hide();
        let _ = unsafe { DwmFlush() };
    }

    // ---- You talk to Quanta
    /// Win+Q goes down.
    fn talk(&mut self) -> Result<()> {
        if self.full || self.shoots() {
            return Ok(());
        }
        if self.has_bar() {
            self.close();
            self.give_back_mine()
        }
        self.drop_at = None;
        let was = self.notch.assist.as_ref().is_some_and(Assist::types);
        let n = &mut self.notch;
        n.talk = Some((Instant::now(), was));
        n.glm = None;
        n.later = None;
        n.ears = None;
        self.mic = Sound::microphone();
        self.listen();
        if self.mic_off == Some(true) && std::env::var_os("QUANTA_EARS").is_none() {
            return self.no_ears("muted");
        }
        if !hear::able() {
            return self.no_ears("engine");
        }
        self.notch.ears = Ears::start(self.strip.hwnd.0 as isize, ui::NEWS);
        if self.notch.ears.is_none() {
            return self.no_ears("hear");
        }
        let (said, note) = match &self.notch.sure {
            Some(s) => (question(s).0, "Say yes or no"),
            None => (String::new(), "Let go when you are done"),
        };
        self.tell(Is::Listen, &said, "Listening", note, "")
    }
    /// Q goes up again.
    fn hush(&mut self) -> Result<()> {
        let Some((t, typed)) = self.notch.talk.take() else {
            return Ok(());
        };
        if t.elapsed() < TAP {
            self.notch.ears = None;
            if typed {
                self.hang_up();
                return Ok(());
            }
            return self.open_box(Is::Type);
        }
        if let Some(e) = &mut self.notch.ears {
            e.stop();
            self.tell(Is::Think, "", "One moment", "", "")?;
            self.at_most(20)
        }
        Ok(())
    }
    /// Longer than this Quanta does not wait for an answer.
    fn at_most(&mut self, seconds: u64) {
        if let Some(u) = &mut self.notch.assist {
            u.until = Some(Instant::now() + Duration::from_secs(seconds))
        }
    }
    fn no_ears(&mut self, why: &str) -> Result<()> {
        self.notch.sure = None;
        let (a, b) = deaf(why);
        self.trouble(a, b)
    }
    fn trouble(&mut self, main: &str, note: &str) -> Result<()> {
        self.tell(Is::Trouble, "", main, note, "")
    }
    /// The notch shows this now. When it needs an answer, it takes the keyboard. Otherwise it gives it back.
    fn tell(&mut self, is: Is, said: &str, main: &str, note: &str, yes: &str) -> Result<()> {
        let n = &mut self.notch;
        if n.assist.is_none() {
            n.began = Instant::now()
        }
        let u = n.assist.get_or_insert_with(|| Assist::new(is));
        let key = format!("Win {}", keys::LETTER.load(SeqCst) as char);
        let note = &note.replace("Win Q", &key);
        u.said = short(said, 90);
        u.yes = yes.into();
        u.show(is, main, note);
        n.dirty = true;
        self.edge();
        if !self.notch.holds() {
            self.free_keys();
            return Ok(());
        }
        // It must be there before it can take the keyboard.
        self.draw_notch()?;
        let h = self.notch.s.hwnd;
        ui::may_focus(h);
        take_front(h);
        keys::PANEL.store(true, SeqCst);
        Ok(())
    }
    fn free_keys(&mut self) {
        let h = self.notch.s.hwnd;
        ui::may_focus(h);
        ui::never_focus(h);
        keys::PANEL.store(self.has_panel() || self.has_more(), SeqCst);
        if unsafe { GetForegroundWindow() } == h {
            self.give_back()
        }
    }
    /// Quanta goes, and the pill is there again.
    fn hang_up(&mut self) {
        let n = &mut self.notch;
        n.ears = None;
        n.glm = None;
        n.sure = None;
        n.later = None;
        n.asked.clear();
        if n.assist.take().is_some() {
            n.began = Instant::now();
            n.dirty = true;
            self.free_keys();
            self.edge()
        }
    }
    fn open_box(&mut self, is: Is) -> Result<()> {
        self.notch.sure = None;
        self.notch.back = 0;
        self.tell(is, "", "", "", "")?;
        if let Some(u) = &mut self.notch.assist {
            u.text = bits::Text::empty(400);
        }
        crate::access::focused(self.notch.s.hwnd, &assist::FIELD);
        Ok(())
    }
    fn assist_key(&mut self, k: VIRTUAL_KEY, extra: bool) -> Result<()> {
        self.notch.dirty = true;
        let Some(u) = &mut self.notch.assist else {
            return Ok(());
        };
        if u.types() {
            if u.is == Is::Type && matches!(k, VK_UP | VK_DOWN) {
                let past = self.notch.past.get_or_insert_with(|| assist::past().into_iter().map(|p| p.1).collect());
                let back = &mut self.notch.back;
                *back = if k == VK_UP { (*back + 1).min(past.len()) } else { back.saturating_sub(1) };
                let t = past.len().checked_sub(*back).and_then(|i| past.get(i)).map_or("", |t| t);
                u.text = bits::Text::new(t, 400);
                return Ok(());
            }
            if k != VK_RETURN {
                // Your key can't be copied out of its box.
                if !(u.is == Is::Key && extra && matches!(k, VK_C | VK_X)) {
                    u.text.key(k, extra);
                }
                return Ok(());
            }
            let t = u.text.s.trim().to_string();
            return match u.is {
                _ if t.is_empty() => Ok(()),
                Is::Key => self.new_key(t),
                _ => self.wish(&t),
            };
        }
        match k {
            VK_TAB | VK_LEFT | VK_RIGHT if u.is == Is::Ask => {
                u.sel = if u.sel == assist::YES { assist::NO } else { assist::YES };
                let a = u.sel.clone();
                crate::access::focused(self.notch.s.hwnd, &a)
            }
            VK_RETURN | VK_SPACE => {
                let a = if u.is == Is::Ask { u.sel.clone() } else { assist::ADD };
                self.assist_act(&a)?
            }
            _ => {}
        }
        Ok(())
    }
    fn assist_act(&mut self, a: &Act) -> Result<()> {
        match *a {
            assist::NO => self.assist_no(),
            assist::YES => match self.notch.sure.take() {
                Some(s) => self.really(s),
                None => Ok(()),
            },
            assist::ADD if self.notch.speaks() => self.open_box(Is::Key),
            assist::LATER | assist::DONE => {
                if self.dues.now().is_some() {
                    if *a == assist::DONE { self.dues.done(0) } else { self.dues.later(0) }
                }
                self.hang_up();
                Ok(())
            }
            _ => Ok(()),
        }
    }
    /// Esc, or Cancel.
    fn assist_no(&mut self) -> Result<()> {
        if self.notch.sure.take().is_some() {
            return self.tell(Is::Done, "", "Cancelled", "", "");
        }
        self.hang_up();
        Ok(())
    }
    fn new_key(&mut self, k: String) -> Result<()> {
        if !assist::is_key(&k) || !assist::save_key(&k) {
            if let Some(u) = &mut self.notch.assist {
                u.note = if assist::is_key(&k) {
                    "It could not be saved. Is the disk full?"
                } else {
                    "This is not a whole key. Copy it again, then press Ctrl V here."
                }
                .into()
            }
            return Ok(());
        }
        // You copied it, so it is in the clipboard. There it must not stay.
        if self.clips.drop_text(&k) {
            self.panel_dirty = true
        }
        if bits::copied().is_some_and(|t| t.trim() == k) {
            crate::clips::empty()
        }
        let asked = std::mem::take(&mut self.notch.asked);
        if asked.is_empty() {
            return self.tell(Is::Done, "", "Your key is saved", "Quanta asks GLM now when it needs to.", "");
        }
        self.wish(&asked)
    }
    /// Your words, from the microphone.
    fn heard(&mut self, t: String) -> Result<()> {
        if t.trim().is_empty() {
            self.notch.sure = None;
            return self.trouble("I heard nothing", "Hold Win Q, talk, then let go.");
        }
        if let Some(s) = self.notch.sure.take() {
            match assist::sure(&t) {
                Some(true) => return self.really(s),
                Some(false) => return self.tell(Is::Done, &t, "Cancelled", "", ""),
                None => {}
            }
        }
        self.wish(&t)
    }
    /// What you want, spoken or typed.
    fn wish(&mut self, t: &str) -> Result<()> {
        self.notch.asked = t.into();
        let p = assist::Prefs::load();
        let past = self.notch.past.get_or_insert_with(|| assist::past().into_iter().map(|p| p.1).collect());
        if past.last().is_none_or(|l| l != t) {
            past.push(t.into())
        }
        if let Some(j) = assist::local(t, &p.name) {
            if j != Job::Key {
                assist::free();
                if p.history {
                    assist::remember(t, "")
                }
            }
            return self.begin(j);
        }
        if !p.glm {
            return self.trouble("I don't know that one", "GLM may help, but you switched it off in Quanta voice.");
        }
        if assist::month() >= p.limit as f64 {
            return self.trouble("This month's limit is reached", "You can raise it in Quanta voice. Simple commands still work.");
        }
        let Some(k) = assist::key() else {
            let (main, note) = ("For this I need a key", "I ask GLM then. Simple commands work without.");
            return self.tell(Is::Trouble, t, main, note, "Add key");
        };
        self.notch.glm = Some(assist::ask(k, t.into(), p, self.strip.hwnd.0 as isize, ui::NEWS));
        self.tell(Is::Think, "Asking GLM", &short(t, 160), "", "")?;
        self.at_most(30);
        Ok(())
    }
    fn notch_news(&mut self) -> Result<()> {
        while let Some(h) = self.notch.ears.as_ref().and_then(|e| e.news.try_recv().ok()) {
            match h {
                Heard::Loud(v) => {
                    if let Some(u) = self.notch.assist.as_mut().filter(|u| u.is == Is::Listen) {
                        u.loud += (v as f32 / 100.0 - u.loud) * 0.5;
                        self.notch.dirty = true
                    }
                }
                Heard::Text(t) => {
                    self.notch.ears = None;
                    self.notch.talk = None;
                    self.heard(t)?
                }
                Heard::Bad(why) => {
                    self.notch.ears = None;
                    self.no_ears(&why)?
                }
            }
        }
        if let Some((r, n)) = self.notch.glm.as_ref().and_then(|g| g.try_recv().ok()) {
            self.notch.glm = None;
            if n != [0, 0] {
                assist::used(n)
            }
            if !matches!(r, assist::Reply::Bad(..)) && assist::Prefs::load().history {
                let said = if let assist::Reply::Say(t) = &r { t } else { "" };
                assist::remember(&self.notch.asked, said)
            }
            match r {
                assist::Reply::Do(j) => self.begin(j)?,
                assist::Reply::Say(t) => {
                    let said = self.notch.asked.clone();
                    self.tell(Is::Done, &said, &t, "", "")?
                }
                assist::Reply::Bad(a, b) => self.trouble(a, b)?,
            }
        }
        Ok(())
    }

    // ---- Quanta does it
    /// Asks first when it is something you can't take back.
    fn begin(&mut self, j: Job) -> Result<()> {
        let ask = match &j {
            Job::Delete => {
                let v = files::selected(self.front);
                if v.is_empty() {
                    return self.trouble("No file is selected", "Click one in File Explorer, then say it again.");
                }
                Sure::Files(v)
            }
            Job::End(name) => match self.ends(name) {
                Ok(s) => s,
                Err((a, b)) => return self.trouble(&a, b),
            },
            Job::Power(p) => Sure::Power(*p),
            _ => return self.soon(j),
        };
        let (main, note, yes) = question(&ask);
        self.notch.sure = Some(ask);
        let said = self.notch.asked.clone();
        self.tell(Is::Ask, &said, &main, note, yes)
    }
    /// The programs of an app that is open.
    fn ends(&self, name: &str) -> std::result::Result<Sure, (String, &'static str)> {
        let Some(a) = self.running(name) else {
            return Err((format!("{} is not open", first_big(name)), "The task manager shows what runs."));
        };
        let mut v: Vec<u32> = a.wins.iter().map(|h| apps::owner(*h)).collect();
        v.sort_unstable();
        v.dedup();
        v.retain(|p| *p != 0 && *p != std::process::id());
        let shell = v.iter().any(|p| apps::program(*p).to_lowercase().ends_with("\\explorer.exe"));
        if shell || v.is_empty() {
            return Err((format!("{} belongs to Windows", a.name), "Say \"close\" to close its windows."));
        }
        Ok(Sure::End(a.name.clone(), v.into_iter().map(|p| (p, crate::watch::began(p))).collect()))
    }
    fn running(&self, name: &str) -> Option<&apps::App> {
        let open: Vec<_> = self.apps.list.iter().filter(|a| !a.wins.is_empty()).collect();
        let low: Vec<String> = open.iter().map(|a| a.name.to_lowercase()).collect();
        assist::best(name, low.iter().map(String::as_str)).map(|i| open[i])
    }
    /// You said yes.
    fn really(&mut self, s: Sure) -> Result<()> {
        if quiet() {
            let t = format!("Test, nothing happens: {}", question(&s).0);
            return self.tell(Is::Done, "", &t, "", "");
        }
        self.tell(Is::Think, "", "One moment", "", "")?;
        let c = match s {
            Sure::Files(v) => {
                let _ = files::recycle(&v, self.strip.hwnd);
                let stay = v.iter().filter(|f| Path::new(f).exists()).count();
                if stay > 0 {
                    bad(format!("{} could not be deleted", count(stay, "file")), "Is it open in another program?")?
                } else {
                    done(format!("{} in the Recycle Bin", count(v.len(), "file")))?
                }
            }
            Sure::End(name, v) => {
                for (p, born) in v {
                    if crate::watch::began(p) == born {
                        apps::end(p)
                    }
                }
                done(format!("{name} is ended"))?
            }
            Sure::Power(p) => {
                self.hang_up();
                sys::power(match p {
                    assist::Power::Lock => sys::Power::Lock,
                    assist::Power::Sleep => sys::Power::Sleep,
                    assist::Power::Restart => sys::Power::Restart,
                    assist::Power::Off => sys::Power::Off,
                });
                return Ok(());
            }
        };
        self.came(c)
    }
    /// Some jobs have to wait a moment first.
    fn soon(&mut self, j: Job) -> Result<()> {
        let wait = match j {
            // It presses Win+D for you.
            Job::Bare => 0,
            // What plays has to be asked first.
            Job::Play(_) | Job::Next(_) => {
                self.playing.say(Say::Near);
                500
            }
            _ => return self.carry_on(j),
        };
        self.tell(Is::Think, "", "One moment", "", "")?;
        self.notch.later = ms(wait).map(|t| (j, t));
        Ok(())
    }
    fn carry_on(&mut self, j: Job) -> Result<()> {
        // The window you used gets the keyboard back first. A panel that opens takes it again.
        if let Some(u) = &mut self.notch.assist {
            u.is = Is::Think
        }
        self.free_keys();
        let c = self.work_on(j)?;
        self.came(c)
    }
    fn came(&mut self, c: Came) -> Result<()> {
        match c {
            Came::Done(t) => {
                let said = std::mem::take(&mut self.notch.asked);
                self.tell(Is::Done, &said, &t, "", "")
            }
            Came::Bad(a, b) => self.trouble(&a, &b),
            Came::Seen => {
                // A box for your key stays.
                if !self.notch.holds() {
                    self.hang_up()
                }
                Ok(())
            }
        }
    }
    /// The window you use, if there is one.
    fn window_now(&self) -> Option<HWND> {
        let there = apps::windows().contains(&self.front) && !unsafe { IsIconic(self.front) }.as_bool();
        there.then_some(self.front)
    }
    fn work_on(&mut self, j: Job) -> Result<Came> {
        let to = self.strip.hwnd.0 as isize;
        match j {
            Job::App(name) => {
                let e = assist::best(&name, self.entries.iter().map(|e| e.low.as_str()));
                let e = e.map(|i| self.entries[i].clone());
                // What is open already comes to the front.
                let open = match &e {
                    Some(e) => self.apps.list.iter().find(|a| a.key == e.key && !a.wins.is_empty()),
                    None => self.running(&name),
                };
                if let Some(a) = open {
                    let t = a.name.clone();
                    apps::front(a.wins[0]);
                    return done(t);
                }
                let Some(e) = e else {
                    return bad(format!("I found no app called {}", short(&name, 40)), "Say its name as Start shows it.");
                };
                self.run_start(Some(start::Do::Open(e.id.clone())))?;
                if start::own(&e.id) { Ok(Came::Seen) } else { done(format!("Opening {}", e.name)) }
            }
            Job::Folder(name) => match folder(&name) {
                Some((n, id)) => match shot::folder(&id) {
                    Some(p) => {
                        apps::open(&p);
                        done(n)
                    }
                    None => bad(format!("{n} did not open"), "Is the folder still there?"),
                },
                None => self.find_it(&name),
            },
            Job::Front(f) => {
                let Some(h) = self.window_now() else {
                    return bad("No window is open here", "Click a window first.");
                };
                match f {
                    Frame::Close => apps::close(h),
                    Frame::Small => _ = unsafe { ShowWindowAsync(h, SW_MINIMIZE) },
                    Frame::Full => _ = unsafe { ShowWindowAsync(h, SW_MAXIMIZE) },
                    Frame::Left | Frame::Right => snap::half(h, f == Frame::Left),
                }
                done(match f {
                    Frame::Close => "Closed",
                    Frame::Small => "Minimised",
                    Frame::Full => "Full size",
                    Frame::Left => "On the left",
                    Frame::Right => "On the right",
                })
            }
            Job::Close(name) => match self.running(&name) {
                Some(a) => {
                    a.wins.iter().for_each(|h| apps::close(*h));
                    done(format!("Closing {}", a.name))
                }
                None => bad(format!("{} is not open", first_big(&name)), ""),
            },
            Job::Bare => {
                sys::press(&[VK_LWIN, VK_D]);
                done("Your desktop")
            }
            Job::Space(next) => {
                let all = spaces::list();
                let here = all.iter().position(|s| s.here).unwrap_or(0);
                let i = if next { Some(here + 1) } else { here.checked_sub(1) };
                let Some(s) = i.and_then(|i| all.get(i)) else {
                    return bad("There is no other desktop there", "Win Tab shows them, and makes new ones.");
                };
                spaces::go(spaces::Way::Go(s.id), to, ui::NEWS);
                done(s.name.clone())
            }
            Job::Volume(_) | Job::Louder(_) | Job::Mute(_) => {
                self.out = Sound::output().or(self.out.take());
                let Some(o) = &self.out else {
                    return bad("There is no sound here", "No speaker is connected.");
                };
                let was = o.level() as i32;
                let v = match j {
                    Job::Volume(v) => Some(v),
                    Job::Louder(up) => Some((was + if up { 10 } else { -10 }).clamp(0, 100) as u8),
                    _ => None,
                };
                if let Some(v) = v {
                    o.set_level(v)
                }
                let mute = matches!(j, Job::Mute(true));
                if mute || v != Some(0) {
                    o.mute(mute)
                }
                self.listen();
                match v {
                    Some(v) => done(format!("Volume {v}%")),
                    None => done(if mute { "Sound off" } else { "Sound on" }),
                }
            }
            Job::Bright(up) => {
                let Some(v) = self.sys.bright else {
                    return bad("I can't change this screen", "Its own buttons can.");
                };
                let v = (v as i32 + if up { 15 } else { -15 }).clamp(5, 100) as u8;
                self.set(Act::Bright, v);
                done(format!("Brightness {v}%"))
            }
            Job::Switch(t, on) => self.flip_thing(t, on),
            Job::Play(on) => {
                let all = self.playing.list();
                let some: Vec<_> = if on {
                    all.iter().filter(|s| !s.on).take(1).collect()
                } else {
                    all.iter().filter(|s| s.on).collect()
                };
                if all.is_empty() || some.is_empty() && !on {
                    return bad("Nothing is playing", "Start a song in its app first.");
                }
                if !(on && all.iter().any(|s| s.on)) {
                    for s in some {
                        self.playing.say(Say::Button(s.app.clone(), 1))
                    }
                }
                done(if on { "Playing" } else { "Paused" })
            }
            Job::Next(on) => {
                let all = self.playing.list();
                let Some(s) = all.iter().find(|s| s.on).or(all.first()) else {
                    return bad("Nothing is playing", "Start a song in its app first.");
                };
                self.playing.say(Say::Button(s.app.clone(), if on { 2 } else { 0 }));
                done(if on { "Next song" } else { "The song before" })
            }
            Job::Find(words) => self.find_it(&words),
            Job::Convert(k) => {
                let v = self.window_now().map_or(vec![], files::selected);
                if v.is_empty() {
                    return bad("No file is selected", "Click one in File Explorer, then say it again.");
                }
                self.convert(&v)?;
                if let Some(r) = &mut self.ring {
                    r.turn_into(&k)
                }
                Ok(Came::Seen)
            }
            Job::Focus(n) => {
                self.mail.ask(crate::notify::Ask::Focus(n));
                done(format!("Focus for {}", count(n as usize, "minute")))
            }
            Job::Shot => {
                self.hang_up();
                self.clear_screen();
                self.on_shot(Ev::Hot(SHOT))?;
                Ok(Came::Seen)
            }
            Job::Tool(name) => {
                let Some(id) = tool(&name) else {
                    return bad("I don't know that tool", "");
                };
                self.run_start(Some(start::Do::Open(id.into())))?;
                Ok(Came::Seen)
            }
            Job::Key => {
                self.notch.asked.clear();
                self.open_box(Is::Key)?;
                Ok(Came::Seen)
            }
            Job::Remind(d) => {
                let t = format!("{}: {}", crate::remind::say(d.at, crate::clips::now()), d.text);
                match self.dues.add(d) {
                    Ok(()) => done(t),
                    Err(e) => bad("This reminder is not saved", e),
                }
            }
            // These ask first, so they never come here.
            Job::Delete | Job::End(_) | Job::Power(_) => Ok(Came::Seen),
        }
    }
    /// Opens Start with these words in the search.
    fn find_it(&mut self, words: &str) -> Result<Came> {
        self.close();
        self.show_start()?;
        self.with_start(|s, kit, _| words.chars().for_each(|c| s.char(c, kit)));
        self.search();
        self.panel_dirty = true;
        Ok(Came::Seen)
    }
    fn flip_thing(&mut self, t: Thing, on: bool) -> Result<Came> {
        let name = match t {
            Thing::Wifi => "Wi-Fi",
            Thing::Blue => "Bluetooth",
            Thing::Night => "Night light",
            Thing::Air => "Airplane mode",
            Thing::Saver => "Battery saver",
            Thing::Calm => "Do not disturb",
        };
        (self.dirty, self.panel_dirty) = (true, true);
        match t {
            Thing::Wifi | Thing::Blue => {
                let wifi = t == Thing::Wifi;
                let now = if wifi { &mut self.sys.wifi } else { &mut self.sys.blue };
                if now.is_none() {
                    return bad(format!("There is no {name} here"), "");
                }
                *now = Some(on);
                self.helper.ask(if wifi { Ask::Wifi(on) } else { Ask::Blue(on) })
            }
            Thing::Night => {
                self.night = on && sys::night(true);
                if !on {
                    sys::night(false);
                } else if !self.night {
                    return bad("The night light did not start", "Windows did not allow it.");
                }
            }
            Thing::Air => {
                if on != self.before.is_some() {
                    self.switch_air()
                }
            }
            Thing::Saver => self.helper.ask(Ask::Saver(on)),
            Thing::Calm => self.mail.ask(crate::notify::Ask::Quiet(on)),
        }
        done(format!("{name} {}", if on { "on" } else { "off" }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places_and_tools_you_say() {
        for (t, n) in [("downloads", "Downloads"), ("download", "Downloads"), ("photos", "Pictures"), ("music", "Music"), ("documents folder", "Documents")] {
            assert_eq!(folder(t).map(|f| f.0), Some(n), "{t}")
        }
        assert!(folder("chemistry").is_none());
        assert_eq!((tool("task_manager"), tool("task manager")), (Some(start::OWN_TASKS), Some(start::OWN_TASKS)));
        assert_eq!((tool("downloads"), tool("oven")), (Some(start::OWN_DOWNLOAD), None))
    }
    #[test]
    fn asks_before_it_is_too_late() {
        let q = |s: Sure| question(&s);
        assert_eq!(q(Sure::Files(vec!["C:\\a\\Old notes.txt".into()])).0, "Delete Old notes.txt?");
        assert_eq!(q(Sure::Files(vec!["a".into(), "b".into()])).0, "Delete 2 files?");
        assert_eq!(q(Sure::End("Notepad".into(), vec![])).2, "End it");
        let off = q(Sure::Power(assist::Power::Off));
        assert_eq!((&off.0[..], off.2), ("Shut down the laptop?", "Shut down"));
        assert!(off.1.contains("not saved"))
    }
    #[test]
    fn small_words() {
        assert_eq!((count(1, "file"), count(3, "file")), ("1 file".into(), "3 files".into()));
        assert_eq!((short(" abc ", 3), short("abcdef", 3)), ("abc".into(), "abc\u{2026}".into()));
        assert_eq!((first_big("notepad"), first_big("")), ("Notepad".into(), String::new()));
        // Each trouble says what helps.
        for w in ["muted", "none", "deaf", "engine", "model", "hear"] {
            assert!(deaf(w).1.contains("Win Q"), "{w}")
        }
    }
}
