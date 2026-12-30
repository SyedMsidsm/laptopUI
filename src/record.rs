//! Films of the screen. A helper program of its own records, so the desktop stays small, and a film is finished even when the desktop ends.
use crate::{
    gfx::*,
    media::{attributes, graphics, kind},
    ui::*,
};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    rc::Rc,
    sync::mpsc::{Receiver, TryRecvError, channel},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Graphics::{Capture::*, DirectX::DirectXPixelFormat, SizeInt32},
    Win32::{
        Foundation::*,
        Graphics::{Direct3D11::*, Dxgi::IDXGIDevice, Gdi::*},
        Media::{Audio::*, MediaFoundation::*},
        System::{
            Com::*,
            Performance::*,
            Power::*,
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
            },
        },
        UI::WindowsAndMessaging::*,
    },
    core::*,
};

// ---- The helper program
/// Times count in steps of 100 nanoseconds.
const SECOND: i64 = 10_000_000;
const HZ: i64 = 48_000;
const FPS: i64 = 30;
/// So long a sound may be on its way.
const LAG: i64 = SECOND / 5;
/// Pieces of sound less than 30 milliseconds apart belong together. The clocks only count a little differently.
const SLIP: i64 = HZ * 3 / 100;
/// Graphics chips do not take smaller pictures.
const LEAST: i32 = 160;

fn now() -> i64 {
    let (mut c, mut f) = (0, 1);
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (c as i128 * SECOND as i128 / f as i128) as i64
}
/// The time in the film. It stands still during a pause.
struct Clock {
    from: i64,
    had: i64,
    rest: Option<i64>,
}
impl Clock {
    fn at(&self, now: i64) -> i64 {
        self.had + self.rest.unwrap_or(now) - self.from
    }
    /// When something happened, if it belongs into the film.
    fn when(&self, t: i64) -> Option<i64> {
        (t >= self.from && self.rest.is_none_or(|r| t < r)).then(|| self.had + t - self.from)
    }
    fn pause(&mut self, now: i64) {
        self.rest.get_or_insert(now);
    }
    fn go(&mut self, now: i64) {
        if self.rest.is_some() {
            *self = Clock {
                had: self.at(now),
                from: now,
                rest: None,
            }
        }
    }
}
/// One direction of the area: an even length that chips can take, inside the screen.
fn fit(a: (i32, i32), all: (i32, i32)) -> (i32, i32) {
    let long = (a.1 - a.0).max(LEAST).min(all.1 - all.0) & !1;
    let from = a.0.clamp(all.0, all.1 - long);
    (from, from + long)
}
/// The sound of one source, left and right, laid on the time of the film.
#[derive(Default)]
struct Track {
    /// Where its first piece stands.
    at: i64,
    v: VecDeque<[f32; 2]>,
}
impl Track {
    fn put(&mut self, at: i64, new: &[[f32; 2]]) {
        let gap = at - self.at - self.v.len() as i64;
        // Nothing comes while nothing plays, so that is silence.
        if gap > SLIP {
            self.v.extend(std::iter::repeat_n([0.0; 2], gap as usize))
        }
        let late = if gap < -SLIP { -gap as usize } else { 0 };
        self.v.extend(new.iter().skip(late))
    }
    /// Adds its next pieces to `out`.
    fn mix(&mut self, out: &mut [[f32; 2]]) {
        self.at += out.len() as i64;
        let n = out.len().min(self.v.len());
        for (o, s) in out.iter_mut().zip(self.v.drain(..n)) {
            o[0] += s[0];
            o[1] += s[1]
        }
    }
}
/// What the laptop plays, or what the microphone hears.
struct Ear {
    all: IMMDeviceEnumerator,
    mic: bool,
    /// The device, by Windows' name for it.
    on: Option<(String, IAudioClient, IAudioCaptureClient)>,
    looked: i64,
    /// Windows says when you hear a sound. With Bluetooth that is a quarter of a second after the picture, and the film must not have that.
    ahead: i64,
    track: Track,
}
impl Ear {
    fn new(mic: bool) -> Result<Ear> {
        Ok(Ear {
            all: unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? },
            mic,
            on: None,
            looked: i64::MIN / 2,
            ahead: 0,
            track: Track::default(),
        })
    }
    /// Opens the device you use now. You may plug in headphones in the middle.
    fn open(&mut self) -> Result<()> {
        unsafe {
            let flow = if self.mic { eCapture } else { eRender };
            let d = self.all.GetDefaultAudioEndpoint(flow, eConsole)?;
            let p = d.GetId()?;
            let id = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            if self.on.as_ref().is_some_and(|o| o.0 == id) {
                return Ok(());
            }
            let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
            let f = WAVEFORMATEX {
                wFormatTag: 3, // numbers with a point
                nChannels: 2,
                nSamplesPerSec: HZ as u32,
                nAvgBytesPerSec: HZ as u32 * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let how = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | if self.mic {
                    0
                } else {
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                };
            c.Initialize(AUDCLNT_SHAREMODE_SHARED, how, SECOND, 0, &f, None)?;
            let get = c.GetService()?;
            c.Start()?;
            self.on = Some((id, c, get));
            self.ahead = 0;
            Ok(())
        }
    }
    fn hear(&mut self, clock: &Clock) {
        let t = now();
        if t - self.looked > SECOND {
            let first = self.looked < 0;
            self.looked = t;
            if self.open().is_err() && first && self.mic {
                say("deaf")
            }
        }
        if self.take(clock).is_err() {
            // It was pulled out. The next look finds another one.
            self.on = None
        }
    }
    fn take(&mut self, clock: &Clock) -> Result<()> {
        let Some((_, _, get)) = &self.on else {
            return Ok(());
        };
        unsafe {
            while get.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut f, mut t) = (std::ptr::null_mut(), 0, 0, 0);
                get.GetBuffer(&mut p, &mut n, &mut f, None, Some(&mut t))?;
                let t = t as i64;
                self.ahead = self.ahead.max(t - now());
                if let Some(t) = clock.when(t - self.ahead) {
                    let at = t * HZ / SECOND;
                    if f & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        self.track.put(at, &vec![[0.0; 2]; n as usize])
                    } else {
                        let v = std::slice::from_raw_parts(p as *const [f32; 2], n as usize);
                        self.track.put(at, v)
                    }
                }
                get.ReleaseBuffer(n)?
            }
        }
        Ok(())
    }
}
/// Sees one screen, and keeps the part of it that you chose.
struct Eye {
    pool: Direct3D11CaptureFramePool,
    see: GraphicsCaptureSession,
    chip: ID3D11DeviceContext,
    still: ID3D11Texture2D,
    part: D3D11_BOX,
    size: SizeInt32,
}
impl Eye {
    fn new(d: &ID3D11Device, area: &RECT) -> Result<(Eye, (u32, u32))> {
        unsafe {
            let m = MonitorFromRect(area, MONITOR_DEFAULTTONEAREST);
            let mut i = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(m, &mut i).ok()?;
            let all = i.rcMonitor;
            let x = fit((area.left, area.right), (all.left, all.right));
            let y = fit((area.top, area.bottom), (all.top, all.bottom));
            let part = D3D11_BOX {
                left: (x.0 - all.left) as u32,
                top: (y.0 - all.top) as u32,
                front: 0,
                right: (x.1 - all.left) as u32,
                bottom: (y.1 - all.top) as u32,
                back: 1,
            };
            let (w, h) = (part.right - part.left, part.bottom - part.top);
            let item: GraphicsCaptureItem =
                factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?
                    .CreateForMonitor(m)?;
            let size = item.Size()?;
            let dev = CreateDirect3D11DeviceFromDXGIDevice(&d.cast::<IDXGIDevice>()?)?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &dev.cast::<windows::Graphics::DirectX::Direct3D11::IDirect3DDevice>()?,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )?;
            let see = pool.CreateCaptureSession(&item)?;
            // Without Windows' yellow frame around the screen. Older ones can't.
            let _ = see.SetIsBorderRequired(false);
            let mut still = None;
            d.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut still),
            )?;
            see.StartCapture()?;
            let e = Eye {
                pool,
                see,
                chip: d.GetImmediateContext()?,
                still: still.ok_or(MF_E_UNEXPECTED)?,
                part,
                size,
            };
            Ok((e, (w, h)))
        }
    }
    /// Takes the newest picture. False: nothing changed on the screen.
    fn look(&mut self) -> Result<bool> {
        let mut last = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            last = Some(f)
        }
        let Some(f) = last else { return Ok(false) };
        if f.ContentSize()? != self.size {
            // Another resolution, or the screen was turned.
            return Err(E_CHANGED_STATE.into());
        }
        unsafe {
            let t: ID3D11Texture2D = f
                .Surface()?
                .cast::<IDirect3DDxgiInterfaceAccess>()?
                .GetInterface()?;
            self.chip
                .CopySubresourceRegion(&self.still, 0, 0, 0, 0, &t, 0, Some(&self.part))
        }
        f.Close()?;
        Ok(true)
    }
}
impl Drop for Eye {
    fn drop(&mut self) {
        let _ = self.see.Close();
        let _ = self.pool.Close();
    }
}
/// The file.
struct Tape {
    w: IMFSinkWriter,
    video: u32,
    sound: Option<u32>,
    pool: IMFVideoSampleAllocatorEx,
    /// How much sound is in it.
    sung: i64,
}
impl Tape {
    /// `fast`: the graphics chip writes it.
    // shortcut: screens wider than 4096 dots are too big for H.264, make the picture smaller when somebody has one.
    fn new(
        file: &Path,
        (w, h): (u32, u32),
        m: &IMFDXGIDeviceManager,
        sound: bool,
        fast: bool,
    ) -> Result<Tape> {
        unsafe {
            let a = attributes()?;
            a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, fast as u32)?;
            // The sound comes a little later than the picture, and the writer must not wait for it.
            a.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            a.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, m)?;
            let to = MFCreateSinkWriterFromURL(&HSTRING::from(file), None, &a)?;
            let bits = (w * h / 100 * 13 * FPS as u32).clamp(1_500_000, 40_000_000);
            let of = |sub: &GUID| -> Result<IMFMediaType> {
                let t = kind(&MFMediaType_Video, sub)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
                t.SetUINT64(&MF_MT_FRAME_RATE, (FPS as u64) << 32 | 1)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                Ok(t)
            };
            let o = of(&MFVideoFormat_H264)?;
            o.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
            o.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            o.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            o.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            o.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            o.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            let video = to.AddStream(&o)?;
            let i = of(&MFVideoFormat_ARGB32)?;
            i.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?;
            let e = attributes()?;
            e.SetUINT32(
                &CODECAPI_AVEncCommonRateControlMode,
                eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32,
            )?;
            e.SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, bits)?;
            e.SetUINT32(&CODECAPI_AVEncCommonMaxBitRate, bits / 2 * 3)?;
            e.SetUINT32(&CODECAPI_AVEncMPVGOPSize, FPS as u32 * 2)?;
            to.SetInputMediaType(video, &i, &e)?;
            let sound = if sound {
                let of = |sub: &GUID, each: u32| -> Result<IMFMediaType> {
                    let t = kind(&MFMediaType_Audio, sub)?;
                    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, HZ as u32)?;
                    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, each)?;
                    Ok(t)
                };
                let s = to.AddStream(&of(&MFAudioFormat_AAC, 24_000)?)?;
                let pcm = of(&MFAudioFormat_PCM, HZ as u32 * 4)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                to.SetInputMediaType(s, &pcm, None)?;
                Some(s)
            } else {
                None
            };
            let mut p = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut p)?;
            let pool = IMFVideoSampleAllocatorEx::from_raw(p);
            pool.SetDirectXManager(m)?;
            pool.InitializeSampleAllocatorEx(4, 16, None, &i)?;
            to.BeginWriting()?;
            Ok(Tape {
                w: to,
                video,
                sound,
                pool,
                sung: 0,
            })
        }
    }
    fn show(&self, e: &Eye, n: i64) -> Result<()> {
        unsafe {
            let s = match self.pool.AllocateSample() {
                Ok(s) => s,
                // The chip is behind. This picture is left out.
                Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => return Ok(()),
                Err(e) => return Err(e),
            };
            let b = s.GetBufferByIndex(0)?;
            let mut t: Option<ID3D11Texture2D> = None;
            b.cast::<IMFDXGIBuffer>()?.GetResource(
                &ID3D11Texture2D::IID,
                &mut t as *mut Option<ID3D11Texture2D> as _,
            )?;
            e.chip.CopyResource(&t.ok_or(MF_E_UNEXPECTED)?, &e.still);
            b.SetCurrentLength(b.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
            s.SetSampleTime(n * SECOND / FPS)?;
            s.SetSampleDuration(SECOND / FPS)?;
            self.w.WriteSample(self.video, &s)
        }
    }
    /// All sound until this moment.
    fn sing(&mut self, ears: &mut [Ear], until: i64) -> Result<()> {
        let Some(to) = self.sound else { return Ok(()) };
        let end = until * HZ / SECOND;
        // At least a fiftieth of a second at once.
        while end - self.sung >= HZ / 50 {
            let mut v = vec![[0f32; 2]; (end - self.sung).min(HZ / 10) as usize];
            ears.iter_mut().for_each(|e| e.track.mix(&mut v));
            unsafe {
                let b = MFCreateMemoryBuffer(v.len() as u32 * 4)?;
                let mut p = std::ptr::null_mut();
                b.Lock(&mut p, None, None)?;
                let out = std::slice::from_raw_parts_mut(p as *mut [i16; 2], v.len());
                for (o, s) in out.iter_mut().zip(&v) {
                    *o = s.map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
                }
                b.Unlock()?;
                b.SetCurrentLength(v.len() as u32 * 4)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&b)?;
                s.SetSampleTime(self.sung * SECOND / HZ)?;
                s.SetSampleDuration(v.len() as i64 * SECOND / HZ)?;
                self.w.WriteSample(to, &s)?
            }
            self.sung += v.len() as i64
        }
        Ok(())
    }
}
fn say(t: &str) {
    println!("{t}")
}
/// `a`: left, top, right, bottom, laptop sound, microphone, file. It listens for "pause", "go" and "stop".
/// When the desktop is not there any more it stops too, and the film is saved.
pub fn helper(a: &[String]) {
    let n: Vec<i32> = a.iter().take(6).filter_map(|a| a.parse().ok()).collect();
    let (&[left, top, right, bottom, sound, mic], Some(file)) = (&n[..], a.get(6)) else {
        return;
    };
    let area = RECT {
        left,
        top,
        right,
        bottom,
    };
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // The screen stays on while you only watch.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
    let (tx, rx) = channel();
    thread::spawn(move || {
        for l in std::io::stdin()
            .lock()
            .lines()
            .map_while(std::io::Result::ok)
        {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let file = Path::new(file);
    let end = film(&area, (sound != 0, mic != 0), file, &rx);
    if end == "bad" {
        let _ = std::fs::remove_file(file);
    }
    say(end);
    std::process::exit(0)
}
/// "done", "cut": something stopped it, but what is there is saved, or "bad".
fn film(
    area: &RECT,
    (sound, mic): (bool, bool),
    file: &Path,
    rx: &Receiver<String>,
) -> &'static str {
    let open = || -> Result<_> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)? };
        let (d, m) = graphics()?;
        let (eye, size) = Eye::new(&d, area)?;
        let mut ears = vec![];
        for (on, mic) in [(sound, false), (mic, true)] {
            if on {
                ears.push(Ear::new(mic)?)
            }
        }
        let some = !ears.is_empty();
        let tape = Tape::new(file, size, &m, some, true)
            .or_else(|_| Tape::new(file, size, &m, some, false))?;
        Ok((eye, ears, tape))
    };
    let Ok((mut eye, mut ears, mut tape)) = open().inspect_err(|e| eprintln!("{e}")) else {
        return "bad";
    };
    let mut shown = -1;
    let went = roll(&mut eye, &mut ears, &mut tape, rx, &mut shown);
    let went = went.inspect_err(|e| eprintln!("{e}")).is_ok();
    drop(eye);
    match unsafe { tape.w.Finalize() } {
        Ok(()) if went => "done",
        Ok(()) if shown >= 0 => "cut",
        Err(_) if shown >= 0 => "left",
        _ => "bad",
    }
}
/// Records until you stop it. `shown`: the last picture in the film.
fn roll(
    eye: &mut Eye,
    ears: &mut [Ear],
    tape: &mut Tape,
    rx: &Receiver<String>,
    shown: &mut i64,
) -> Result<()> {
    let began = Instant::now();
    while !eye.look()? {
        if began.elapsed().as_secs() > 3 {
            return Err(E_FAIL.into());
        }
        thread::sleep(Duration::from_millis(5))
    }
    // Opening the microphone takes a moment, so that comes before the film begins.
    let mut clock = Clock {
        from: i64::MAX,
        had: 0,
        rest: None,
    };
    ears.iter_mut().for_each(|e| e.hear(&clock));
    clock.from = now();
    say("on");
    loop {
        let stop = match rx.try_recv().as_deref() {
            Ok("pause") => {
                clock.pause(now());
                false
            }
            Ok("go") => {
                clock.go(now());
                false
            }
            Ok("stop") | Err(TryRecvError::Disconnected) => true,
            _ => false,
        };
        if stop {
            clock.pause(now());
            // The last sounds are still on their way.
            thread::sleep(Duration::from_nanos(LAG as u64 * 100));
        }
        ears.iter_mut().for_each(|e| e.hear(&clock));
        let t = clock.at(now());
        let n = t * FPS / SECOND;
        eye.look()?;
        if n > *shown {
            tape.show(eye, n)?;
            *shown = n
        }
        if stop {
            return tape.sing(ears, t);
        }
        tape.sing(ears, t - LAG)?;
        let wait = (n + 1) * SECOND / FPS - clock.at(now());
        thread::sleep(Duration::from_nanos(
            wait.clamp(0, SECOND / FPS) as u64 * 100,
        ))
    }
}

// ---- The desktop's side of it
/// Its own number, so that a screen reader's press can't mean something else.
const BAR: u8 = 240;
pub const PAUSE: Act = Act::Do(BAR, 0);
pub const STOP: Act = Act::Do(BAR, 1);
const WIDE: f32 = 214.0;
const HIGH: f32 = 50.0;
/// Room for its shadow.
const EDGE: f32 = 16.0;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Is {
    Opening,
    Rolling,
    Resting,
    Ending,
}
/// The small bar while you record.
pub struct Film {
    s: Surface,
    to: ChildStdin,
    pub news: Receiver<String>,
    pub file: PathBuf,
    is: Is,
    /// Recorded before the last pause, and since when it goes on.
    had: Duration,
    since: Instant,
    at: (i32, i32),
    /// You move the bar: where you hold it.
    hold: Option<(i32, i32)>,
    pub hover: Option<Act>,
    down: Option<Act>,
    dirty: bool,
    /// The seconds on the bar.
    shown: u64,
    /// The notch shows it, so the bar is not there.
    quiet: bool,
}
pub fn span(s: u64) -> String {
    if s < 3600 {
        format!("{}:{:02}", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}
impl Film {
    /// `on`: the screen the area is on, and its dots per inch. `tell` gets `message` when there is news.
    pub fn start(
        g: &Rc<Gfx>,
        area: &RECT,
        on: &(RECT, u32),
        (sound, mic): (bool, bool),
        file: PathBuf,
        tell: isize,
        message: u32,
    ) -> Result<Film> {
        let k = on.1 as f32 / 96.0;
        let px = |v: f32| (v * k) as i32;
        let (w, h) = (px(WIDE + 2.0 * EDGE), px(HIGH + 2.0 * EDGE));
        let at = ((on.0.left + on.0.right - w) / 2, on.0.bottom - h - px(8.0));
        let r = RECT {
            left: at.0,
            top: at.1,
            right: at.0 + w,
            bottom: at.1 + h,
        };
        let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let s = Surface::new(g, w!("QuantaRecord"), Some(proc), ex, w!("Recording"), r, k)?;
        never_focus(s.hwnd);
        // The bar is not in the film. My screen tests turn that off.
        if std::env::var_os("QUANTA_SEEN").is_none() {
            let _ = unsafe { SetWindowDisplayAffinity(s.hwnd, WDA_EXCLUDEFROMCAPTURE) };
        }
        let mut c = Command::new(std::env::current_exe().map_err(|_| Error::empty())?);
        c.arg("record");
        for v in [
            area.left,
            area.top,
            area.right,
            area.bottom,
            sound as i32,
            mic as i32,
        ] {
            c.arg(v.to_string());
        }
        let mut c = c
            .arg(&file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|_| Error::empty())?;
        let (Some(to), Some(from)) = (c.stdin.take(), c.stdout.take()) else {
            return Err(Error::empty());
        };
        let (tx, news) = channel();
        thread::spawn(move || {
            // The "bad" at the end is only heard when it ended without a word.
            let all = BufReader::new(from).lines().map_while(std::io::Result::ok);
            for l in all.chain(["bad".into()]) {
                let _ = tx.send(l);
                let to = Some(HWND(tell as *mut _));
                let _ = unsafe { PostMessageW(to, message, WPARAM(0), LPARAM(0)) };
            }
            let _ = c.wait();
        });
        Ok(Film {
            s,
            to,
            news,
            file,
            is: Is::Opening,
            had: Duration::ZERO,
            since: Instant::now(),
            at,
            hold: None,
            hover: None,
            down: None,
            dirty: true,
            shown: 0,
            quiet: false,
        })
    }
    pub fn window(&self) -> isize {
        self.s.hwnd.0 as isize
    }
    fn long(&self) -> Duration {
        let now = if self.is == Is::Rolling {
            self.since.elapsed()
        } else {
            Duration::ZERO
        };
        self.had + now
    }
    /// How many seconds there are, and what it does.
    pub fn now(&self) -> (u64, Is) {
        (self.long().as_secs(), self.is)
    }
    /// When the next second begins.
    pub fn turns(&self) -> Option<Instant> {
        let part = Duration::from_nanos(self.long().subsec_nanos() as u64);
        (self.is == Is::Rolling).then(|| Instant::now() + Duration::from_millis(1002) - part)
    }
    /// The notch shows the film, or the small bar has to.
    pub fn quiet(&mut self, on: bool) {
        if self.quiet != on {
            self.quiet = on;
            self.dirty = true;
            if on {
                self.s.hide()
            }
        }
    }
    /// The helper records now.
    pub fn on(&mut self) {
        if self.is == Is::Opening {
            self.is = Is::Rolling;
            self.since = Instant::now();
            self.dirty = true
        }
    }
    fn tell(&mut self, t: &str) {
        // If it is gone, its last word is already on the way.
        let _ = writeln!(self.to, "{t}").and_then(|_| self.to.flush());
        self.dirty = true
    }
    pub fn act(&mut self, a: &Act) {
        match (a, self.is) {
            (&PAUSE, Is::Rolling) => {
                self.had = self.long();
                self.is = Is::Resting;
                self.tell("pause")
            }
            (&PAUSE, Is::Resting) => {
                self.since = Instant::now();
                self.is = Is::Rolling;
                self.tell("go")
            }
            (&STOP, Is::Rolling | Is::Resting | Is::Opening) => {
                self.had = self.long();
                self.is = Is::Ending;
                self.tell("stop")
            }
            _ => {}
        }
    }
    pub fn knows(a: &Act) -> bool {
        matches!(a, Act::Do(BAR, _))
    }
    /// `x` and `y` in the window, `to` on the desktop. You can put the bar somewhere else.
    pub fn mouse(&mut self, x: f32, y: f32, to: (i32, i32)) {
        if let Some(h) = self.hold {
            self.at = (to.0 - h.0, to.1 - h.1);
            return self.s.show(self.at.0, self.at.1);
        }
        self.hover = hit(self.window(), x, y).map(|i| i.act);
        self.dirty = true
    }
    pub fn press(&mut self, x: f32, y: f32, to: (i32, i32)) {
        self.mouse(x, y, to);
        self.down = self.hover.clone();
        self.hold = self
            .down
            .is_none()
            .then_some((to.0 - self.at.0, to.1 - self.at.1))
    }
    pub fn let_go(&mut self, x: f32, y: f32, to: (i32, i32)) {
        self.hold = None;
        self.mouse(x, y, to);
        if let Some(a) = self.down.take().filter(|a| Some(a) == self.hover.as_ref()) {
            self.act(&a)
        }
    }
    pub fn leave(&mut self) {
        self.hover = None;
        self.dirty = true
    }
    /// When it must be drawn again.
    pub fn wake(&self) -> Option<Instant> {
        if self.dirty {
            return Some(Instant::now() + Duration::from_millis(8));
        }
        self.turns().filter(|_| !self.quiet)
    }
    pub fn draw(&mut self, flow: &mut Flow) -> Result<()> {
        let s = self.long().as_secs();
        if !std::mem::take(&mut self.dirty) && self.shown == s || self.quiet {
            return Ok(());
        }
        self.shown = s;
        let (is, mut items) = (self.is, vec![]);
        let words = match is {
            Is::Opening => "Starts".into(),
            Is::Ending => "Saving".into(),
            _ => span(s),
        };
        self.s.draw(false, |g| {
            let r = Rect::new(EDGE, EDGE, WIDE, HIGH);
            g.raised(r, 16.0, crate::sky::light(), 1.0);
            let y = r.y + HIGH / 2.0;
            let c = if is == Is::Rolling {
                (GREEN, 1.0)
            } else {
                (SOFT, 0.6)
            };
            g.dot(r.x + 20.0, y, 4.5, c);
            g.text(
                &words,
                Rect::new(r.x + 34.0, r.y, 76.0, HIGH),
                15.0,
                500,
                Align::Left,
                (INK, 1.0),
            );
            if is == Is::Ending {
                return;
            }
            let mut p = Page {
                g,
                flow,
                hover: self.hover.clone(),
                down: self.down.clone(),
                items: vec![],
                clip: None,
            };
            if is != Is::Opening {
                let rest = is == Is::Resting;
                let (x, name) = (r.x + 98.0, if rest { "Go on" } else { "Pause" });
                let ink = p.round_button(PAUSE, x, r.y + 5.0, name);
                let icon = if rest {
                    "M7 4.6l8.4 5.4L7 15.4z"
                } else {
                    "M7.2 5v10M12.8 5v10"
                };
                g.icon(icon, x + 20.0, y, 20.0, 1.8, (ink, 1.0), rest)
            }
            let b = Rect::new(r.x + WIDE - 72.0, r.y + 8.0, 64.0, 34.0);
            p.button(STOP, b, "Stop", true);
            items = p.items
        })?;
        show(
            self.s.hwnd,
            View {
                name: "Recording".into(),
                items,
                scale: self.s.scale,
                focus: None,
            },
        );
        self.s.show(self.at.0, self.at.1);
        self.dirty |= flow.moving;
        Ok(())
    }
}
impl Drop for Film {
    fn drop(&mut self) {
        forget(self.s.hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pause_is_not_in_the_film() {
        let mut c = Clock {
            from: 100,
            had: 0,
            rest: None,
        };
        assert_eq!((c.when(99), c.when(150)), (None, Some(50)));
        c.pause(200);
        c.pause(300);
        // Sound from before the pause may come later.
        assert_eq!((c.at(350), c.when(190), c.when(200)), (100, Some(90), None));
        c.go(400);
        c.go(450);
        assert_eq!(
            (c.at(500), c.when(390), c.when(410)),
            (200, None, Some(110))
        )
    }
    #[test]
    fn areas_that_chips_take() {
        assert_eq!(fit((301, 1002), (0, 1920)), (301, 1001));
        assert_eq!(fit((1900, 1910), (0, 1920)), (1760, 1920));
        assert_eq!(fit((-1366, 0), (-1366, 0)), (-1366, 0));
        assert_eq!(fit((0, 1367), (0, 1367)), (0, 1366))
    }
    #[test]
    fn sound_lies_where_it_was_heard() {
        let one = |n: usize| vec![[1.0f32, 0.5]; n];
        let mut t = Track::default();
        t.put(0, &one(10));
        // A little late is still the next piece, much later there was silence.
        t.put(20, &one(10));
        t.put(20 + SLIP * 2, &one(5));
        let mut out = vec![[0.25f32; 2]; 20 + SLIP as usize * 2 + 10];
        t.mix(&mut out);
        assert_eq!(
            (out[0], out[19], out[20]),
            ([1.25, 0.75], [1.25, 0.75], [0.25; 2])
        );
        assert_eq!(out[20 + SLIP as usize * 2], [1.25, 0.75]);
        assert_eq!(out[out.len() - 1], [0.25; 2]);
        // What comes too late for its place is left out.
        let at = t.at;
        t.put(at - SLIP * 2, &one(SLIP as usize * 2 + 3));
        assert_eq!(t.v.len(), 3)
    }
    #[test]
    fn times() {
        assert_eq!(
            (span(7), span(754), span(3725)),
            ("0:07".into(), "12:34".into(), "1:02:05".into())
        )
    }
}
