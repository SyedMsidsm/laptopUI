//! The Run box (Win+R): one line, and the last things you typed there.
use crate::{
    apps::wide,
    bits::{self, Text},
    gfx::*,
    sheet::{Sheet, Want},
    start::Kit,
    ui::*,
};
use std::{path::Path, time::Instant};
use windows::{
    Win32::{
        System::{Environment::ExpandEnvironmentStringsW, Registry::*},
        UI::Input::KeyboardAndMouse::*,
    },
    core::*,
};

const FILE: &str = "run.txt";
const SHOWN: usize = 6;
const KEPT: usize = 30;
/// What you typed in Windows' own Run box before, newest first.
fn windows() -> Vec<String> {
    let read = |name: &str| {
        let (mut b, mut n) = ([0u16; 600], 1200u32);
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\RunMRU");
        let to = Some(b.as_mut_ptr().cast());
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                to,
                Some(&mut n),
            )
        }
        .is_ok()
        .then(|| wide(&b))
    };
    let order = read("MRUList").unwrap_or_default();
    order
        .chars()
        .filter_map(|c| read(&c.to_string()))
        .map(|s| s.trim_end_matches("\\1").to_string())
        .collect()
}
pub fn full(s: &str) -> String {
    let mut b = vec![0u16; 4096];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut b)) } as usize;
    if n == 0 || n > b.len() {
        s.into()
    } else {
        wide(&b)
    }
}
/// The program, and what it gets on its line.
pub fn cut(s: &str, there: impl Fn(&str) -> bool) -> (String, String) {
    let s = s.trim();
    if let Some((a, b)) = s.strip_prefix('"').and_then(|r| r.split_once('"')) {
        return (a.into(), b.trim().into());
    }
    if there(s) || s.to_lowercase().starts_with("shell:") {
        return (s.into(), String::new());
    }
    let gaps: Vec<usize> = s.match_indices(' ').map(|x| x.0).collect();
    let at = gaps
        .iter()
        .rev()
        .find(|i| there(&s[..**i]))
        .or(gaps.first());
    match at {
        Some(i) => (s[..*i].into(), s[*i..].trim().into()),
        None => (s.into(), String::new()),
    }
}
pub struct Run {
    text: Text,
    all: Vec<String>,
}
impl Run {
    pub fn new() -> Run {
        let all: Vec<String> = match bits::load(FILE) {
            Some(t) => t.lines().map(String::from).collect(),
            None => windows(),
        };
        let mut text = Text::new(all.first().map_or("", |s| s), 1000);
        text.key(VK_A, true);
        Run { text, all }
    }
    fn go(&mut self, s: String) -> Vec<Want> {
        let s = s.trim().to_string();
        if s.is_empty() {
            return vec![];
        }
        self.all.retain(|a| !a.eq_ignore_ascii_case(&s));
        self.all.insert(0, s.clone());
        self.all.truncate(KEPT);
        let _ = bits::save(FILE, &self.all.join("\n"));
        let (file, args) = cut(&full(&s), |f| {
            Path::new(f).is_absolute() && Path::new(f).exists()
        });
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        vec![Want::Run(file, args, home)]
    }
    fn field(r: Rect) -> Rect {
        Rect::new(r.x + 58.0, r.y, r.w - 78.0, 64.0)
    }
}
impl Sheet for Run {
    fn name(&self) -> String {
        "Run".into()
    }
    fn place(&self, w: f32, h: f32) -> Rect {
        let n = self.all.len().min(SHOWN) as f32;
        let t = 64.0 + if n > 0.0 { n * 38.0 + 13.0 } else { 0.0 };
        Rect::new(((w - 520.0) / 2.0).round(), (h * 0.28).round(), 520.0, t)
    }
    fn first(&self) -> Option<Act> {
        Some(Act::Search)
    }
    fn wake(&self) -> Option<Instant> {
        Some(self.text.blink())
    }
    fn char(&mut self, c: char) {
        self.text.put(&c.to_string())
    }
    fn press(&mut self, g: &Gfx, hit: Option<&Item>, x: f32, _: f32) {
        if let Some(i) = hit.filter(|i| i.act == Act::Search) {
            self.text.press(g, i.r, 18.0, 300, x)
        }
    }
    fn act(&mut self, a: &Act) -> Vec<Want> {
        match a {
            Act::Do(_, i) => self.all.get(*i).cloned().map_or(vec![], |s| self.go(s)),
            _ => vec![],
        }
    }
    fn key(&mut self, k: VIRTUAL_KEY, extra: bool, at: Option<&Act>) -> Option<Vec<Want>> {
        let list = matches!(at, Some(Act::Do(..)));
        match k {
            VK_RETURN if !list => Some(self.go(self.text.s.clone())),
            VK_UP | VK_DOWN | VK_TAB => None,
            VK_RETURN | VK_SPACE if list => None,
            VK_SPACE => Some(vec![]),
            _ => self
                .text
                .key(k, extra)
                .then(|| vec![Want::Focus(Act::Search)]),
        }
    }
    fn paint(&mut self, p: &mut Page, r: Rect, _: &Kit) {
        let g = p.g;
        g.icon(
            "M7 5.2l5.2 4.8L7 14.8",
            r.x + 34.0,
            r.y + 32.0,
            20.0,
            1.7,
            (GREEN, 1.0),
            false,
        );
        let f = Self::field(r);
        p.item(
            Act::Search,
            f,
            "Run a program, folder or address",
            Kind::Text,
        );
        if self.text.s.is_empty() {
            g.text(
                "Program, folder or address",
                f,
                18.0,
                300,
                Align::Left,
                (0x8B9290, 1.0),
            )
        }
        self.text.paint(g, f, 18.0, 300, true, GREEN);
        if self.all.is_empty() {
            return;
        }
        g.fill(
            Rect::new(r.x + 1.0, r.y + 64.0, r.w - 2.0, 1.0),
            (WHITE, 0.08),
        );
        for (i, s) in self.all.iter().take(SHOWN).enumerate() {
            let b = Rect::new(r.x + 8.0, r.y + 71.0 + i as f32 * 38.0, r.w - 16.0, 36.0);
            let l = p.item(Act::Do(0, i), b, s, Kind::Button);
            p.light(b, 10.0, l);
            let c = (mix(SOFT, WHITE, l), 1.0);
            g.text(
                s,
                Rect::new(b.x + 50.0, b.y, b.w - 64.0, 36.0),
                13.5,
                400,
                Align::Left,
                c,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn program_and_rest() {
        let there = |s: &str| matches!(s, "C:\\My apps\\a.exe" | "C:\\My apps");
        for (s, a, b) in [
            ("notepad", "notepad", ""),
            ("notepad C:\\a b.txt", "notepad", "C:\\a b.txt"),
            ("\"C:\\x y\\z.exe\" /s", "C:\\x y\\z.exe", "/s"),
            ("C:\\My apps", "C:\\My apps", ""),
            ("C:\\My apps\\a.exe -v 2", "C:\\My apps\\a.exe", "-v 2"),
            ("shell:my pictures", "shell:my pictures", ""),
        ] {
            assert_eq!(super::cut(s, there), (a.into(), b.into()))
        }
    }
}
