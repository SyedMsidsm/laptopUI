//! The strip on every other screen: the windows that are there, and the time. And the picture of a file you point at in Start.
use super::*;
use std::sync::mpsc::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

pub struct Side {
    s: Surface,
    screen: RECT,
    edge: HWND,
    apps: Vec<(String, Vec<HWND>)>,
    /// Windows stand where the strip would be.
    open: bool,
    full: bool,
    over: bool,
    /// The mouse came or went. After a moment the strip follows.
    turn: Option<Instant>,
    shown: bool,
    dirty: bool,
    minute: u16,
}
impl Desk {
    pub fn sides(&mut self) -> Result<()> {
        for (screen, dpi) in self.monitors.iter().skip(1).copied() {
            let k = dpi as f32 / 96.0;
            let r = RECT {
                right: screen.left + (STRIP * k).round() as i32,
                ..screen
            };
            let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE;
            let s = Surface::new(
                &self.g,
                w!("QuantaSide"),
                Some(ui::proc),
                ex,
                w!("Quanta strip"),
                r,
                k,
            )?;
            ui::never_focus(s.hwnd);
            let edge = line(screen.left, screen.top, 2, screen.bottom - screen.top)?;
            ui::never_focus(edge);
            self.more.sides.push(Side {
                s,
                screen,
                edge,
                apps: vec![],
                open: true,
                full: false,
                over: false,
                turn: None,
                shown: false,
                dirty: true,
                minute: 99,
            })
        }
        Ok(())
    }
    /// The windows on each screen may have changed.
    pub fn side_windows(&mut self, up: &[(HWND, RECT)]) {
        for s in &mut self.more.sides {
            let on = |r: &RECT| {
                let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                x >= s.screen.left && x < s.screen.right && y >= s.screen.top && y < s.screen.bottom
            };
            let here = |h: &&HWND| on(&apps::stands(**h));
            let apps: Vec<_> = (self.apps.list.iter())
                .map(|a| {
                    (
                        a.key.clone(),
                        a.wins.iter().filter(here).copied().collect::<Vec<_>>(),
                    )
                })
                .filter(|a| !a.1.is_empty())
                .collect();
            s.dirty |= apps != s.apps;
            s.apps = apps;
            s.open = up.iter().any(|x| meets(&x.1, &s.screen));
            let style = |h: HWND| unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32;
            s.full = up
                .iter()
                .any(|(h, r)| *h == self.front && fills(r, &s.screen, style(*h)))
        }
    }
    pub fn side_next(&self) -> Option<Instant> {
        self.more.sides.iter().filter_map(|s| s.turn).min()
    }
    pub fn draw_sides(&mut self) -> Result<()> {
        let minute = sky::clock().1;
        for s in &mut self.more.sides {
            let settled = s.turn.is_none_or(|t| t <= Instant::now());
            if settled {
                s.turn = None;
                let want = !s.full && (!s.open || s.over);
                if want != s.shown {
                    s.shown = want;
                    if want {
                        s.dirty = true;
                        s.s.show(s.screen.left, s.screen.top)
                    } else {
                        s.s.hide()
                    }
                }
                let _ = unsafe {
                    ShowWindow(
                        s.edge,
                        if s.shown || s.full {
                            SW_HIDE
                        } else {
                            SW_SHOWNOACTIVATE
                        },
                    )
                };
            }
            if !s.shown || !(s.dirty || s.minute != minute) {
                continue;
            }
            s.minute = minute;
            s.dirty = self.light.moving;
            let id = s.s.hwnd.0 as isize;
            let mine =
                |x: &Option<(isize, Act)>| x.as_ref().filter(|x| x.0 == id).map(|x| x.1.clone());
            let (hover, down) = (mine(&self.hover), mine(&self.down));
            let h = (s.screen.bottom - s.screen.top) as f32 / s.s.scale;
            let (flow, list, front, here) = (&mut self.light, &self.apps.list, self.front, &s.apps);
            let mut items = vec![];
            s.s.draw(false, |g| {
                let bg = 0x08090A;
                let mut p = Page {
                    g,
                    flow,
                    hover,
                    down,
                    items: vec![],
                    clip: None,
                };
                g.fill(Rect::new(0.0, 0.0, STRIP, h), (bg, 1.0));
                // shortcut: no scrolling, so only the apps that fit are there, add it when someone has more than 20 on one screen
                let fits = ((h - 80.0) / CELL).max(0.0) as usize;
                for (i, (key, wins)) in here.iter().take(fits).enumerate() {
                    let Some(a) = list.iter().find(|a| a.key == *key) else {
                        continue;
                    };
                    let r = Rect::new(0.0, 12.0 + i as f32 * CELL, STRIP - 1.0, CELL);
                    let says = if wins.len() > 1 {
                        format!("{}, {} windows", a.name, wins.len())
                    } else {
                        a.name.clone()
                    };
                    let act = Act::App(key.clone());
                    let k = p.pressed(&act);
                    let lit = p.item(act, r, &says, Kind::Button);
                    let (x, y) = (32.0, r.y + CELL / 2.0);
                    let tall = if wins.contains(&front) { 16.0 } else { 4.0 };
                    g.pill(Rect::new(6.0, y - tall / 2.0, 4.0, tall), 2.0, (GREEN, 1.0));
                    let b = Rect::new(x - 13.5 * k, y - 13.5 * k, 27.0 * k, 27.0 * k);
                    if let Some(c) = &a.pics {
                        g.picture(&c.grey, b, 0.86 * (1.0 - lit));
                        g.picture(&c.full, b, lit)
                    } else if start::own(key) {
                        start::own_icon(
                            g,
                            key,
                            x,
                            y,
                            24.0 * k,
                            mix(REST, WHITE, lit),
                            mix(REST, GREEN, lit),
                        )
                    } else {
                        g.pill(b, 7.0, (WHITE, 0.12));
                        let first = a.name.chars().take(1).collect::<String>().to_uppercase();
                        g.text(
                            &first,
                            b,
                            14.0,
                            500,
                            Align::Center,
                            (mix(REST, WHITE, lit), 1.0),
                        )
                    }
                }
                let (hour, min, _) = sky::clock();
                let b = Rect::new(0.0, h - 56.0, STRIP - 1.0, 44.0);
                p.item(Act::Time, b, &today(), Kind::Button);
                g.text(
                    &format!("{hour:02}:{min:02}"),
                    b,
                    15.0,
                    500,
                    Align::Center,
                    (INK, 1.0),
                );
                g.fill(Rect::new(STRIP - 1.0, 0.0, 1.0, h), (WHITE, 0.1));
                items = p.items
            })?;
            let scale = s.s.scale;
            ui::show(
                s.s.hwnd,
                View {
                    name: "Taskbar".into(),
                    items,
                    scale,
                    focus: None,
                },
            )
        }
        Ok(())
    }
    /// Gives the event back when it was not about one of these strips.
    pub fn on_side(&mut self, e: Ev) -> Result<Option<Ev>> {
        let h = match &e {
            Ev::Move(h, ..) | Ev::Leave(h) | Ev::Down(h, ..) | Ev::Up(h, ..) | Ev::Wheel(h, _) => {
                *h
            }
            _ => return Ok(Some(e)),
        };
        let is = |s: &Side| s.s.hwnd.0 as isize == h || s.edge.0 as isize == h;
        let Some(i) = self.more.sides.iter().position(is) else {
            return Ok(Some(e));
        };
        let s = &mut self.more.sides[i];
        let on_edge = s.edge.0 as isize == h;
        match e {
            Ev::Move(_, x, y) => {
                if !s.over {
                    s.over = true;
                    s.turn = ms(if on_edge { 90 } else { 0 })
                }
                if !on_edge {
                    let hit = ui::hit(h, x, y).map(|i| (h, i.act));
                    s.dirty |= hit != self.hover;
                    self.at = h;
                    self.hover = hit
                }
            }
            Ev::Leave(_) => {
                // From the edge onto the strip is no leaving.
                if !on_edge || !s.shown {
                    s.over = false;
                    s.turn = ms(280)
                }
                s.dirty = true;
                self.hover.take_if(|x| x.0 == h);
            }
            Ev::Down(_, x, y) => {
                s.dirty = true;
                self.down = ui::hit(h, x, y).map(|i| (h, i.act))
            }
            Ev::Up(_, x, y, false) => {
                s.dirty = true;
                let was = self.down.take();
                let hit = ui::hit(h, x, y).map(|i| (h, i.act));
                if hit.is_none() || hit != was {
                    return Ok(None);
                }
                match hit.unwrap().1 {
                    Act::App(k) => {
                        if let Some((_, wins)) = s.apps.iter().find(|a| a.0 == k) {
                            let now = wins.iter().position(|w| *w == self.front);
                            match now {
                                Some(_) if wins.len() == 1 => {
                                    let _ = unsafe { ShowWindowAsync(self.front, SW_MINIMIZE) };
                                }
                                // The next one with every click.
                                _ => apps::front(wins[now.map_or(0, |n| (n + 1) % wins.len())]),
                            }
                        }
                    }
                    a => {
                        self.act(a, None)?;
                    }
                }
            }
            _ => {}
        }
        Ok(None)
    }

    // ---- The picture of a file in Start
    /// Follows what you point at.
    pub fn glance(&mut self) -> Result<()> {
        let file = self.with_start(|s, _, _| s.file()).flatten();
        if self.more.glance.as_ref().map(|g| &g.file) != file.as_ref() {
            let to = self.strip.hwnd.0 as isize;
            self.more.glance = file.map(|f| Glance {
                from: look(&f, to),
                file: f,
                card: None,
            })
        }
        let Some(g) = &mut self.more.glance else {
            return Ok(());
        };
        let Ok(p) = g.from.try_recv() else {
            return Ok(());
        };
        let Some(b) = self.g.bitmap(&p.px, p.w, p.h) else {
            return Ok(());
        };
        let panel = self.panel.as_ref().unwrap();
        let k = self.scale;
        // Small pictures stay as they are, big ones get smaller.
        let part = (256.0 / p.w.max(p.h) as f32).min(1.0 / k);
        let (w, h) = (p.w as f32 * part, p.h as f32 * part);
        let r = Rect::new(20.0, 20.0, w.max(180.0) + 24.0, h + 70.0);
        let mut at = RECT::default();
        let _ = unsafe { GetWindowRect(panel.s.hwnd, &mut at) };
        let x = at.left + ((panel.r.x + panel.r.w - 10.0) * k) as i32;
        let y = at.top + ((panel.r.y - 20.0 + 72.0) * k) as i32;
        let end = |v: f32| ((v + 40.0) * k) as i32;
        let place = RECT {
            left: x,
            top: y,
            right: x + end(r.w),
            bottom: y + end(r.h),
        };
        let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let s = Surface::new(
            &self.g,
            w!("QuantaGlance"),
            Some(ui::proc),
            ex,
            w!("Quanta"),
            place,
            k,
        )?;
        ui::never_focus(s.hwnd);
        let name = g.file.rsplit('\\').next().unwrap_or_default().to_string();
        s.draw(false, |g| {
            g.panel(r, 16.0, sky::light());
            let i = Rect::new(r.x + (r.w - w) / 2.0, r.y + 12.0, w, h);
            g.picture(&b, i, 1.0);
            let line = |t: &str, y: f32, c| {
                g.text(
                    t,
                    Rect::new(r.x + 14.0, r.y + 12.0 + h + y, r.w - 28.0, 18.0),
                    12.5,
                    400,
                    Align::Left,
                    (c, 1.0),
                )
            };
            line(&name, 9.0, INK);
            line(&p.says, 27.0, DIM)
        })?;
        s.show(x, y);
        g.card = Some((s, b));
        Ok(())
    }
}
pub struct Glance {
    file: String,
    from: Receiver<Pic>,
    card: Option<(Surface, ID2D1Bitmap)>,
}
struct Pic {
    px: Vec<u8>,
    w: u32,
    h: u32,
    says: String,
}
fn look(file: &str, tell: isize) -> Receiver<Pic> {
    let (to, from) = channel();
    let file = file.to_string();
    std::thread::spawn(move || {
        // Only when you stay on it.
        std::thread::sleep(Duration::from_millis(140));
        let says = std::fs::metadata(&file).map_or(String::new(), |m| {
            use std::os::windows::fs::MetadataExt;
            format!(
                "{}, {}",
                crate::files::day(m.last_write_time()),
                crate::ring::weigh(m.len())
            )
        });
        if let Some((px, w, h)) = apps::thumbnail(&file) {
            let _ = to.send(Pic { px, w, h, says });
            let _ =
                unsafe { PostMessageW(Some(HWND(tell as *mut _)), ui::NEWS, WPARAM(0), LPARAM(0)) };
        }
    });
    from
}
