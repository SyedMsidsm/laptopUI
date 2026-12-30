//! Quanta, the voice of the laptop. Plain sentences it understands by itself. Only the others go to GLM at Adaption Labs, as text and with your own key.
//! Here stands what a sentence means, the question to GLM, and what the notch shows. What is then done stands in desk/notch.rs.
use crate::{
    bits, clips, find,
    gfx::*,
    remind::{self, Due},
    safety,
    ui::*,
    weather,
};
use std::{
    sync::mpsc::*,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Data::Json::*,
    Win32::{
        Foundation::*, System::SystemInformation::GetLocalTime, UI::WindowsAndMessaging::PostMessageW,
    },
    core::*,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Frame {
    Close,
    Small,
    Full,
    Left,
    Right,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Thing {
    Wifi,
    Blue,
    Night,
    Air,
    Saver,
    Calm,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Off,
}
#[derive(Clone, PartialEq, Debug)]
pub enum Job {
    App(String),
    Folder(String),
    Front(Frame),
    /// Closes an app the friendly way.
    Close(String),
    Bare,
    Space(bool),
    Volume(u8),
    Louder(bool),
    Mute(bool),
    Bright(bool),
    Switch(Thing, bool),
    Play(bool),
    Next(bool),
    Find(String),
    Convert(String),
    Focus(u64),
    Shot,
    Tool(String),
    Delete,
    End(String),
    Power(Power),
    Key,
    Remind(Due),
}

// ---- What the laptop understands by itself
/// Small letters and figures, without "Quanta, please". `name`: what you call it.
fn clean(t: &str, name: &str) -> String {
    let t = t.to_lowercase().replace("wi-fi", "wifi");
    let t: String = t
        .chars()
        .map(|c| if c == '-' { ' ' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '%' | '\'' | ' '))
        .collect();
    let t = format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "));
    let mut t = t.replace(" wi fi ", " wifi ").trim().to_string();
    let name = format!("{} ", name.trim().to_lowercase());
    for w in ["hey ", "ok ", "okay ", &name, "quantum ", "please ", "can you ", "could you "] {
        if let Some(r) = t.strip_prefix(w) {
            t = r.into()
        }
    }
    for w in [" please", " for me"] {
        if let Some(r) = t.strip_suffix(w) {
            t = r.into()
        }
    }
    t
}
pub fn number(w: &str) -> Option<u64> {
    let w = w.trim_end_matches('%').trim_end_matches(" percent");
    if let Ok(n) = w.parse() {
        return Some(n);
    }
    let one = |w: &str| {
        let all = [
            "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
            "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen",
            "eighteen", "nineteen",
        ];
        all.iter().position(|x| *x == w).map(|n| n as u64)
    };
    let tens = |w: &str| {
        let all = [
            "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
        ];
        all.iter().position(|x| *x == w).map(|n| n as u64 * 10 + 20)
    };
    match w.split(' ').collect::<Vec<_>>()[..] {
        ["hundred"] | ["a" | "one", "hundred"] => Some(100),
        [w] => one(w).or(tens(w)),
        [a, b] => Some(tens(a)? + one(b).filter(|n| (1..10).contains(n))?),
        _ => None,
    }
}
/// A sentence against a pattern. Words are parted by spaces. `a|b`: one of them, `_`: a space inside one, `?`: may be missing, `=`: tell which it was, `*`: any words, and tell them.
fn fits(pattern: &str, words: &[&str]) -> Option<Vec<String>> {
    fn go(p: &[&str], w: &[&str], out: &mut Vec<String>) -> bool {
        let Some((first, p)) = p.split_first() else {
            return w.is_empty();
        };
        if *first == "*" {
            for n in 1..=w.len() {
                out.push(w[..n].join(" "));
                if go(p, &w[n..], out) {
                    return true;
                }
                out.pop();
            }
            return false;
        }
        let (maybe, first) = first.strip_prefix('?').map_or((false, *first), |f| (true, f));
        let (tell, first) = first.strip_prefix('=').map_or((false, first), |f| (true, f));
        for one in first.split('|') {
            let one: Vec<&str> = one.split('_').collect();
            if w.starts_with(&one) {
                if tell {
                    out.push(one.join(" "))
                }
                if go(p, &w[one.len()..], out) {
                    return true;
                }
                if tell {
                    out.pop();
                }
            }
        }
        maybe && go(p, w, out)
    }
    let mut out = vec![];
    go(&pattern.split(' ').collect::<Vec<_>>(), words, &mut out).then_some(out)
}
fn frame(w: &str) -> Option<Frame> {
    Some(match w {
        "close" => Frame::Close,
        "minimise" | "minimize" => Frame::Small,
        "maximise" | "maximize" => Frame::Full,
        "left" => Frame::Left,
        "right" => Frame::Right,
        _ => return None,
    })
}
fn thing(w: &str) -> Option<Thing> {
    Some(match w {
        "wifi" => Thing::Wifi,
        "bluetooth" => Thing::Blue,
        "night light" => Thing::Night,
        "airplane mode" => Thing::Air,
        "battery saver" => Thing::Saver,
        "do not disturb" => Thing::Calm,
        _ => return None,
    })
}
fn power(w: &str) -> Option<Power> {
    Some(match w {
        "lock" => Power::Lock,
        "sleep" => Power::Sleep,
        "restart" => Power::Restart,
        "shut down" => Power::Off,
        _ => return None,
    })
}
fn music(w: &str) -> Option<Job> {
    Some(match w {
        "play" => Job::Play(true),
        "pause" => Job::Play(false),
        "next" | "skip" => Job::Next(true),
        "previous" => Job::Next(false),
        _ => return None,
    })
}
/// How long a focus time is, when you say it in words: "one hour without interruptions".
fn quiet(w: &[&str]) -> Option<u64> {
    let at = w.iter().rposition(|x| *x == "without" || *x == "no")?;
    let noise = ["interruption", "distraction", "notification"];
    let noise = noise.map(|n| [n.to_string(), format!("{n}s")]).concat();
    let rest: Vec<&str> = w[at + 1..].iter().copied().filter(|x| *x != "any").collect();
    if rest.len() != 1 || !noise.iter().any(|n| n == rest[0]) {
        return None;
    }
    let w = &w[..at];
    long(w.strip_suffix(&["with"]).unwrap_or(w))
}
/// The length at the end: "half an hour", "twenty five minutes".
pub fn long(w: &[&str]) -> Option<u64> {
    let (unit, w) = w.split_last()?;
    let last = |n: usize| w.len().checked_sub(n).map(|i| w[i..].join(" "));
    match *unit {
        "minute" | "minutes" => (1..3).rev().find_map(|n| number(&last(n)?)),
        "hour" | "hours" => {
            if last(2).as_deref() == Some("half an") {
                return Some(30);
            }
            let n = last(1)?;
            if n == "an" || n == "a" { Some(60) } else { Some(number(&n)? * 60) }
        }
        _ => None,
    }
}
const FOLDERS: &str = "download|downloads|document|documents|desktop|picture|pictures|photos|video|videos|music";
const TOOLS: &str = "teleprompter|clipboard|task_manager|converter|downloads|settings|pointer|voice|quanta_voice|voice_settings";
const THINGS: &str = "wifi|bluetooth|night_light|airplane_mode|battery_saver|do_not_disturb";
/// None: only GLM may know what you mean.
pub fn local(text: &str, name: &str) -> Option<Job> {
    // First: what you want to remember can be any sentence.
    if let Some(t) = remind::wish(text) {
        return remind::split(t, &remind::Now::new()).map(Job::Remind);
    }
    let t = clean(text, name);
    let w: Vec<&str> = t.split(' ').collect();
    // Two wishes in one sentence: GLM reads those.
    if w.iter().any(|w| *w == "and" || *w == "then") {
        return None;
    }
    let m = |p: &str| fits(p, &w);
    let one = |p: &str| fits(p, &w).map(|mut v| v.swap_remove(0));
    if m("show ?me ?the|my desktop").is_some() {
        return Some(Job::Bare);
    }
    if let Some(f) = one(&format!("open|show ?me ?my|the ={FOLDERS} ?folder")) {
        return Some(Job::Folder(f));
    }
    if let Some(t) = one(&format!("open|start|show ?me ?my|the ={TOOLS}")) {
        return Some(Job::Tool(t));
    }
    if let Some(a) = one("=close|minimise|minimize|maximise|maximize ?this|that|the|it ?window") {
        return frame(&a).map(Job::Front);
    }
    if let Some(a) = one("put|move|snap ?this|it|that|the ?window ?to|on ?the =left|right ?side") {
        return frame(&a).map(Job::Front);
    }
    if let Some(a) = one("?go_to|switch_to ?the =next|previous desktop") {
        return Some(Job::Space(a == "next"));
    }
    if let Some(how) = one("?turn ?the volume|sound =up|down")
        .or_else(|| one("turn|make ?it|the ?volume|sound =up|down ?it|the ?volume|sound"))
    {
        return Some(Job::Louder(how == "up"));
    }
    if let Some(how) = one("?make ?it =louder|quieter") {
        return Some(Job::Louder(how == "louder"));
    }
    if let Some(n) = one("?set|turn ?the volume|sound ?up|down ?to|at * ?percent") {
        if let Some(n) = number(&n).filter(|n| *n <= 100) {
            return Some(Job::Volume(n as u8));
        }
    }
    if let Some(a) = one("=mute|unmute ?the ?sound|volume|laptop") {
        return Some(Job::Mute(a == "mute"));
    }
    if let Some(a) = one("?make ?it|the_screen =brighter|darker") {
        return Some(Job::Bright(a == "brighter"));
    }
    if let Some(v) = m(&format!("?turn|switch ?the ={THINGS} =on|off")) {
        return Some(Job::Switch(thing(&v[0])?, v[1] == "on"));
    }
    if let Some(v) = m(&format!("turn|switch =on|off ?the ={THINGS}")) {
        return Some(Job::Switch(thing(&v[1])?, v[0] == "on"));
    }
    if let Some(a) = one("=pause|play|next|previous|skip ?the|this ?song|music|track|video") {
        return music(&a);
    }
    if fits("?start|set ?a|the focus ?time|timer ?for|of *", &w).is_some() {
        if let Some(n) = long(&w).filter(|n| *n > 0) {
            return Some(Job::Focus(n));
        }
    }
    if let Some(n) = quiet(&w).filter(|n| *n > 0) {
        return Some(Job::Focus(n));
    }
    if m("?take|make ?a screenshot").is_some() {
        return Some(Job::Shot);
    }
    if let Some(to) = one("make|turn|convert ?this|it|that ?file ?into|to ?a|an =pdf|mp3|mp4|jpg|png|word ?file") {
        return Some(Job::Convert(to));
    }
    if let Some(x) = one("find|search_for|where_is|where's ?my|the *") {
        return Some(Job::Find(x));
    }
    if m("delete ?this|that|the ?selected file").is_some() {
        return Some(Job::Delete);
    }
    if let Some(a) = one("=lock|sleep|restart|shut_down ?the|my ?laptop|computer|pc") {
        return power(&a).map(Job::Power);
    }
    if m("?change|add|set|enter ?my|the ?quanta key").is_some() {
        return Some(Job::Key);
    }
    let plain = |x: String| {
        let first = x.split(' ').next().unwrap_or("");
        let vague = ["the", "my", "a", "this", "that", "it"].contains(&first);
        (!vague && x.len() > 1 && x.len() < 30).then_some(x)
    };
    if let Some(x) = one("?force end|quit|kill *").and_then(plain) {
        return Some(Job::End(x));
    }
    if let Some(x) = one("close *").and_then(plain) {
        return Some(Job::Close(x));
    }
    one("open|start|launch ?up *").and_then(plain).map(Job::App)
}
/// An answer to "Are you sure?". None: you said something else.
pub fn sure(text: &str) -> Option<bool> {
    let t = clean(text, NAME);
    let is = |all: &[&str]| all.contains(&t.as_str());
    if is(&["yes", "yeah", "yep", "sure", "do it", "yes do it", "go ahead", "confirm", "ok", "okay"]) {
        Some(true)
    } else if is(&["no", "nope", "stop", "cancel", "do not", "don't", "no cancel"]) {
        Some(false)
    } else {
        None
    }
}
/// Which of these names you mean: its place in the list.
pub fn best<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> Option<usize> {
    let q = find::Query::new(name);
    let tight = q.whole.replace(' ', "");
    let fit = |low: &str| {
        // "Whats app" is WhatsApp too.
        let same = low.replace(' ', "") == tight;
        find::score(low, &q).max(if same { 95 } else { 0 })
    };
    all.enumerate()
        .map(|(i, low)| (fit(low), std::cmp::Reverse(low.len()), i))
        .filter(|x| x.0 >= 64)
        .max()
        .map(|x| x.2)
}

// ---- GLM
const HOST: PCWSTR = w!("api.prod.adaptionlabs.ai");
const PATH: &str = "/api/v1/chat/completions";
const RULES: &str = "the voice of a Windows laptop. The user speaks English, and the text comes from speech recognition, so a word can be wrong. Call exactly one tool when one fits what the user wants, also when they only hint at it. Risky tools are safe to call: the laptop asks the user before it does them. When no tool fits, do not call one: answer in";
#[derive(Debug, PartialEq)]
pub enum Reply {
    Do(Job),
    Say(String),
    /// Why there is no answer, and what helps.
    Bad(&'static str, &'static str),
}
fn quote(t: &str) -> String {
    JsonValue::CreateStringValue(&HSTRING::from(t))
        .and_then(|v| v.Stringify())
        .map_or("\"\"".into(), |s| s.to_string())
}
fn question(text: &str, p: &Prefs) -> String {
    let t = unsafe { GetLocalTime() };
    let week = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let rules = format!(
        "You are {}, {RULES} {}. It is {} {}:{:02} now.",
        p.name,
        if p.long { "two or three short sentences" } else { "one short sentence" },
        week[t.wDayOfWeek as usize % 7],
        t.wHour,
        t.wMinute
    );
    format!(
        "{{\"model\":\"glm-5.3-flash\",\"reasoning_effort\":\"low\",\"max_completion_tokens\":600,\"tool_choice\":\"auto\",\"messages\":[{{\"role\":\"system\",\"content\":{}}},{{\"role\":\"user\",\"content\":{}}}],\"tools\":{}}}",
        quote(&rules),
        quote(text),
        include_str!("assist-tools.json")
    )
}
/// What GLM chose, as something Quanta can do. None: it is nothing Quanta knows.
fn job(name: &str, args: &JsonObject) -> Option<Job> {
    let word = |k: &str| {
        let s = args.GetNamedString(&HSTRING::from(k)).ok()?.to_string();
        let s = s.trim().chars().take(120).collect::<String>();
        (!s.is_empty()).then_some(s)
    };
    let count = |k: &str| {
        let k = HSTRING::from(k);
        let text = || args.GetNamedString(&k).ok()?.to_string().parse().ok();
        args.GetNamedNumber(&k).ok().or_else(text).filter(|n: &f64| *n >= 0.0)
    };
    let low = |k: &str| word(k).map(|w| w.to_lowercase());
    Some(match name {
        "open_app" => Job::App(word("name")?),
        "open_folder" => Job::Folder(low("name")?),
        "window" => Job::Front(frame(&low("action")?)?),
        "show_desktop" => Job::Bare,
        "switch_desktop" => Job::Space(low("to")? == "next"),
        "set_volume" => Job::Volume(count("percent")?.min(100.0) as u8),
        "change_volume" => match low("how")?.as_str() {
            "up" => Job::Louder(true),
            "down" => Job::Louder(false),
            "mute" => Job::Mute(true),
            "unmute" => Job::Mute(false),
            _ => return None,
        },
        "change_brightness" => Job::Bright(low("how")? == "up"),
        "switch_setting" => Job::Switch(thing(&low("what")?)?, low("to")? == "on"),
        "music" => music(&low("action")?)?,
        "find_file" => Job::Find(word("words")?),
        "convert_file" => Job::Convert(word("to")?),
        "focus_time" => Job::Focus((count("minutes")? as u64).clamp(1, 600)),
        "screenshot" => Job::Shot,
        "open_tool" => Job::Tool(low("name")?),
        "delete_file" => Job::Delete,
        "end_app" => Job::End(word("name")?),
        "power" => Job::Power(power(&low("action")?)?),
        "remind_me" => {
            let at = remind::when(&word("when")?, &remind::Now::new())?;
            Job::Remind(Due { at, text: word("text").unwrap_or("Reminder".into()) })
        }
        _ => return None,
    })
}
/// The answer, and how much it took: what went in and what came out.
fn read(code: u32, t: &str) -> (Reply, [u64; 2]) {
    let bad = |a, b| (Reply::Bad(a, b), [0, 0]);
    match code {
        200 => {}
        401 | 403 => return bad("Adaption did not accept your key", "Type \"key\" here to put in another one."),
        402 => return bad("No credits left", "Add some on Adaption's site. Simple commands still work."),
        429 => return bad("Too many questions at once", "Wait a moment, then try again."),
        _ => return bad("GLM has a problem right now", "Try again soon. Simple commands still work."),
    }
    let all = || -> Result<(Reply, [u64; 2])> {
        let j = JsonObject::Parse(&HSTRING::from(t))?;
        let used = j.GetNamedObject(h!("usage")).ok();
        let used = |k| used.as_ref().and_then(|u| u.GetNamedNumber(k).ok()).unwrap_or(0.0) as u64;
        let used = [used(h!("prompt_tokens")), used(h!("completion_tokens"))];
        let m = j.GetNamedArray(h!("choices"))?.GetObjectAt(0)?;
        let m = m.GetNamedObject(h!("message"))?;
        if let Ok(c) = m.GetNamedArray(h!("tool_calls")).and_then(|c| c.GetObjectAt(0)) {
            let f = c.GetNamedObject(h!("function"))?;
            let args = f.GetNamedString(h!("arguments")).unwrap_or_default();
            let args = JsonObject::Parse(&args).or_else(|_| JsonObject::new())?;
            if let Some(j) = job(&f.GetNamedString(h!("name"))?.to_string(), &args) {
                return Ok((Reply::Do(j), used));
            }
        }
        let say = m.GetNamedString(h!("content")).unwrap_or_default().to_string();
        let say = say.split_whitespace().collect::<Vec<_>>().join(" ").replace("**", "");
        let say: String = say.chars().take(400).collect();
        if say.is_empty() {
            return Ok((Reply::Bad("I did not understand that", "Say it in other words."), used));
        }
        Ok((Reply::Say(say), used))
    };
    all().unwrap_or_else(|_| bad("GLM gave a strange answer", "Try it once more."))
}
/// `tell` gets `message` when the answer is there.
pub fn ask(key: String, text: String, p: Prefs, tell: isize, message: u32) -> Receiver<(Reply, [u64; 2])> {
    let (to, from) = channel();
    thread::spawn(move || {
        let head = format!("Content-Type: application/json\r\nAuthorization: Bearer {key}\r\n");
        let got = weather::send(HOST, PATH, Some((&head, question(&text, &p).as_bytes())), 1 << 20, 20_000);
        let r = match got {
            Some((code, b)) => read(code, &String::from_utf8_lossy(&b)),
            None => (Reply::Bad("GLM did not answer", "Are you online? Simple commands work without it."), [0, 0]),
        };
        let _ = to.send(r);
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
    });
    from
}

// ---- Your key, and what you used
const KEY: &str = "assist.key";
const USED: &str = "assist.txt";
/// Windows locks it for you: another account or another laptop can not open the file.
pub fn key() -> Option<String> {
    let b = std::fs::read(safety::mine().join(KEY)).ok()?;
    String::from_utf8(clips::unlock(&b).ok()?).ok()
}
pub fn save_key(k: &str) -> bool {
    clips::lock(k.as_bytes())
        .is_ok_and(|b| bits::save_to(&safety::mine().join(KEY), b).is_ok())
}
pub fn is_key(k: &str) -> bool {
    k.len() >= 16 && k.len() <= 400 && k.bytes().all(|b| b.is_ascii_graphic())
}
/// How long ago your key was saved is told by its file.
pub fn key_file() -> std::path::PathBuf {
    safety::mine().join(KEY)
}
/// One day: how many questions, what went in and came out, and how much the laptop did by itself.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Use {
    pub day: String,
    pub n: [u64; 4],
}
impl Use {
    /// In dollars. The price of glm-5.3-flash at Adaption, for a million parts of words in and out.
    pub fn cost(&self) -> f64 {
        (self.n[1] as f64 * 0.15 + self.n[2] as f64 * 0.5) / 1e6
    }
}
pub fn uses() -> Vec<Use> {
    parse(&bits::load(USED).unwrap_or_default())
}
fn parse(t: &str) -> Vec<Use> {
    let one = |l: &str| {
        let mut w = l.split('\t');
        let day = w.next().filter(|d| d.len() == 10)?.to_string();
        let mut n = [0; 4];
        n.iter_mut().zip(w).for_each(|(n, w)| *n = w.parse().unwrap_or(0));
        Some(Use { day, n })
    };
    t.lines().filter_map(one).collect()
}
/// What GLM cost since the first of this month.
pub fn month() -> f64 {
    let m = today();
    uses().iter().filter(|u| u.day[..7] == m[..7]).map(Use::cost).sum()
}
fn add(old: &str, day: &str, new: [u64; 4]) -> String {
    let mut all: Vec<String> = old.lines().map(String::from).collect();
    let mut now = new;
    if let Some(l) = all.pop_if(|l| l.split('\t').next() == Some(day)) {
        for (n, was) in now.iter_mut().zip(l.split('\t').skip(1)) {
            *n += was.parse().unwrap_or(0)
        }
    }
    all.push(format!("{day}\t{}\t{}\t{}\t{}", now[0], now[1], now[2], now[3]));
    all.join("\n")
}
pub fn today() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}
/// GLM answered.
pub fn used([a, b]: [u64; 2]) {
    count([1, a, b, 0])
}
/// The laptop understood it by itself.
pub fn free() {
    count([0, 0, 0, 1])
}
fn count(n: [u64; 4]) {
    let _ = bits::save(USED, &add(&bits::load(USED).unwrap_or_default(), &today(), n));
}

// ---- How you want it, set in tune.rs
pub const NAME: &str = "Quanta";
#[derive(Clone, PartialEq, Debug)]
pub struct Prefs {
    pub name: String,
    /// The letter you hold with the Windows key.
    pub talk: char,
    pub long: bool,
    pub glm: bool,
    pub history: bool,
    /// Dollars in a month.
    pub limit: u32,
}
const PREFS: &str = "assist-set.txt";
impl Prefs {
    fn parse(t: &str) -> Prefs {
        let mut p = Prefs { name: NAME.into(), talk: 'Q', long: false, glm: true, history: false, limit: 2 };
        for l in t.lines() {
            match l.split('\t').collect::<Vec<_>>()[..] {
                ["name", n] if !n.trim().is_empty() => p.name = n.trim().into(),
                ["talk", k] => p.talk = k.chars().next().filter(|c| crate::keys::free(*c)).unwrap_or('Q'),
                ["long"] => p.long = true,
                ["no glm"] => p.glm = false,
                ["history"] => p.history = true,
                ["limit", n] => p.limit = n.parse().unwrap_or(2).clamp(1, 50),
                _ => {}
            }
        }
        p
    }
    fn text(&self) -> String {
        let mut t = format!("name\t{}\ntalk\t{}\nlimit\t{}\n", self.name, self.talk, self.limit);
        for (on, w) in [(self.long, "long"), (!self.glm, "no glm"), (self.history, "history")] {
            if on {
                t += &format!("{w}\n")
            }
        }
        t
    }
    pub fn load() -> Prefs {
        Self::parse(&bits::load(PREFS).unwrap_or_default())
    }
    pub fn save(&self) -> bool {
        bits::save(PREFS, &self.text()).is_ok()
    }
}

// ---- What you asked before, locked like your key
const PAST: &str = "assist-past.bin";
const KEPT: usize = 300;
pub fn past() -> Vec<(u64, String, String)> {
    let old = clips::now().saturating_sub(30 * 86_400_000);
    let t = clips::read(&safety::mine().join(PAST)).unwrap_or_default();
    let one = |l: &str| {
        let mut w = l.splitn(3, '\t');
        let at = w.next()?.parse().ok().filter(|t| *t > old)?;
        Some((at, w.next()?.into(), w.next()?.into()))
    };
    String::from_utf8(t).unwrap_or_default().lines().filter_map(one).collect()
}
pub fn remember(asked: &str, answer: &str) {
    let flat = |t: &str| t.replace(['\t', '\n', '\r'], " ");
    let mut all = past();
    all.push((clips::now(), flat(asked), flat(answer)));
    let from = all.len().saturating_sub(KEPT);
    let t: Vec<String> = all[from..].iter().map(|(t, a, b)| format!("{t}\t{a}\t{b}")).collect();
    let _ = clips::write(&safety::mine().join(PAST), t.join("\n").as_bytes());
}
pub fn forget_past() -> bool {
    let f = safety::mine().join(PAST);
    !f.exists() || std::fs::remove_file(f).is_ok()
}

// ---- What the notch shows
/// Its buttons: Act::Do(ASSIST, ...)
pub const ASSIST: u8 = 230;
pub const NO: Act = Act::Do(ASSIST, 0);
pub const YES: Act = Act::Do(ASSIST, 1);
pub const FIELD: Act = Act::Do(ASSIST, 2);
pub const ADD: Act = Act::Do(ASSIST, 3);
pub const LATER: Act = Act::Do(ASSIST, 4);
pub const DONE: Act = Act::Do(ASSIST, 5);
pub const LOGO: &str = "M12.02 17.43A7.7 7.7 0 1 1 17.43 12.02A3.85 3.85 0 0 0 16.2 11.36A5.33 5.33 0 1 0 11.36 16.2A3.85 3.85 0 0 0 12.02 17.43Z";
const LOCK: &str = "M6.6 9V6.8a3.4 3.4 0 0 1 6.8 0V9M5.4 9h9.2v7.4H5.4zM10 12v1.8";
const ORB: f32 = 56.0;
const SIDE: f32 = 18.0;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Is {
    Listen,
    Think,
    Done,
    Ask,
    Type,
    /// The box for your key.
    Key,
    Trouble,
    /// A reminder whose time has come. It takes no keyboard: you may be typing.
    Due,
}
pub struct Assist {
    pub is: Is,
    /// The small line above, the main one, and the small line under it.
    pub said: String,
    pub main: String,
    pub note: String,
    /// The word on the button that does it.
    pub yes: String,
    pub text: bits::Text,
    pub loud: f32,
    /// Since when it shows this.
    pub since: Instant,
    pub until: Option<Instant>,
    pub sel: Act,
}
impl Assist {
    pub fn new(is: Is) -> Assist {
        Assist {
            is,
            said: String::new(),
            main: String::new(),
            note: String::new(),
            yes: String::new(),
            text: bits::Text::empty(400),
            loud: 0.0,
            since: Instant::now(),
            until: None,
            sel: NO,
        }
    }
    pub fn show(&mut self, is: Is, main: &str, note: &str) {
        self.is = is;
        self.main = main.into();
        self.note = note.into();
        self.since = Instant::now();
        self.sel = NO;
        // Long enough to read it.
        let read = 2600 + 45 * (main.len() + note.len()) as u64;
        self.until = match is {
            Is::Done => Some(Duration::from_millis(if note.is_empty() && main.len() < 40 { 2600 } else { read })),
            Is::Trouble => Some(Duration::from_millis(read + 1500)),
            Is::Ask => Some(Duration::from_secs(20)),
            _ => None,
        }
        .map(|d| Instant::now() + d)
    }
    pub fn types(&self) -> bool {
        matches!(self.is, Is::Type | Is::Key)
    }
    fn button(&self) -> bool {
        matches!(self.is, Is::Ask | Is::Trouble | Is::Due) && !self.yes.is_empty()
    }
    /// How wide the words are, and how high.
    fn room(&self, g: &Gfx) -> (f32, f32) {
        if self.types() {
            let more = if self.is == Is::Key { 48.0 } else { 0.0 };
            return (324.0, 42.0 + more);
        }
        let w = [(&self.said, 12.5), (&self.main, 16.0), (&self.note, 12.5)]
            .map(|(t, s)| g.width(t, s, 400) + 2.0)
            .into_iter()
            .fold(96.0, f32::max)
            .min(364.0);
        let mut h = 0.0;
        for (t, s, gap) in [(&self.said, 12.5, 3.0), (&self.main, 16.0, 0.0), (&self.note, 12.5, 2.0)] {
            if !t.is_empty() {
                h += g.words(t, 0.0, 0.0, w, s, 400, (0, 0.0)) + gap
            }
        }
        if self.button() {
            h += 50.0
        }
        (if self.button() { w.max(if self.is == Is::Due { 210.0 } else { 200.0 }) } else { w }, h)
    }
    pub fn size(&self, g: &Gfx) -> (f32, f32) {
        let (w, h) = self.room(g);
        ((SIDE + ORB + SIDE + w + 24.0).ceil(), (32.0 + h.max(ORB)).ceil())
    }
    /// The logo is alive: its green dot grows with your voice, runs round the ring while GLM is asked, is hollow when Quanta asks you something, and grey when it did not work.
    fn orb(&self, p: &mut Page, x: f32, y: f32) {
        let (g, k) = (p.g, ORB / 16.4);
        let ears = p.flow.at("orb".into(), (self.is == Is::Listen) as u8 as f32, 200.0);
        let ears = ease([0.2, 0.0, 0.0, 1.0], ears);
        let turn = if self.is == Is::Think {
            let t = self.since.elapsed().as_millis() as f32 / if p.flow.still { 4000.0 } else { 1100.0 };
            t.fract() * std::f32::consts::TAU
        } else {
            0.0
        };
        let (s, c) = turn.sin_cos();
        let m = windows_numerics::Matrix3x2 { M11: c * k, M12: s * k, M21: -s * k, M22: c * k, M31: x, M32: y };
        g.with(m, || {
            if ears > 0.0 {
                g.ring(0.0, 0.0, 7.2, 1.0, (INK, ears))
            }
            if ears < 1.0 {
                g.icon(LOGO, 0.0, 0.0, 20.0, 0.0, (INK, 1.0 - ears), true)
            }
            let (at, r) = (5.03 * (1.0 - ears), 2.67 * (1.0 + ears * (0.12 + 0.95 * self.loud)));
            match self.is {
                Is::Ask => {
                    g.dot(at, at, r + 0.55, (GREEN, 1.0));
                    g.dot(at, at, r - 0.55, (PANEL, 1.0))
                }
                Is::Trouble => g.dot(at, at, r, (REST, 1.0)),
                _ => g.dot(at, at, r, (GREEN, 1.0)),
            }
        })
    }
    pub fn paint(&self, p: &mut Page, r: Rect) {
        let g = p.g;
        let (w, h) = self.room(g);
        self.orb(p, r.x + SIDE + ORB / 2.0, r.y + 16.0 + if h > 80.0 { ORB } else { h.max(ORB) } / 2.0);
        let x = r.x + SIDE + ORB + SIDE;
        let mut y = r.y + 16.0 + (ORB - h).max(0.0) / 2.0;
        if self.types() {
            return self.field(p, Rect::new(x, y, w, 42.0));
        }
        // New words come softly. The logo stays where it is.
        let fresh = crate::notch::fades(self.since, p.flow.still);
        for (t, s, c, over, under) in [
            (&self.said, 12.5, DIM, 0.0, 3.0),
            (&self.main, 16.0, INK, 0.0, 0.0),
            (&self.note, 12.5, DIM, 2.0, 0.0),
        ] {
            if !t.is_empty() {
                y += over + g.words(t, x, y + over, w, s, 400, (c, fresh)) + under
            }
        }
        if self.button() {
            let (ask, y) = (self.is == Is::Ask, y + 14.0);
            let long = g.width(&self.yes, 13.5, 400) + 32.0;
            let (no, yes) = (Rect::new(x, y, 76.0, 36.0), Rect::new(x + 84.0, y, long, 36.0));
            if self.is == Is::Due {
                p.button(LATER, Rect::new(x, y, 122.0, 36.0), "In 10 minutes", false);
                p.button(DONE, Rect::new(x + 130.0, y, long, 36.0), &self.yes, true)
            } else if ask {
                p.button(NO, no, "Cancel", false);
                p.button(YES, yes, &self.yes, true);
                let on = if self.sel == YES { yes } else { no };
                g.frame(Rect::new(on.x - 3.0, on.y - 3.0, on.w + 6.0, on.h + 6.0), 14.0, 1.5, (WHITE, 0.6))
            } else {
                p.button(ADD, Rect::new(x, y, long, 36.0), &self.yes, true)
            }
        }
    }
    fn field(&self, p: &mut Page, r: Rect) {
        let (g, key) = (p.g, self.is == Is::Key);
        let name = if key { "Your key from Adaption Labs" } else { "Type what you want" };
        p.item(FIELD, r, name, if key { Kind::Field } else { Kind::Text });
        g.pill(r, 12.0, (0x1B1F20, 1.0));
        g.frame(r, 12.0, 1.0, (WHITE, 0.4));
        let b = self.inside(r);
        if self.text.s.is_empty() {
            g.text(name, b, 14.5, 400, Align::Left, (REST, 1.0))
        }
        if key {
            // Nobody who looks at your screen can read it.
            let dots = "\u{2022}".repeat(self.text.s.chars().count().min(40));
            bits::Text::new(&dots, 40).paint(g, b, 14.5, 400, true, GREEN);
            let note = if self.note.is_empty() {
                "It stays locked on this laptop. You make one on adaptionlabs.ai, under Settings, API keys."
            } else {
                &self.note
            };
            g.words(note, r.x, r.y + 48.0, r.w, 12.5, 400, (DIM, 1.0));
            return;
        }
        self.text.paint(g, b, 14.5, 400, true, GREEN);
        let k = Rect::new(r.x + r.w - 38.0, r.y + 4.0, 34.0, 34.0);
        let l = p.item(ADD, k, "Your key for GLM", Kind::Button);
        p.light(k, 9.0, l);
        let (x, y) = k.mid();
        g.icon(LOCK, x, y, 17.0, 1.5, (mix(REST, WHITE, l), 1.0), false)
    }
    pub fn inside(&self, r: Rect) -> Rect {
        let end = if self.is == Is::Key { 26.0 } else { 56.0 };
        Rect::new(r.x + 13.0, r.y, r.w - end, r.h)
    }
    /// It waits for an answer from the keyboard.
    pub fn holds(&self) -> bool {
        self.types() || self.button() && self.is != Is::Due
    }
    /// When it has to be drawn again.
    pub fn wake(&self) -> Option<Instant> {
        let next = |n| Some(Instant::now() + Duration::from_millis(n));
        match self.is {
            Is::Think => next(12),
            Is::Type => Some(self.text.blink()),
            Is::Key => next(500),
            _ => self.until,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_sentences() {
        let s = |t: &str| t.to_string();
        for (t, j) in [
            ("Open Chrome.", Job::App(s("chrome"))),
            ("Hey Quanta, please open Visual Studio Code.", Job::App(s("visual studio code"))),
            ("Open my Downloads folder.", Job::Folder(s("downloads"))),
            ("Open download folder", Job::Folder(s("download"))),
            ("Volume thirty percent.", Job::Volume(30)),
            ("Set the volume to 45%", Job::Volume(45)),
            ("Turn the volume down to twenty-five", Job::Volume(25)),
            ("Volume a hundred", Job::Volume(100)),
            ("Turn it up", Job::Louder(true)),
            ("Turn down the volume.", Job::Louder(false)),
            ("Make it louder", Job::Louder(true)),
            ("Mute the sound", Job::Mute(true)),
            ("Put this window on the left.", Job::Front(Frame::Left)),
            ("Maximize this window", Job::Front(Frame::Full)),
            ("Close this window.", Job::Front(Frame::Close)),
            ("Close Chrome.", Job::Close(s("chrome"))),
            ("Focus for twenty five minutes.", Job::Focus(25)),
            ("Start a focus timer for 45 minutes", Job::Focus(45)),
            ("Focus for half an hour", Job::Focus(30)),
            ("I need one hour without interruptions.", Job::Focus(60)),
            ("Give me 10 minutes with no notifications", Job::Focus(10)),
            ("Take a screenshot.", Job::Shot),
            ("Turn on the night light.", Job::Switch(Thing::Night, true)),
            ("Wi-Fi off", Job::Switch(Thing::Wifi, false)),
            ("Turn off Wi Fi", Job::Switch(Thing::Wifi, false)),
            ("Turn do not disturb on", Job::Switch(Thing::Calm, true)),
            ("Next song.", Job::Next(true)),
            ("Pause the music", Job::Play(false)),
            ("Next desktop", Job::Space(true)),
            ("Show me the desktop.", Job::Bare),
            ("Make this a PDF.", Job::Convert(s("pdf"))),
            ("Find my chemistry assignment", Job::Find(s("chemistry assignment"))),
            ("Shut down the laptop.", Job::Power(Power::Off)),
            ("Delete this file", Job::Delete),
            ("Kill notepad", Job::End(s("notepad"))),
            ("Open the task manager", Job::Tool(s("task manager"))),
            ("Show me the teleprompter", Job::Tool(s("teleprompter"))),
            ("Open Quanta voice", Job::Tool(s("quanta voice"))),
            ("Change my key", Job::Key),
        ] {
            assert_eq!(local(t, NAME), Some(j), "{t}")
        }
        // Only GLM can know these.
        for t in [
            "It's too loud in here.",
            "My eyes hurt, it's too bright.",
            "Where did I save my chemistry assignment?",
            "Notepad is frozen, get rid of it.",
            "What is the capital of Japan?",
            "Open Chrome and play some music",
            "Open the thing from yesterday",
            "Volume two hundred percent",
            "",
        ] {
            assert_eq!(local(t, NAME), None, "{t}")
        }
        assert_eq!(local("Hey Nova, open Chrome", "Nova"), Some(Job::App(s("chrome"))));
        let Some(Job::Remind(d)) = local("Remind me in 10 minutes to feed the cat and the dog.", NAME) else {
            panic!()
        };
        assert_eq!(d.text, "Feed the cat and the dog");
        assert_eq!((sure("Yes."), sure("No, cancel."), sure("Open Chrome")), (Some(true), Some(false), None))
    }
    #[test]
    fn numbers() {
        for (t, n) in [("7", 7), ("30%", 30), ("ninety", 90), ("twenty five", 25), ("one hundred", 100), ("fifteen", 15), ("zero", 0)] {
            assert_eq!(number(t), Some(n), "{t}")
        }
        assert_eq!((number("twenty ten"), number("chrome"), number("five twenty")), (None, None, None))
    }
    #[test]
    fn names_you_say() {
        let all = ["google chrome", "chrome remote desktop", "whatsapp", "word", "wordpad", "visual studio code"];
        let b = |n: &str| best(n, all.into_iter()).map(|i| all[i]);
        assert_eq!(b("chrome"), Some("chrome remote desktop"));
        assert_eq!((b("google chrome"), b("whats app"), b("Word")), (Some("google chrome"), Some("whatsapp"), Some("word")));
        assert_eq!((b("vs code studio"), b("spotify"), b("")), (None, None, None))
    }
    #[test]
    fn answers_of_glm() {
        let call = |n: &str, a: &str| {
            let t = format!(r#"{{"choices":[{{"index":0,"message":{{"role":"assistant","content":null,"tool_calls":[{{"id":"1","type":"function","function":{{"name":"{n}","arguments":{}}}}}]}}}}],"usage":{{"prompt_tokens":1420,"completion_tokens":13}}}}"#, quote(a));
            read(200, &t)
        };
        assert_eq!(call("change_volume", r#"{"how": "down"}"#), (Reply::Do(Job::Louder(false)), [1420, 13]));
        assert_eq!(call("set_volume", r#"{"percent": "300"}"#).0, Reply::Do(Job::Volume(100)));
        assert_eq!(call("focus_time", r#"{"minutes": 60}"#).0, Reply::Do(Job::Focus(60)));
        assert_eq!(call("power", r#"{"action": "shut down"}"#).0, Reply::Do(Job::Power(Power::Off)));
        let due = call("remind_me", r#"{"text": "Call home", "when": "in 5 minutes"}"#).0;
        assert!(matches!(due, Reply::Do(Job::Remind(d)) if d.text == "Call home" && d.at > clips::now() + 290_000));
        assert!(matches!(call("remind_me", r#"{"text": "x", "when": "some day"}"#).0, Reply::Bad(..)));
        // Something Quanta does not know is never done.
        assert!(matches!(call("format_disk", "{}").0, Reply::Bad(..)));
        assert!(matches!(call("power", r#"{"action": "explode"}"#).0, Reply::Bad(..)));
        let say = r#"{"choices":[{"message":{"content":" Tokyo.\n"}}]}"#;
        assert_eq!(read(200, say), (Reply::Say("Tokyo.".into()), [0, 0]));
        for (code, t) in [(401, "{}"), (402, ""), (500, ""), (200, "<html>")] {
            assert!(matches!(read(code, t).0, Reply::Bad(..)))
        }
        // What is sent is good JSON, also with quotes in it.
        let q = JsonObject::Parse(&HSTRING::from(question("say \"hi\"\n", &Prefs::parse("")))).unwrap();
        assert_eq!(q.GetNamedArray(h!("tools")).unwrap().Size().unwrap(), 19);
        let m = q.GetNamedArray(h!("messages")).unwrap().GetObjectAt(1).unwrap();
        assert_eq!(m.GetNamedString(h!("content")).unwrap().to_string(), "say \"hi\"\n")
    }
    #[test]
    fn how_you_want_it() {
        let p = Prefs::parse("name\tNova\ntalk\tJ\nlong\nno glm\nhistory\nlimit\t7\n");
        assert_eq!(Prefs::parse(&p.text()), p);
        assert!(p.name == "Nova" && p.talk == 'J' && p.long && !p.glm && p.history && p.limit == 7);
        // Windows needs Win+L itself.
        assert_eq!(Prefs::parse("talk\tL\nname\t \nlimit\t900"), Prefs { limit: 50, ..Prefs::parse("") })
    }
    #[test]
    fn counts_what_you_use() {
        let a = add("", "2026-12-28", [1, 1400, 13, 0]);
        assert_eq!(a, "2026-12-28\t1\t1400\t13\t0");
        let b = add(&add(&a, "2026-12-28", [1, 1500, 20, 0]), "2026-12-28", [0, 0, 0, 1]);
        assert_eq!(b, "2026-12-28\t2\t2900\t33\t1");
        assert_eq!(add(&b, "2026-12-29", [1, 1, 1, 0]).lines().count(), 2);
        // Older files have no last number.
        let u = &parse("2026-12-28\t2\t1000000\t1000000\nbroken")[..];
        assert!(u.len() == 1 && u[0].n[3] == 0 && (u[0].cost() - 0.65).abs() < 1e-9);
        assert!(is_key("sk-0123456789abcdef") && !is_key("short") && !is_key("a key with spaces in it"))
    }
}
