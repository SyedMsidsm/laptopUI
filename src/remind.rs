//! Reminders: what you want to remember and when, in plain words, and the locked file they are kept in.
use crate::{
    assist::{long, number},
    clips, safety,
};
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, PartialEq, Debug)]
pub struct Due {
    /// Milliseconds, as clips::now() counts them.
    pub at: u64,
    pub text: String,
}
/// What the clock says: milliseconds, hour, minute, second, and the day of the week from Sunday.
#[derive(Clone, Copy)]
pub struct Now {
    ms: u64,
    h: u64,
    m: u64,
    s: u64,
    day: u64,
}
impl Now {
    pub fn new() -> Now {
        let t = unsafe { GetLocalTime() };
        let f = |v: u16| v as u64;
        Now { ms: clips::now(), h: f(t.wHour), m: f(t.wMinute), s: f(t.wSecond), day: f(t.wDayOfWeek) }
    }
    /// So many days from now, at this time. None: that is over.
    // shortcut: a night in which the clocks change makes it one hour off
    fn at(&self, days: u64, h: u64, m: u64) -> Option<u64> {
        let to = (days * 24 + h) * 3600 + m * 60;
        let now = self.h * 3600 + self.m * 60 + self.s;
        (to > now).then(|| self.ms + (to - now) * 1000 - self.ms % 1000)
    }
}

// ---- When
#[derive(Clone, Copy, PartialEq, Debug)]
enum Day {
    Any,
    Today,
    Night,
    /// So many days from now.
    In(u64),
}
fn day(w: &str, now: &Now) -> Option<Day> {
    let week = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
    Some(match w {
        "today" => Day::Today,
        "tonight" => Day::Night,
        "tomorrow" => Day::In(1),
        _ => {
            let n = week.iter().position(|d| *d == w)? as u64;
            // On a Monday "Monday" means the next one.
            Day::In((n + 6 - now.day) % 7 + 1)
        }
    })
}
/// Hour, minute, and whether they can only mean one time of the day.
fn hour(w: &[&str]) -> Option<(u64, u64, bool)> {
    let ok = |h: u64, m: u64, sure| (h < 24 && m < 60).then_some((h, m, sure || h > 12 || h == 0));
    match w {
        [t] => {
            if let Some((h, m)) = t.split_once([':', '.']) {
                let two = m.len() == 2 && !h.is_empty();
                return ok(h.parse().ok()?, m.parse().ok().filter(|_| two)?, h.starts_with('0'));
            }
            if *t == "noon" {
                return Some((12, 0, true));
            }
            if *t == "midnight" {
                return Some((0, 0, true));
            }
            ok(number(t)?, 0, false)
        }
        ["half", "past", h] => ok(number(h)?, 30, false),
        ["quarter", "past", h] => ok(number(h)?, 15, false),
        ["quarter", "to", h] => ok((number(h)?.checked_sub(1)?).max(1), 45, false),
        [h, m] => ok(number(h)?, number(m).filter(|m| *m >= 10)?, false),
        // "five twenty five"
        [h, a, b] => ok(number(h)?, number(&format!("{a} {b}")).filter(|m| *m > 20)?, false),
        _ => None,
    }
}
/// The whole of these words as one time. Small letters, without commas.
fn read(w: &[&str], now: &Now) -> Option<u64> {
    if let ["in", rest @ ..] = w {
        let all = |n: &&str| number(n).is_some() || matches!(*n, "a" | "an" | "half");
        let (_, front) = rest.split_last()?;
        let min = long(rest).filter(|n| *n > 0 && front.len() < 4 && front.iter().all(all))?;
        return Some(now.ms + min * 60_000);
    }
    let (mut w, mut d, mut half, mut sure) = (w.to_vec(), Day::Any, None, false);
    // The day stands before or after the time.
    let strip = |w: &mut Vec<&str>| {
        if let Some(x) = w.first().and_then(|x| day(x, now)) {
            w.remove(0);
            return Some(x);
        }
        if let [.., on, x] = w[..]
            && matches!(on, "on" | "next")
            && let Some(x) = day(x, now)
        {
            w.truncate(w.len() - 2);
            return Some(x);
        }
        let x = w.last().and_then(|x| day(x, now))?;
        w.pop();
        Some(x)
    };
    if matches!(w.first(), Some(&("on" | "next"))) && w.get(1).is_some_and(|x| day(x, now).is_some()) {
        w.remove(0);
    }
    if let Some(x) = strip(&mut w) {
        d = x;
        sure = true
    }
    // The part of the day.
    for (words, pm, plain) in [
        (&["in", "the", "morning"][..], false, 9),
        (&["in", "the", "afternoon"], true, 15),
        (&["in", "the", "evening"], true, 19),
        (&["at", "night"], true, 21),
        (&["this", "morning"], false, 9),
        (&["this", "afternoon"], true, 15),
        (&["this", "evening"], true, 19),
        (&["morning"], false, 9),
        (&["afternoon"], true, 15),
        (&["evening"], true, 19),
    ] {
        let one = words.len() == 1;
        if w.ends_with(words) && (!one || d != Day::Any) {
            w.truncate(w.len() - words.len());
            half = Some(pm);
            sure = true;
            if w.is_empty() {
                // Without a day only "this evening" is a time: "in the evening" is not.
                let days = match d {
                    Day::In(n) => n,
                    _ => 0,
                };
                return now.at(days, plain, 0);
            }
            break;
        }
    }
    if w.is_empty() {
        return match d {
            Day::In(n) => now.at(n, 9, 0),
            Day::Night => now.at(0, 20, 0),
            _ => None,
        };
    }
    if w[0] == "at" {
        w.remove(0);
        sure = true
    }
    let last = *w.last()?;
    for (end, pm) in [("a.m", false), ("am", false), ("p.m", true), ("pm", true)] {
        if let Some(t) = last.strip_suffix(end) {
            half = Some(pm);
            sure = true;
            w.pop();
            if !t.is_empty() {
                w.push(t)
            }
            break;
        }
    }
    if matches!(w.last(), Some(&("o'clock" | "oclock"))) {
        w.pop();
        sure = true
    }
    let (h, m, exact) = hour(&w)?;
    // A number alone is no time: "buy 5 apples".
    if !sure && !(w.len() == 1 && w[0].contains(':')) {
        return None;
    }
    let late = |pm: bool| h % 12 + if pm { 12 } else { 0 };
    let day_of = |n: u64| {
        if exact {
            h
        } else {
            // "Tomorrow at 5" is in the afternoon, and at 9 in the morning.
            late(n > 0 && matches!(h, 1..=6 | 12))
        }
    };
    if let Some(pm) = half {
        // "13:00 pm" is wrong, but clear.
        let h = if h > 12 { h } else { late(pm) };
        return match d {
            Day::In(n) => now.at(n, h, m),
            Day::Any => now.at(0, h, m).or_else(|| now.at(1, h, m)),
            _ => now.at(0, h, m),
        };
    }
    match d {
        Day::In(n) => now.at(n, day_of(n), m),
        Day::Night if exact => now.at(0, h, m),
        Day::Night if h == 12 => now.at(1, 0, m),
        Day::Night => now.at(0, late(true), m),
        _ => {
            let today = if exact {
                now.at(0, h, m)
            } else {
                now.at(0, late(false), m).or_else(|| now.at(0, late(true), m))
            };
            today.or_else(|| (d == Day::Any).then(|| now.at(1, day_of(1), m))?)
        }
    }
}
fn low(w: &str) -> String {
    w.trim_matches([',', '.', '!', '?', ';']).to_lowercase()
}
/// A time alone, such as "tomorrow at 17:00".
pub fn when(t: &str, now: &Now) -> Option<u64> {
    let w: Vec<String> = t.split_whitespace().map(low).collect();
    read(&w.iter().map(String::as_str).collect::<Vec<_>>(), now)
}
/// What to remember and when. None: there is no time in it.
pub fn split(t: &str, now: &Now) -> Option<Due> {
    let w: Vec<&str> = t.split_whitespace().collect();
    let l: Vec<String> = w.iter().map(|w| low(w)).collect();
    let l: Vec<&str> = l.iter().map(String::as_str).collect();
    let mut best: Option<(usize, usize, u64)> = None;
    for i in 0..w.len() {
        for j in (i + 1..=w.len().min(i + 8)).rev() {
            if best.is_some_and(|b| b.1 - b.0 > j - i) {
                break;
            }
            if let Some(at) = read(&l[i..j], now) {
                best = Some((i, j, at));
                break;
            }
        }
    }
    let (i, j, at) = best?;
    let mut rest: Vec<&str> = w[..i].iter().chain(&w[j..]).copied().collect();
    while rest.first().is_some_and(|w| matches!(&low(w)[..], "to" | "that" | "about" | "")) {
        rest.remove(0);
    }
    let text = rest.join(" ");
    let text = text.trim_end_matches([',', '.', ' ']);
    let mut c = text.chars();
    let text = match c.next() {
        Some(f) => f.to_uppercase().chain(c).take(200).collect(),
        None => "Reminder".into(),
    };
    Some(Due { at, text })
}
/// "Remind me ..." without its first words. None: it is no such sentence.
pub fn wish(t: &str) -> Option<&str> {
    let small = t.to_ascii_lowercase();
    let at = ["remind me", "set a reminder", "add a reminder", "make a reminder", "new reminder"]
        .iter()
        .find_map(|p| small.find(p).filter(|i| *i < 24).map(|i| i + p.len()))?;
    Some(t[at..].trim_start_matches([',', ':', ' ']))
}
/// 17:00, Tomorrow 9:00, Monday 9:00, 3 January 9:00.
pub fn say(at: u64, now: u64) -> String {
    let (a, b) = (clips::local(at), clips::local(now));
    let time = format!("{}:{:02}", a.wHour, a.wMinute);
    let week = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let months = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
        "November", "December",
    ];
    match clips::day(&a) - clips::day(&b) {
        0 => time,
        1 => format!("Tomorrow {time}"),
        -1 => format!("Yesterday {time}"),
        2..=6 => format!("{} {time}", week[a.wDayOfWeek as usize % 7]),
        _ => format!("{} {} {time}", a.wDay, months[(a.wMonth as usize + 11) % 12]),
    }
}

// ---- All of them
const FILE: &str = "reminders.bin";
const MOST: usize = 50;
pub struct Dues {
    /// The next one first.
    pub all: Vec<Due>,
    /// You heard the tone for this one.
    pub rang: Option<Due>,
}
impl Dues {
    pub fn load() -> Dues {
        let t = clips::read(&safety::mine().join(FILE)).unwrap_or_default();
        let one = |l: &str| {
            let (at, text) = l.split_once('\t')?;
            Some(Due { at: at.parse().ok()?, text: text.into() })
        };
        let all = String::from_utf8(t).unwrap_or_default().lines().filter_map(one).collect();
        Dues { all, rang: None }
    }
    fn save(&self) -> bool {
        let t: Vec<String> = self.all.iter().map(|d| format!("{}\t{}", d.at, d.text)).collect();
        clips::write(&safety::mine().join(FILE), t.join("\n").as_bytes()).is_ok()
    }
    /// Err: what to tell you.
    pub fn add(&mut self, d: Due) -> Result<(), &'static str> {
        if self.all.len() >= MOST {
            return Err("There are 50 already. Finish some first.");
        }
        let d = Due { text: d.text.replace(['\t', '\n', '\r'], " "), ..d };
        let i = self.all.partition_point(|x| x.at <= d.at);
        self.all.insert(i, d);
        if self.save() { Ok(()) } else { Err("It could not be saved. Is the disk full?") }
    }
    pub fn done(&mut self, i: usize) {
        if i < self.all.len() {
            self.all.remove(i);
            self.save();
        }
    }
    /// Ten minutes from now.
    pub fn later(&mut self, i: usize) {
        if i < self.all.len() {
            let d = self.all.remove(i);
            let _ = self.add(Due { at: clips::now() + 600_000, ..d });
        }
    }
    /// The first one whose time has come.
    pub fn now(&self) -> Option<&Due> {
        self.all.first().filter(|d| d.at <= clips::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A Tuesday, 14:20:30.
    const NOW: Now = Now { ms: 1_800_000_000_000, h: 14, m: 20, s: 30, day: 2 };
    fn at(t: &str) -> Option<(u64, u64, u64)> {
        let s = (when(t, &NOW)? - NOW.ms) / 1000 + 14 * 3600 + 20 * 60 + 30;
        Some((s / 86400, s / 3600 % 24, s / 60 % 60))
    }
    #[test]
    fn times_in_words() {
        for (t, want) in [
            ("in 10 minutes", (0, 14, 30)),
            ("in ten minutes", (0, 14, 30)),
            ("in half an hour", (0, 14, 50)),
            ("in an hour", (0, 15, 20)),
            ("in twenty five minutes", (0, 14, 45)),
            ("at 5", (0, 17, 0)),
            ("at five", (0, 17, 0)),
            ("at 5:30", (0, 17, 30)),
            ("21:15", (0, 21, 15)),
            ("at 9:05", (0, 21, 5)),
            ("at 09:05", (1, 9, 5)),
            ("at 2 pm", (1, 14, 0)),
            ("5pm", (0, 17, 0)),
            ("at 7 a.m.", (1, 7, 0)),
            ("at half past six", (0, 18, 30)),
            ("at quarter to six", (0, 17, 45)),
            ("at five thirty", (0, 17, 30)),
            ("at five twenty five", (0, 17, 25)),
            ("tomorrow", (1, 9, 0)),
            ("tomorrow at 5", (1, 17, 0)),
            ("tomorrow at 8", (1, 8, 0)),
            ("at 8 tomorrow", (1, 8, 0)),
            ("tomorrow morning", (1, 9, 0)),
            ("tomorrow at 7 in the evening", (1, 19, 0)),
            ("tonight", (0, 20, 0)),
            ("tonight at 9", (0, 21, 0)),
            ("this evening", (0, 19, 0)),
            ("friday at 14:00", (3, 14, 0)),
            ("on friday", (3, 9, 0)),
            ("at 10 on Monday", (6, 10, 0)),
            ("Tuesday at noon", (7, 12, 0)),
            ("at midnight", (1, 0, 0)),
        ] {
            assert_eq!(at(t), Some(want), "{t}")
        }
        for t in ["5", "buy 5", "at the door", "in the kitchen", "today at 13:00", "at 25:00", "25:00", "in 0 minutes", "", "at", "morning"] {
            assert_eq!(at(t), None, "{t}")
        }
    }
    #[test]
    fn what_and_when() {
        let s = |t: &str| split(t, &NOW).map(|d| (d.text, (d.at - NOW.ms) / 60_000));
        let is = |t: &str, m| Some((t.to_string(), m));
        assert_eq!(s("at 5 to call Mum"), is("Call Mum", 159));
        assert_eq!(s("to buy milk and 5 eggs at 17:30."), is("Buy milk and 5 eggs", 189));
        assert_eq!(s("in 10 minutes"), is("Reminder", 10));
        assert_eq!(s("take the bins out 21:15"), is("Take the bins out", 414));
        assert_eq!(s("tomorrow at 9 that the shop opens"), is("The shop opens", 1119));
        assert_eq!(s("to buy 5 apples"), None);
        assert_eq!(wish("Hey Quanta, remind me at 5 to call"), Some("at 5 to call"));
        assert_eq!((wish("Remind me"), wish("Open Chrome")), (Some(""), None))
    }
    #[test]
    fn said_back() {
        let n = clips::now();
        assert!(say(n + 86_400_000, n).starts_with("Tomorrow ") && !say(n, n).contains(' '))
    }
}
