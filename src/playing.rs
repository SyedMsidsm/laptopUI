//! What plays right now, in any program that tells Windows about it, and its three buttons.
use std::{
    sync::{Arc, Mutex, mpsc::*},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Media::Control::*,
    Win32::{Foundation::*, System::Com::*, UI::WindowsAndMessaging::PostMessageW},
};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Song {
    /// What Windows calls the app, or the name of its program file.
    pub app: String,
    pub title: String,
    pub by: String,
    pub on: bool,
}
impl Song {
    /// `id` and `key`: what Windows calls the app on the strip, and its program file.
    pub fn from(&self, id: &str, key: &str) -> bool {
        let s = self.app.to_lowercase();
        let file = key.rsplit(['\\', '/']).next().unwrap_or(key).to_lowercase();
        // Chrome and its relatives say only their first name, for every account.
        let id = id.to_lowercase();
        let mine = s.rsplit('\\').next().unwrap_or(&s);
        !s.is_empty()
            && (s == id
                || mine == file
                || s == file.trim_end_matches(".exe")
                || id.split('.').next() == Some(&s))
    }
}
pub enum Say {
    /// Something shows it now, so look every second for a while.
    Near,
    /// 0: back, 1: play or pause, 2: next.
    Button(String, u8),
}
pub struct Playing {
    ask: Sender<Say>,
    list: Arc<Mutex<Vec<Song>>>,
}
impl Playing {
    pub fn new(tell: isize, message: u32) -> Playing {
        let (ask, asked) = channel();
        let list = Arc::new(Mutex::new(vec![]));
        let mine = list.clone();
        thread::spawn(move || work(asked, mine, tell, message));
        Playing { ask, list }
    }
    pub fn say(&self, s: Say) {
        let _ = self.ask.send(s);
    }
    pub fn list(&self) -> Vec<Song> {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
fn all(m: &GlobalSystemMediaTransportControlsSessionManager) -> windows::core::Result<Vec<Song>> {
    let one = |s: GlobalSystemMediaTransportControlsSession| -> windows::core::Result<Song> {
        let p = s.TryGetMediaPropertiesAsync()?.join()?;
        let now = s.GetPlaybackInfo()?.PlaybackStatus()?;
        Ok(Song {
            app: s.SourceAppUserModelId()?.to_string(),
            title: p.Title()?.to_string(),
            by: p.Artist()?.to_string(),
            on: now == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
        })
    };
    Ok(m.GetSessions()?
        .into_iter()
        .filter_map(|s| one(s).ok())
        .filter(|s| !s.title.is_empty())
        .collect())
}
fn button(
    m: &GlobalSystemMediaTransportControlsSessionManager,
    app: &str,
    b: u8,
) -> windows::core::Result<()> {
    for s in m.GetSessions()? {
        if s.SourceAppUserModelId()? == *app {
            return match b {
                0 => s.TrySkipPreviousAsync()?,
                1 => s.TryTogglePlayPauseAsync()?,
                _ => s.TrySkipNextAsync()?,
            }
            .join()
            .map(|_| ());
        }
    }
    Ok(())
}
fn work(asked: Receiver<Say>, list: Arc<Mutex<Vec<Song>>>, tell: isize, message: u32) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut m = None;
    let mut until = Instant::now();
    loop {
        let near = until > Instant::now();
        // Nobody looks: it sleeps, and costs nothing.
        let said = if near {
            asked.recv_timeout(Duration::from_secs(1))
        } else {
            asked.recv().map_err(|e| e.into())
        };
        match said {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(_) => {}
            Ok(s) => {
                until = Instant::now() + Duration::from_secs(3);
                if m.is_none() {
                    m = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                        .and_then(|a| a.join())
                        .ok()
                }
                if let (Say::Button(app, b), Some(m)) = (s, &m) {
                    let _ = button(m, &app, b);
                    thread::sleep(Duration::from_millis(120))
                }
            }
        }
        // When Windows' side of it is gone, the next question asks for a new one.
        let now = m.as_ref().and_then(|m| all(m).ok());
        if now.is_none() {
            m = None
        }
        let new = now.unwrap_or_default();
        let mut l = list.lock().unwrap_or_else(|e| e.into_inner());
        if *l != new {
            *l = new;
            drop(l);
            let _ =
                unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn whose_song() {
        let s = |app: &str| Song {
            app: app.into(),
            ..Default::default()
        };
        assert!(s("Chrome").from("Chrome.UserData.Profile1", "chrome.userdata.profile1"));
        assert!(
            s("vlc.exe").from("", "C:\\Program Files\\VLC\\vlc.exe")
                && s("Spotify").from("", "c:\\x\\spotify.exe")
        );
        assert!(
            s("SpotifyAB.SpotifyMusic_z!Spotify").from("SpotifyAB.SpotifyMusic_z!Spotify", "x")
        );
        assert!(!s("Chrome").from("Brave", "c:\\brave.exe") && !s("").from("", ""));
    }
}
