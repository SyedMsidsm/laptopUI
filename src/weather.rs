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
}
const SUN: &str = "M10 6.4a3.6 3.6 0 1 0 0 7.2a3.6 3.6 0 1 0 0-7.2zM10 1.8v1.4M10 16.8v1.4M1.8 10h1.4M16.8 10h1.4M4.2 4.2l1 1M14.8 14.8l1 1M4.2 15.8l1-1M14.8 5.2l1-1";
const MOON: &str = "M16.4 12.4A7 7 0 1 1 8 3.4a5.6 5.6 0 0 0 8.4 9z";
const CLOUD: &str =
    "M5.8 15.6h8.6a3.4 3.4 0 0 0 .5-6.8A5 5 0 0 0 5.300 8.400a3.650 3.650 0 0 0 .5 7.200z";
const FOG: &str = "M3 6.200h14M4.800 10h10.400M3 13.800h14";
const RAIN: &str = "M5.8 12.6h8.6a3.4 3.4 0 0 0 .5-6.8A5 5 0 0 0 5.300 5.400a3.650 3.650 0 0 0 .5 7.200zM6.800 15.400l-.8 2M10.400 15.400l-.8 2M14 15.400l-.8 2";
const SNOW: &str = "M10 2.200v15.600M3.250 6.100l13.500 7.800M3.250 13.900l13.500-7.800M7.800 3.400l2.200 2 2.200-2M7.800 16.600l2.200-2 2.200 2";
const STORM: &str = "M5.8 12.6h8.6a3.4 3.4 0 0 0 .5-6.8A5 5 0 0 0 5.300 5.400a3.650 3.650 0 0 0 .5 7.200zM10.600 10.200l-2.200 3.600h3.200l-2.200 3.800";
impl Now {
    /// The numbers are those of the World Meteorological Organization.
    fn look(&self) -> (&'static str, &'static str) {
        match self.code {
            0 | 1 => (if self.day { SUN } else { MOON }, "clear"),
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
            "/v1/forecast?latitude={}&longitude={}&current=temperature_2m,weather_code,is_day",
            c.lat, c.lon
        ),
    )?;
    read(&t)
}
fn read(t: &str) -> Option<Now> {
    let j = JsonObject::Parse(&HSTRING::from(t)).ok()?;
    let c = j.GetNamedObject(h!("current")).ok()?;
    let n = |k: &HSTRING| c.GetNamedNumber(k).ok();
    let warm = n(h!("temperature_2m")).filter(|t| t.abs() < 100.0)?;
    Some(Now {
        warm: warm.round() as i32,
        code: n(h!("weather_code"))? as u8,
        day: n(h!("is_day")) != Some(0.0),
    })
}

/// Closes what WinHTTP gave.
struct Open(*mut c_void);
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
    let ok = |h: *mut c_void| (!h.is_null()).then_some(Open(h));
    unsafe {
        let me = ok(WinHttpOpen(
            w!("Quanta"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ))?;
        WinHttpSetTimeouts(me.0, 8000, 8000, 8000, 8000).ok()?;
        let to = ok(WinHttpConnect(me.0, host, INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let q = ok(WinHttpOpenRequest(
            to.0,
            w!("GET"),
            &HSTRING::from(path),
            None,
            None,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(q.0, None, None, 0, 0, 0).ok()?;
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
        if code != 200 {
            return None;
        }
        let mut all = vec![];
        let mut b = [0u8; 8192];
        loop {
            let mut n = 0;
            WinHttpReadData(q.0, b.as_mut_ptr().cast(), b.len() as u32, &mut n).ok()?;
            if n == 0 {
                return Some(all);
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
        assert_eq!(escape("New York&x="), "New%20York%26x%3D")
    }
}
