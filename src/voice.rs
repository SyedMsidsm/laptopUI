//! Hears whether you talk, never what you say. It runs in a program of its own, so the microphone is off as soon as that program ends.
//! It sends one number every 50 milliseconds: 0 for quiet, 1 to 100 for how loud you talk. No sound is ever saved or sent.
use std::{
    f64::consts::TAU,
    io::{Read, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    thread,
    time::Duration,
};
use windows::Win32::{Foundation::*, Media::Audio::*, UI::WindowsAndMessaging::PostMessageW};

pub const RATE: u32 = 16_000;
/// 10 milliseconds.
const FRAME: usize = 160;
pub const PIECE: usize = 800;
const PIECES: usize = 16;
/// The microphone did not open.
pub const DEAF: u8 = 255;
/// There is no microphone.
pub const NONE: u8 = 254;

/// How loud each 10 milliseconds were, between 300 and 3000 Hz, where voices are.
#[derive(Default)]
pub struct Ear {
    lo: f64,
    hi: f64,
    prev: f64,
    sum: f64,
    n: usize,
}
impl Ear {
    pub fn hear(&mut self, pcm: &[i16], mut out: impl FnMut(f32)) {
        let a = 1.0 - (-TAU * 3000.0 / RATE as f64).exp();
        let b = (-TAU * 300.0 / RATE as f64).exp();
        for s in pcm {
            self.lo += a * (*s as f64 / 32768.0 - self.lo);
            self.hi = b * (self.hi + self.lo - self.prev);
            self.prev = self.lo;
            self.sum += self.hi * self.hi;
            self.n += 1;
            if self.n == FRAME {
                out((10.0 * (self.sum / FRAME as f64).max(1e-10).log10()) as f32);
                self.sum = 0.0;
                self.n = 0
            }
        }
    }
}
/// Decides whether that is a voice: clearly louder than the room has been in the last seconds.
pub struct Judge {
    last: Vec<f32>,
    i: usize,
    floor: f32,
    loud: u32,
    quiet: u32,
}
impl Judge {
    pub fn new() -> Judge {
        Judge {
            last: vec![],
            i: 0,
            floor: -52.0,
            loud: 0,
            quiet: 99,
        }
    }
    /// One frame. Gives how loud you talk, 0 when you do not.
    pub fn hear(&mut self, db: f32) -> u8 {
        if self.last.len() < 800 {
            self.last.push(db)
        } else {
            self.last[self.i % 800] = db
        }
        self.i += 1;
        if self.i % 25 == 0 && self.last.len() >= 100 {
            // Also in a fast speech some moments between the words are as quiet as the room.
            let mut v = self.last.clone();
            let n = v.len() / 10;
            self.floor = v
                .select_nth_unstable_by(n, f32::total_cmp)
                .1
                .clamp(-75.0, -30.0)
        }
        let over = db - self.floor;
        self.loud = if over > 12.0 { self.loud + 1 } else { 0 };
        self.quiet = if self.loud >= 3 { 0 } else { self.quiet + 1 };
        if self.quiet < 20 {
            (over * 2.5).clamp(1.0, 100.0) as u8
        } else {
            0
        }
    }
}

/// The program that listens. `test`: a file with loudness numbers instead of the microphone.
pub fn listen(test: Option<std::ffi::OsString>) {
    let mut out = std::io::stdout();
    let mut judge = Judge::new();
    let mut n = 0;
    let mut frame = move |db: f32| {
        let v = judge.hear(db);
        n += 1;
        // The desktop is not there any more: stop at once.
        if n % 5 == 0 && (out.write_all(&[v]).is_err() || out.flush().is_err()) {
            std::process::exit(1)
        }
    };
    if let Some(f) = test {
        for l in std::fs::read_to_string(f).unwrap_or_default().lines() {
            if let Some(v) = l.split(',').nth(1).and_then(|v| v.parse().ok()) {
                frame(v);
                thread::sleep(Duration::from_micros(9500))
            }
        }
        return;
    }
    let mut ear = Ear::default();
    let bad = mic(|pcm| {
        ear.hear(pcm, &mut frame);
        true
    });
    let _ = std::io::stdout().write_all(&[bad]);
    std::process::exit(1)
}
/// Gives what the microphone hears, 50 milliseconds at a time, until `on` says false. Then 0, otherwise DEAF or NONE.
pub fn mic(mut on: impl FnMut(&[i16]) -> bool) -> u8 {
    if unsafe { waveInGetNumDevs() } == 0 {
        return NONE;
    }
    let f = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut bufs = vec![vec![0i16; PIECE]; PIECES];
    let mut heads = vec![WAVEHDR::default(); PIECES];
    let size = size_of::<WAVEHDR>() as u32;
    unsafe {
        let mut mic = HWAVEIN::default();
        if waveInOpen(Some(&mut mic), WAVE_MAPPER, &f, None, None, CALLBACK_NULL) != 0 {
            return DEAF;
        }
        for (h, b) in heads.iter_mut().zip(&mut bufs) {
            h.lpData = windows::core::PSTR(b.as_mut_ptr().cast());
            h.dwBufferLength = PIECE as u32 * 2;
            waveInPrepareHeader(mic, h, size);
            waveInAddBuffer(mic, h, size);
        }
        let end = |code| {
            // Windows must let go of the pieces before they are freed.
            waveInReset(mic);
            waveInClose(mic);
            code
        };
        if waveInStart(mic) != 0 {
            return end(DEAF);
        }
        let mut k = 0;
        let mut still = 0;
        loop {
            thread::sleep(Duration::from_millis(25));
            still += 1;
            while (&raw const heads[k].dwFlags).read_volatile() & WHDR_DONE != 0 {
                still = 0;
                let n = heads[k].dwBytesRecorded as usize / 2;
                if !on(&bufs[k][..n]) {
                    return end(0);
                }
                bufs[k].fill(0);
                if waveInAddBuffer(mic, &mut heads[k], size) != 0 {
                    return end(DEAF);
                }
                k = (k + 1) % PIECES
            }
            // The microphone was pulled out.
            if still > 80 {
                return end(DEAF);
            }
        }
    }
}

/// The desktop's side of it.
pub struct Voice {
    child: Child,
    pub news: Receiver<u8>,
}
impl Voice {
    /// `tell` gets `message` when you begin or stop to talk.
    pub fn start(tell: isize, message: u32) -> Option<Voice> {
        let mut child = Command::new(std::env::current_exe().ok()?)
            .args(["voice", &std::process::id().to_string()])
            .stdout(Stdio::piped())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .ok()?;
        let mut from = child.stdout.take()?;
        let (say, news) = channel();
        thread::spawn(move || {
            let (mut b, mut was) = ([0u8], 0);
            loop {
                let end = from.read_exact(&mut b).is_err();
                if end {
                    b[0] = DEAF
                }
                if say.send(b[0]).is_err() {
                    return;
                }
                if (b[0] > 0) != (was > 0) || b[0] >= NONE {
                    let _ = unsafe {
                        PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0))
                    };
                }
                was = b[0];
                if end {
                    return;
                }
            }
        });
        Some(Voice { child, news })
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hears_a_voice_but_not_the_room() {
        let mut j = Judge::new();
        // A room with a fan, then words with short gaps, then a much louder room.
        let noise = |i: usize| ((i * 37) % 7) as f32 - 3.0;
        let mut talks = |from: usize, n: usize, f: &dyn Fn(usize) -> f32| {
            (from..from + n).filter(|i| j.hear(f(*i)) > 0).count() as f32 / n as f32
        };
        assert_eq!(talks(0, 300, &|i| -54.0 + noise(i)), 0.0);
        let word = |i: usize| if i % 40 < 28 { -30.0 } else { -53.0 } + noise(i);
        assert!(talks(300, 1000, &word) > 0.95);
        assert!(talks(1300, 200, &|i| -54.0 + noise(i)) < 0.15);
        talks(1500, 1000, &|i| -38.0 + noise(i));
        assert_eq!(talks(2500, 300, &|i| -38.0 + noise(i)), 0.0);
    }
    #[test]
    fn loudness() {
        let mut e = Ear::default();
        let mut v = vec![];
        let tone: Vec<i16> = (0..3200)
            .map(|i| ((i as f64 * TAU * 1000.0 / RATE as f64).sin() * 3276.0) as i16)
            .collect();
        e.hear(&tone, |d| v.push(d));
        assert_eq!(v.len(), 20);
        assert!((v[19] + 23.5).abs() < 2.0, "{}", v[19]);
    }
}
