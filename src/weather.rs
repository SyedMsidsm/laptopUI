//! The weather in your city, from Open-Meteo. Only the city you typed and its place are sent, nothing else about you.
//! It has its own thread, because the internet can be slow.
use crate::gfx::rtl;
use std::{
    ffi::c_void,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::Duration,
};
use windows::{
    Data::Json::*,
    Win32::{Foundation::*, Networking::WinHttp::*, UI::WindowsAndMessaging::PostMessageW},
    core::*,
};

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub land: String,
    pub lat: f64,
    pub lon: f64,
}
impl City {
    pub fn new(name: &str, land: &str, lat: f64, lon: f64) -> Option<City> {
        // It is one line in the settings file.
        let clean = |s: &str| {
            let s = s.replace(char::is_control, " ");
            s.trim().chars().take(80).collect::<String>()
        };
        let near = |v: f64| (v * 100.0).round() / 100.0;
        let c = City {
            name: clean(name),
            land: clean(land),
            lat: near(lat),
            lon: near(lon),
        };
        (!c.name.is_empty() && lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some(c)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    pub warm: i32,
    code: u8,
    day: bool,
    /// Today and the next days, as far as the service knows them.
    pub days: [Option<Day>; 5],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    /// Days since 1 January 1970, in your city.
    pub day: i64,
    code: u8,
    pub high: i32,
    pub low: i32,
    /// Seconds since 1970.
    pub rise: i64,
    pub set: i64,
}
impl Day {
    pub fn icon(&self) -> &'static str {
        look(self.code, true).0
    }
}
const SUN: &str = "M10 6.4a3.6 3.6 0 1 0 0 7.2a3.6 3.6 0 1 0 0-7.2zM10 1.8v1.4M10 16.8v1.4M1.8 10h1.4M16.8 10h1.4M4.2 4.2l1 1M14.8 14.8l1 1M4.2 15.8l1-1M14.8 5.2l1-1";
const MOON: &str = "M16.4 12.4A7 7 0 1 1 8 3.4a5.6 5.6 0 0 0 8.4 9z";
const CLOUD: &str =
    "M5.8 15.6h8.6a3.4 3.4 0 0 0 .5-6.8A5 5 0 0 0 5.300 8.400a3.650 3.650 0 0 0 .5 7.200z";
const FOG: &str = "M3 6.200h14M4.800 10h10.400M3 13.800h14";
const RAIN: &str = "M5.8 12.6h8.6a3.4 3.4 0 0 0 .5-6.8A5 5 0 0 0 5.300 5.400a3.650 3.650 0 0 0 .5 7.200zM6.800 15.400l-.8 2M10.400 15.400l-.8 2M14 15.400l-.8 2";
const SNOW: &str = "M10 2.200v15.600M3.250 6.100l13.500 7.800M3.250 13.900l13.500-7.800M7.800 3.400l2.200 2 2.200-2M7.800 16.600l2.200-2 2.200 2";
const STORM: &str = "M5.8 12.6h8.6a3.4 3.4 0 0 0 .5-6.8A5 5 0 0 0 5.300 5.400a3.650 3.650 0 0 0 .5 7.200zM10.600 10.200l-2.200 3.600h3.200l-2.200 3.800";
/// The numbers are those of the World Meteorological Organization.
fn look(code: u8, day: bool) -> (&'static str, &'static str) {
    match code {
        0 | 1 => (if day { SUN } else { MOON }, "clear"),
        2 => (CLOUD, "partly cloudy"),
        3 => (CLOUD, "cloudy"),
        45 | 48 => (FOG, "foggy"),
        51..=57 => (RAIN, "drizzle"),
        61..=67 | 80..=82 => (RAIN, "rain"),
        71..=77 | 85 | 86 => (SNOW, "snow"),
        95..=99 => (STORM, "thunderstorm"),
        _ => (CLOUD, "cloudy"),
    }
}
/// The sun or the moon on its way over the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub sun: bool,
    /// How much of it is done, 0 to 1.
    pub part: f32,
    /// When it came and when it goes, in seconds since 1970.
    pub from: i64,
    pub to: i64,
}
impl Now {
    pub fn way(&self, now: i64) -> Option<Way> {
        let mut last = None;
        // Far in the north there are days without a sunrise.
        for d in self.days.iter().flatten().filter(|d| d.rise > 0 && d.set > d.rise) {
            let (sun, from, to) = match now {
                n if n < d.rise => (false, last.unwrap_or(d.set - 86400), d.rise),
                n if n < d.set => (true, d.rise, d.set),
                _ => {
                    last = Some(d.set);
                    continue;
                }
            };
            let part = ((now - from) as f32 / (to - from).max(1) as f32).clamp(0.0, 1.0);
            return Some(Way { sun, part, from, to });
        }
        None
    }
    fn look(&self) -> (&'static str, &'static str) {
        look(self.code, self.day)
    }
    pub fn icon(&self) -> &'static str {
        self.look().0
    }
    pub fn words(&self) -> String {
        format!("{}° and {}", self.warm, self.look().1)
    }
}

pub enum Ask {
    /// Cities with a name like this. The number comes back with the answer.
    Find(u32, String),
    Look(City),
}
pub enum News {
    /// None: no answer from the internet.
    Found(u32, Option<Vec<City>>),
    Now(City, Option<Now>),
}
pub struct Weather {
    ask: Sender<Ask>,
    pub news: Receiver<News>,
}
impl Weather {
    pub fn new(tell: isize, message: u32) -> Weather {
        let (ask, asked) = channel();
        let (say, news) = channel();
        thread::spawn(move || work(asked, say, tell, message));
        Weather { ask, news }
    }
    pub fn ask(&self, a: Ask) {
        let _ = self.ask.send(a);
    }
}
fn work(asked: Receiver<Ask>, say: Sender<News>, tell: isize, message: u32) {
    while let Ok(first) = asked.recv() {
        let (mut words, mut place) = (None, None);
        let mut next = Some(first);
        // While you type, only the last word goes out.
        while let Some(a) = next {
            match a {
                Ask::Find(n, w) => words = Some((n, w)),
                Ask::Look(c) => place = Some(c),
            }
            next = words
                .is_some()
                .then(|| asked.recv_timeout(Duration::from_millis(300)).ok())
                .flatten()
        }
        let found = words.map(|(n, w)| News::Found(n, find(&w)));
        let now = place.map(|c| {
            let n = now(&c);
            News::Now(c, n)
        });
        for n in [found, now].into_iter().flatten() {
            let _ = say.send(n);
        }
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
    }
}
fn escape(t: &str) -> String {
    t.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
fn find(name: &str) -> Option<Vec<City>> {
    // The service knows a name only in the language you ask in.
    let lang = if rtl(name) { "ur" } else { "en" };
    let t = get(
        w!("geocoding-api.open-meteo.com"),
        &format!(
            "/v1/search?name={}&count=4&language={lang}&format=json",
            escape(name)
        ),
    )?;
    cities(&t)
}
fn cities(t: &str) -> Option<Vec<City>> {
    let j = JsonObject::Parse(&HSTRING::from(t)).ok()?;
    // Without this list there is no such city.
    let Ok(all) = j.GetNamedArray(h!("results")) else {
        return Some(vec![]);
    };
    let mut v: Vec<City> = vec![];
    for i in 0..all.Size().ok()? {
        let Ok(c) = all.GetObjectAt(i) else { continue };
        let word = |k: &HSTRING| {
            c.GetNamedString(k)
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        let (land, part) = (word(h!("country")), word(h!("admin1")));
        // Two cities can have the same name.
        let land = match (part.is_empty() || part == word(h!("name")), land.is_empty()) {
            (false, false) => format!("{part}, {land}"),
            (false, true) => part,
            _ => land,
        };
        if let (Ok(lat), Ok(lon)) = (
            c.GetNamedNumber(h!("latitude")),
            c.GetNamedNumber(h!("longitude")),
        ) {
            v.extend(City::new(&word(h!("name")), &land, lat, lon))
        }
    }
    Some(v)
}
fn now(c: &City) -> Option<Now> {
    let t = get(
        w!("api.open-meteo.com"),
        &format!(
            "/v1/forecast?latitude={}&longitude={}&current=temperature_2m,weather_code,is_day\
            &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset\
            &forecast_days=5&timezone=auto&timeformat=unixtime",
            c.lat, c.lon
        ),
    )?;
    read(&t)
}
pub fn read(t: &str) -> Option<Now> {
    let j = JsonObject::Parse(&HSTRING::from(t)).ok()?;
    let c = j.GetNamedObject(h!("current")).ok()?;
    let n = |k: &HSTRING| c.GetNamedNumber(k).ok();
    let warm = n(h!("temperature_2m")).filter(|t| t.abs() < 100.0)?;
    Some(Now {
        warm: warm.round() as i32,
        code: n(h!("weather_code"))? as u8,
        day: n(h!("is_day")) != Some(0.0),
        days: std::array::from_fn(|i| day(&j, i as u32)),
    })
}
fn day(j: &JsonObject, i: u32) -> Option<Day> {
    let all = j.GetNamedObject(h!("daily")).ok()?;
    let n = |k: &HSTRING| all.GetNamedArray(k).ok()?.GetNumberAt(i).ok();
    let warm = |k| n(k).filter(|t| t.abs() < 100.0).map(|t| t.round() as i32);
    let shift = j.GetNamedNumber(h!("utc_offset_seconds")).unwrap_or(0.0);
    Some(Day {
        day: (n(h!("time"))? + shift).div_euclid(86400.0) as i64,
        code: n(h!("weather_code"))? as u8,
        high: warm(h!("temperature_2m_max"))?,
        low: warm(h!("temperature_2m_min"))?,
        rise: n(h!("sunrise")).unwrap_or(0.0) as i64,
        set: n(h!("sunset")).unwrap_or(0.0) as i64,
    })
}

/// Closes what WinHTTP gave.
pub(crate) struct Open(pub(crate) *mut c_void);
impl Drop for Open {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}
/// One page. Nothing longer than any answer we ask for.
fn get(host: PCWSTR, path: &str) -> Option<String> {
    String::from_utf8(load(host, path, 1 << 18)?).ok()
}
/// Over a safe connection. None: it did not work, or there are more bytes than `most`.
pub fn load(host: PCWSTR, path: &str, most: usize) -> Option<Vec<u8>> {
    let (code, all) = send(host, path, None, most, 8000)?;
    (code == 200).then_some(all)
}
/// `post`: lines for the head, and what to send. It follows no other address then, so a key in the head goes nowhere else.
/// Gives the answer's number, like 200, and the answer. `wait`: milliseconds.
pub fn send(
    host: PCWSTR,
    path: &str,
    post: Option<(&str, &[u8])>,
    most: usize,
    wait: i32,
) -> Option<(u32, Vec<u8>)> {
    let ok = |h: *mut c_void| (!h.is_null()).then_some(Open(h));
    unsafe {
        let me = ok(WinHttpOpen(
            w!("Quanta"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ))?;
        WinHttpSetTimeouts(me.0, 8000, 8000, wait, wait).ok()?;
        let to = ok(WinHttpConnect(me.0, host, INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let q = ok(WinHttpOpenRequest(
            to.0,
            if post.is_some() { w!("POST") } else { w!("GET") },
            &HSTRING::from(path),
            None,
            None,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        if let Some((head, body)) = post {
            let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
            WinHttpSetOption(Some(q.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&never)).ok()?;
            let head: Vec<u16> = head.encode_utf16().collect();
            let n = body.len() as u32;
            WinHttpSendRequest(q.0, Some(&head), Some(body.as_ptr().cast()), n, n, 0).ok()?;
        } else {
            // Some servers ask whether you have a certificate of your own. Quanta has none, and without this answer Windows gives up.
            let _ = WinHttpSetOption(Some(q.0), WINHTTP_OPTION_CLIENT_CERT_CONTEXT, None);
            // Packed pages travel ten times faster. Only gzip: Open-Meteo's other way of packing is one that Windows cannot open.
            let _ = WinHttpSetOption(Some(q.0), WINHTTP_OPTION_DECOMPRESSION, Some(&WINHTTP_DECOMPRESSION_FLAG_GZIP.to_ne_bytes()));
            WinHttpSendRequest(q.0, None, None, 0, 0, 0).ok()?;
        }
        WinHttpReceiveResponse(q.0, std::ptr::null_mut()).ok()?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(
            q.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some((&raw mut code).cast()),
            &mut n,
            std::ptr::null_mut(),
        )
        .ok()?;
        let mut all = vec![];
        let mut b = [0u8; 8192];
        loop {
            let mut n = 0;
            WinHttpReadData(q.0, b.as_mut_ptr().cast(), b.len() as u32, &mut n).ok()?;
            if n == 0 {
                return Some((code, all));
            }
            all.extend(&b[..n as usize]);
            if all.len() > most {
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers() {
        let t = r#"{"results":[{"name":"London","latitude":51.50853,"longitude":-0.12574,"country":"United Kingdom","admin1":"England"},{"name":"X","latitude":95,"longitude":0},{"name":"Bir","latitude":1}]}"#;
        let v = cities(t).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(
            (v[0].land.as_str(), v[0].lat, v[0].lon),
            ("England, United Kingdom", 51.51, -0.13)
        );
        assert_eq!(cities("{\"generationtime_ms\":0.2}"), Some(vec![]));
        assert_eq!(cities("<html>"), None);
        let n = read(r#"{"current":{"temperature_2m":-0.4,"weather_code":3,"is_day":0}}"#).unwrap();
        assert_eq!(n.words(), "0° and cloudy");
        assert_eq!(
            read(r#"{"current":{"temperature_2m":13.6,"weather_code":0,"is_day":0}}"#)
                .unwrap()
                .icon(),
            MOON
        );
        assert_eq!(read("{}"), None);
        assert_eq!(n.days, [None; 5]);
        assert_eq!(escape("New York&x="), "New%20York%26x%3D")
    }
    /// By hand, with the real internet: each service that the shared loader asks packs its answers in its own way.
    #[test]
    #[ignore]
    fn looks_at_the_real_weather() {
        let c = City::new("London", "", 51.5, -0.12).unwrap();
        let n = now(&c).unwrap();
        println!("{} degrees, {} days", n.warm, n.days.iter().flatten().count());
        assert!(n.days.iter().flatten().count() >= 4);
        assert!(!find("London").unwrap().is_empty())
    }
    #[test]
    fn days_and_the_sun() {
        // Two days in a city two hours ahead. The third one has no low.
        let t = r#"{"utc_offset_seconds":7200,"current":{"temperature_2m":9,"weather_code":1,"is_day":1},"daily":{"time":[1798408800,1798495200,1798581600],"weather_code":[3,61,0],"temperature_2m_max":[11.9,11.1,8],"temperature_2m_min":[6.5,5.4,null],"sunrise":[1798440000,1798526400,1],"sunset":[1798470000,1798556400,2]}}"#;
        let n = read(t).unwrap();
        let d = n.days[0].unwrap();
        assert_eq!((d.day, d.high, d.low, d.icon()), (20815, 12, 7, CLOUD));
        assert_eq!(n.days[1].unwrap().day, 20816);
        assert_eq!(n.days[2], None);
        let way = |t| n.way(t).map(|w| (w.sun, (w.part * 100.0) as i32, w.from, w.to));
        // Noon, the night after it, the night before it, and later than anything it knows.
        assert_eq!(way(1798455000), Some((true, 50, 1798440000, 1798470000)));
        assert_eq!(way(1798498200), Some((false, 50, 1798470000, 1798526400)));
        assert_eq!(way(1798426000), Some((false, 75, 1798383600, 1798440000)));
        assert_eq!(way(1798556400), None);
    }
}
