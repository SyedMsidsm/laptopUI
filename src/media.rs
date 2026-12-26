//! Video and sound, read and written by the parts Windows already has. Only the helper programs use this.
use crate::convert::{FULL, Fail, Res, To, go, say};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, VecDeque},
    path::Path,
};
use windows::{
    Win32::{
        Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*},
        Media::MediaFoundation::*,
        Storage::EnhancedStorage::*,
        UI::Shell::PropertiesSystem::*,
    },
    core::*,
};

impl From<Error> for Fail {
    fn from(e: Error) -> Fail {
        let n = e.code().0 as u32;
        match e.code() {
            // Windows' usual numbers: no space, no right to write here and so on.
            _ if n >> 16 == 0x8007 => std::io::Error::from_raw_os_error((n & 0xFFFF) as i32).into(),
            MF_E_INVALIDMEDIATYPE | MF_E_TOPO_CODEC_NOT_FOUND => {
                say("Windows can't read this kind of video or sound")
            }
            _ => say("Windows can't read this file. It may be damaged"),
        }
    }
}

// ---- Reading
/// Times count in steps of 100 nanoseconds.
const SECOND: f64 = 1e7;
struct Src {
    r: IMFSourceReader,
    long: i64,
    video: Option<(u32, IMFMediaType)>,
    sound: Option<(u32, IMFMediaType)>,
}
pub fn attributes() -> Result<IMFAttributes> {
    let mut a = None;
    unsafe { MFCreateAttributes(&mut a, 4)? };
    a.ok_or(MF_E_UNEXPECTED.into())
}
/// `film`: with its pictures. Whatever is not read must stay off, or it piles up in the memory.
fn open(p: &Path, chip: Option<&IMFDXGIDeviceManager>, film: bool) -> Res<Src> {
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
        // No other help from the reader: with it, pictures move to wrong times and turned videos turn twice.
        let a = attributes()?;
        a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        if let Some(c) = chip {
            a.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, c)?
        }
        // The other way takes a web address, and a # in the name would cut it short.
        let b = MFCreateFile(
            MF_ACCESSMODE_READ,
            MF_OPENMODE_FAIL_IF_NOT_EXIST,
            MF_FILEFLAGS_NONE,
            &HSTRING::from(p),
        )?;
        let r = MFCreateSourceReaderFromByteStream(&b, &a)?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        let (mut video, mut sound) = (None, None);
        for i in 0.. {
            let t = match r.GetNativeMediaType(i, 0) {
                Ok(t) => t,
                Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => break,
                Err(_) => continue,
            };
            let m = t.GetMajorType()?;
            let at = if film && m == MFMediaType_Video {
                &mut video
            } else if m == MFMediaType_Audio {
                &mut sound
            } else {
                continue;
            };
            // shortcut: only the first sound of a film with many, choose one when somebody asks for it.
            if at.is_none() {
                r.SetStreamSelection(i, true)?;
                *at = Some((i, t))
            }
        }
        let long = r
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|v| u64::try_from(&v).ok())
            .unwrap_or(0) as i64;
        Ok(Src {
            r,
            long,
            video,
            sound,
        })
    }
}
/// A piece of a stream, its time, and whether it is of another shape than the one before.
type Piece = (i64, IMFSample, bool);
/// Nothing: the stream is over.
fn next(r: &IMFSourceReader, i: u32) -> Res<Option<Piece>> {
    loop {
        let (mut f, mut t, mut s) = (0, 0, None);
        unsafe { r.ReadSample(i, 0, None, Some(&mut f), Some(&mut t), Some(&mut s))? };
        if let Some(s) = s {
            // Some decoders forget to say that the picture is there.
            unsafe {
                let b = s.GetBufferByIndex(0)?;
                if b.GetCurrentLength()? == 0 {
                    b.SetCurrentLength(b.GetMaxLength()?)?
                }
            }
            let new = f & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0;
            return Ok(Some((t, s, new)));
        }
        if f & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(None);
        }
        if f & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err(Error::from(MF_E_INVALID_FILE_FORMAT).into());
        }
    }
}
fn num(t: &IMFMediaType, k: &GUID) -> u32 {
    unsafe { t.GetUINT32(k).unwrap_or(0) }
}
fn two(t: &IMFMediaType, k: &GUID) -> (u32, u32) {
    let v = unsafe { t.GetUINT64(k).unwrap_or(0) };
    ((v >> 32) as u32, v as u32)
}
fn is(t: &IMFMediaType, kind: GUID) -> bool {
    unsafe { t.GetGUID(&MF_MT_SUBTYPE) == Ok(kind) }
}
pub fn kind(major: &GUID, sub: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        Ok(t)
    }
}

// ---- How big it gets
/// What the size of a video depends on, and how its times lie.
#[derive(Clone, Debug)]
pub struct Look {
    w: f64,
    h: f64,
    fps: f64,
    secs: f64,
    /// Bits for each second of picture, and for the sound of a smaller video.
    bits: f64,
    sound: f64,
    /// How much later than its turn a picture shows. `own`: the file does not say it, so it is counted here.
    lag: i64,
    own: bool,
}
/// How much later than its turn a picture shows, at most.
fn deep(l: &[i64]) -> i64 {
    let mut s = l.to_vec();
    s.sort();
    s.iter().zip(l).map(|(s, t)| s - t).max().unwrap_or(0)
}
/// Pictures for each second. Phones leave some out, so one long gap must not count.
fn rate(l: &[i64]) -> f64 {
    let mut s = l.to_vec();
    s.sort();
    // The last ones may still wait for others between them.
    s.truncate((l.len() - l.len().min(17)).max(2));
    let mut gaps: Vec<i64> = s.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort();
    let Some(m) = gaps.get(gaps.len() / 2).copied().filter(|m| *m > 0) else {
        return 30.0;
    };
    gaps.retain(|g| (g - m).abs() <= m / 5);
    (SECOND * gaps.len() as f64 / gaps.iter().sum::<i64>() as f64).clamp(1.0, 240.0)
}
/// Bits for each second of sound: a little more than it has now, so it does not get worse twice.
fn tone(t: &IMFMediaType, want: To) -> u32 {
    let (ch, now) = (
        num(t, &MF_MT_AUDIO_NUM_CHANNELS).clamp(1, 2),
        num(t, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND) * 8,
    );
    let top = ch
        * match want {
            To::Mp3 => 128_000,
            To::Small => 64_000,
            _ => 96_000,
        };
    if now == 0 {
        top
    } else {
        (now / 4 * 5).clamp(top / 2, top)
    }
}
/// The sound of a video can stay as it is.
fn stays(t: &IMFMediaType, want: To) -> bool {
    let bits = num(t, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND) * 8;
    is(t, MFAudioFormat_AAC) && (want == To::Mp4 || want == To::Small && bits <= 160_000)
}
pub fn look(p: &Path) -> Res<Look> {
    let s = open(p, None, true)?;
    let Some((i, t)) = &s.video else {
        return Err(say("There is no picture in this file"));
    };
    let (mut times, mut lag) = (vec![], None);
    while times.len() < 300 {
        let Some((t, x, _)) = next(&s.r, *i)? else {
            break;
        };
        if times.is_empty() {
            let d = unsafe { x.GetUINT64(&MFSampleExtension_DecodeTimestamp) };
            lag = d.ok().map(|d| t - d as i64)
        }
        times.push(t)
    }
    let (mut w, mut h) = two(t, &MF_MT_FRAME_SIZE);
    // Some frames are a little bigger than what they show.
    let mut a = [0u8; 16];
    if unsafe { t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut a, None) }.is_ok() {
        let n = |i: usize| u32::from_le_bytes([a[i], a[i + 1], a[i + 2], a[i + 3]]);
        (w, h) = (n(8), n(12))
    }
    let secs = (s.long as f64 / SECOND).max(0.1);
    let all = p.metadata()?.len() as f64 * 8.0 / secs;
    let (now, sound) = s.sound.as_ref().map_or((0.0, 0.0), |(_, t)| {
        let now = num(t, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND) * 8;
        let new = if stays(t, To::Small) {
            now
        } else {
            tone(t, To::Small)
        };
        (now as f64, new as f64)
    });
    Ok(Look {
        w: w as f64,
        h: h as f64,
        fps: rate(&times),
        secs,
        bits: (all - now).max(all / 2.0),
        sound,
        own: lag.is_none(),
        lag: lag.unwrap_or_else(|| deep(&times)),
    })
}
impl Look {
    /// Picture bits for each second, and the width and height.
    fn plan(&self, q: Option<u8>, new: bool) -> (u32, u32, u32) {
        let dots = self.w * self.h;
        let bits = match q {
            // It should look like before. The newer kinds of video need fewer bits than this one.
            None => {
                let k = if new { 2.0 } else { 1.3 };
                (self.bits * k).clamp(dots * self.fps * 0.04, dots * self.fps * 0.25)
            }
            // 1.2 to 12 million bits for Full HD. Bigger pictures need more, but not as much more as they have points.
            Some(q) => {
                let q = q as f64 / 100.0;
                let k = (dots / 2_073_600.0).powf(0.75) * (self.fps / 30.0).powf(0.6);
                (1.25e6 * 10f64.powf(q) * k).min(self.bits * (0.4 + 0.45 * q))
            }
        };
        // With very few bits, fewer points look better than blocks. A recorded screen gets by with very few, so
        // its letters stay sharp. And no encoder takes more than 4096.
        let s = (bits / (dots * self.fps * 0.04).min(self.bits * 0.6))
            .sqrt()
            .min(4096.0 / self.w.max(self.h))
            .min(1.0);
        let even = |v: f64| ((v * s / 2.0).round() as u32 * 2).max(64);
        (bits as u32, even(self.w), even(self.h))
    }
    /// About how big the video gets at this place of the dial.
    pub fn guess(&self, q: u8) -> u64 {
        ((self.plan(Some(q), false).0 as f64 + self.sound) * self.secs / 8.0 * 1.01) as u64
    }
}

// ---- Writing
/// Copied pictures need the time they are decoded at. MKV and AVI don't keep it.
struct Order<T> {
    times: BinaryHeap<Reverse<i64>>,
    wait: VecDeque<(i64, T)>,
    last: Option<i64>,
}
impl<T> Order<T> {
    fn new() -> Order<T> {
        Order {
            times: BinaryHeap::new(),
            wait: VecDeque::new(),
            last: None,
        }
    }
    /// The time it shows, the time it is decoded, and the picture. No picture waits for more than 16 others.
    fn turn(&mut self, over: bool) -> Option<(i64, i64, T)> {
        if self.wait.len() < 18 && !over {
            return None;
        }
        let ((t, x), Reverse(d)) = (self.wait.pop_front()?, self.times.pop()?);
        // Never after it shows, and never two at once.
        let d = d.min(t).max(self.last.map_or(d.min(t), |l| l + 1));
        self.last = Some(d);
        Some((t, d, x))
    }
}
/// One stream on its way into the new file.
struct Lane {
    from: u32,
    to: u32,
    next: Option<Piece>,
    shift: i64,
    /// Only for pictures that are written anew: how many come in a second, and their size.
    anew: Option<(u64, u64)>,
    /// Only for copied pictures, when the file does not say when to decode them.
    own: Option<Order<IMFSample>>,
}
impl Lane {
    fn new(from: u32, to: u32) -> Lane {
        Lane {
            from,
            to,
            next: None,
            shift: 0,
            anew: None,
            own: None,
        }
    }
    fn put(&mut self, w: &IMFSinkWriter, t: i64, x: IMFSample) -> Result<()> {
        let show = t + self.shift;
        let Some(o) = &mut self.own else {
            unsafe {
                x.SetSampleTime(show)?;
                return w.WriteSample(self.to, &x);
            }
        };
        o.times.push(Reverse(t));
        o.wait.push_back((show, x));
        self.turn(w, false)
    }
    fn turn(&mut self, w: &IMFSinkWriter, over: bool) -> Result<()> {
        while let Some((t, d, x)) = self.own.as_mut().and_then(|o| o.turn(over)) {
            unsafe {
                x.SetSampleTime(t)?;
                x.SetUINT64(&MFSampleExtension_DecodeTimestamp, d as u64)?;
                w.WriteSample(self.to, &x)?
            }
        }
        Ok(())
    }
}
pub fn graphics() -> Result<(ID3D11Device, IMFDXGIDeviceManager)> {
    unsafe {
        let mut d = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d),
            None,
            None,
        )?;
        let d: ID3D11Device = d.ok_or(MF_E_UNEXPECTED)?;
        let _ = d.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        let (mut token, mut m) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut m)?;
        let m = m.ok_or(MF_E_UNEXPECTED)?;
        m.ResetDevice(&d, token)?;
        Ok((d, m))
    }
}
/// A stream goes over as it is.
fn copy(w: &IMFSinkWriter, i: u32, t: &IMFMediaType) -> Result<Lane> {
    unsafe {
        let to = w.AddStream(t)?;
        w.SetInputMediaType(to, t, None)?;
        Ok(Lane::new(i, to))
    }
}
/// How the pictures come out of the old file now, as the writer must hear it.
fn shape(r: &IMFSourceReader, i: u32, fps: u64) -> Result<IMFMediaType> {
    unsafe {
        let n = r.GetCurrentMediaType(i)?;
        n.SetUINT64(&MF_MT_FRAME_RATE, fps)?;
        // The player turns a turned video, as before. If the pictures say it too, Windows turns them as well.
        n.SetUINT32(&MF_MT_VIDEO_ROTATION, 0)?;
        // The web kinds (VP8, VP9) leave these two out.
        if n.GetUINT32(&MF_MT_INTERLACE_MODE).is_err() {
            n.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?
        }
        if n.GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO).is_err() {
            n.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?
        }
        // Bright phone videos (HLG) are made to look right on a normal screen. Windows would make them far too dark.
        if num(&n, &MF_MT_TRANSFER_FUNCTION) == MFVideoTransFunc_HLG.0 as u32 {
            n.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_2020.0 as u32)?
        }
        Ok(n)
    }
}
/// The pictures are written anew.
fn paint(
    w: &IMFSinkWriter,
    s: &Src,
    i: u32,
    t: &IMFMediaType,
    l: &Look,
    q: Option<u8>,
) -> Res<Lane> {
    unsafe {
        s.r.SetCurrentMediaType(i, None, &kind(&MFMediaType_Video, &MFVideoFormat_NV12)?)?;
        // Only after the first picture Windows knows its colours.
        let first = next(&s.r, i)?;
        // The same speed on both sides, or Windows leaves pictures out to make them fit.
        let fps = ((l.fps * 1000.0).round() as u64) << 32 | 1000;
        let n = shape(&s.r, i, fps)?;
        let new =
            is(t, MFVideoFormat_HEVC) || is(t, MFVideoFormat_VP90) || is(t, MFVideoFormat_AV1);
        // Old films can have points that are wider than high.
        let mut l = l.clone();
        if let (a @ 1.., b @ 1..) = two(&n, &MF_MT_PIXEL_ASPECT_RATIO) {
            l.w *= a as f64 / b as f64
        }
        let (bits, wide, high) = l.plan(q, new);
        let o = kind(&MFMediaType_Video, &MFVideoFormat_H264)?;
        o.SetUINT64(&MF_MT_FRAME_SIZE, (wide as u64) << 32 | high as u64)?;
        o.SetUINT64(&MF_MT_FRAME_RATE, fps)?;
        o.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
        o.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        o.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
        o.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        if num(&n, &MF_MT_VIDEO_NOMINAL_RANGE) == MFNominalRange_0_255.0 as u32 {
            o.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?
        }
        if let Ok(turn) = t.GetUINT32(&MF_MT_VIDEO_ROTATION) {
            o.SetUINT32(&MF_MT_VIDEO_ROTATION, turn)?
        }
        // Very bright and colourful videos (HDR) become normal ones.
        let trc = MFVideoTransferFunction(num(&n, &MF_MT_TRANSFER_FUNCTION) as i32);
        if [MFVideoTransFunc_2020, MFVideoTransFunc_2084].contains(&trc) {
            o.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            o.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            o.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?
        }
        let to = w.AddStream(&o)?;
        let e = attributes()?;
        e.SetUINT32(
            &CODECAPI_AVEncCommonRateControlMode,
            eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32,
        )?;
        e.SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, bits)?;
        e.SetUINT32(&CODECAPI_AVEncCommonMaxBitRate, bits / 100 * 115)?;
        // A full picture every four seconds, so jumping around stays quick.
        e.SetUINT32(&CODECAPI_AVEncMPVGOPSize, (l.fps * 4.0) as u32)?;
        w.SetInputMediaType(to, &n, &e)?;
        Ok(Lane {
            next: first,
            anew: Some((fps, n.GetUINT64(&MF_MT_FRAME_SIZE)?)),
            ..Lane::new(i, to)
        })
    }
}
/// The sound is written anew.
fn sing(w: &IMFSinkWriter, s: &Src, i: u32, t: &IMFMediaType, want: To) -> Res<Lane> {
    unsafe {
        let (hz, ch) = (
            num(t, &MF_MT_AUDIO_SAMPLES_PER_SECOND),
            num(t, &MF_MT_AUDIO_NUM_CHANNELS),
        );
        let full = matches!(want, To::Wav | To::Flac);
        let hz = match hz {
            _ if want == To::Wav => hz,
            44100 | 48000 | 88200 | 96000 | 176400 | 192000 if full => hz,
            _ if hz % 11025 == 0 => 44100,
            _ => 48000,
        };
        let ch = if full { ch } else { ch.min(2) };
        let bit = if full && num(t, &MF_MT_AUDIO_BITS_PER_SAMPLE) > 16 {
            24
        } else {
            16
        };
        let each = hz * ch * bit / 8;
        // A WAV file counts its size with a number that ends here.
        if want == To::Wav && s.long as f64 / SECOND * each as f64 > 4.2e9 {
            return Err(say("This is too long for WAV. FLAC sounds the same"));
        }
        let pcm = kind(&MFMediaType_Audio, &MFAudioFormat_PCM)?;
        for (k, v) in [
            (&MF_MT_AUDIO_SAMPLES_PER_SECOND, hz),
            (&MF_MT_AUDIO_NUM_CHANNELS, ch),
            (&MF_MT_AUDIO_BITS_PER_SAMPLE, bit),
            (&MF_MT_AUDIO_BLOCK_ALIGNMENT, ch * bit / 8),
            (&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, each),
            (&MF_MT_ALL_SAMPLES_INDEPENDENT, 1),
        ] {
            pcm.SetUINT32(k, v)?
        }
        s.r.SetCurrentMediaType(i, None, &pcm)?;
        let n = s.r.GetCurrentMediaType(i)?;
        let sub = match want {
            To::Mp3 => MFAudioFormat_MP3,
            To::Flac => MFAudioFormat_FLAC,
            _ => MFAudioFormat_AAC,
        };
        let o = if want == To::Wav {
            n.clone()
        } else {
            let all =
                MFTranscodeGetAudioOutputAvailableTypes(&sub, MFT_ENUM_FLAG_ALL.0 as u32, None)?;
            let mut best: Option<(u32, IMFMediaType)> = None;
            for k in 0..all.GetElementCount()? {
                let m: IMFMediaType = all.GetElement(k)?.cast()?;
                if num(&m, &MF_MT_AUDIO_SAMPLES_PER_SECOND) != hz
                    || num(&m, &MF_MT_AUDIO_NUM_CHANNELS) != ch
                    || num(&m, &MF_MT_AAC_PAYLOAD_TYPE) != 0
                    || want == To::Flac && num(&m, &MF_MT_AUDIO_BITS_PER_SAMPLE) != bit
                {
                    continue;
                }
                let far = (num(&m, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND) * 8).abs_diff(tone(t, want));
                if best.as_ref().is_none_or(|b| far < b.0) {
                    best = Some((far, m))
                }
            }
            best.ok_or(Error::from(MF_E_INVALIDMEDIATYPE))?.1
        };
        let to = w.AddStream(&o)?;
        w.SetInputMediaType(to, &n, None)?;
        Ok(Lane::new(i, to))
    }
}
/// Writes the file `to`. `fast`: with the graphics chip.
pub fn run(p: &Path, to: &Path, want: To, q: u8, fast: bool, step: &mut dyn FnMut(f32)) -> Res<()> {
    let film = matches!(want, To::Mp4 | To::Small);
    let l = if film { Some(look(p)?) } else { None };
    let mut s = open(p, None, film)?;
    let of = |k: GUID| s.video.as_ref().is_some_and(|v| is(&v.1, k));
    let same = want == To::Mp4 && of(MFVideoFormat_H264);
    let mut chip = None;
    if film && fast && !same {
        let c = graphics()?.1;
        // VP9 pictures from the graphics chip need a third of a second each on their way back into it.
        if !of(MFVideoFormat_VP90) {
            s = open(p, Some(&c), true)?
        }
        chip = Some(c)
    }
    let mut lanes = vec![];
    let w = unsafe {
        let a = attributes()?;
        let c = match want {
            To::Mp3 => MFTranscodeContainerType_MP3,
            To::Wav => MFTranscodeContainerType_WAVE,
            To::Flac => MFTranscodeContainerType_FLAC,
            _ => MFTranscodeContainerType_MPEG4,
        };
        a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &c)?;
        a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, fast as u32)?;
        if let Some(c) = &chip {
            a.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, c)?
        }
        MFCreateSinkWriterFromURL(&HSTRING::from(to), None, &a)?
    };
    let mut late = 0;
    if let (Some((i, t)), Some(l)) = (&s.video, &l) {
        lanes.push(if same {
            // The first picture shows later than it is decoded. The sound waits for it.
            late = l.lag;
            let mut v = copy(&w, *i, t)?;
            if l.own {
                v.shift = l.lag;
                v.own = Some(Order::new())
            }
            v
        } else {
            let mut v = paint(&w, &s, *i, t, l, (want == To::Small).then_some(q))?;
            if !l.own {
                v.shift = -l.lag
            }
            v
        })
    }
    match &s.sound {
        Some((i, t)) => {
            let mut a = if stays(t, want) {
                copy(&w, *i, t)?
            } else {
                sing(&w, &s, *i, t, want)?
            };
            a.shift = late;
            lanes.push(a)
        }
        None if film => {}
        None => return Err(say("There is no sound in this file")),
    }
    unsafe { w.BeginWriting()? };
    for l in lanes.iter_mut().filter(|l| l.next.is_none()) {
        l.next = next(&s.r, l.from)?
    }
    // Always the earliest piece, so picture and sound lie side by side.
    while let Some(l) = lanes
        .iter_mut()
        .filter(|l| l.next.is_some())
        .min_by_key(|l| l.next.as_ref().map(|n| n.0))
    {
        go()?;
        let Some((t, x, new)) = l.next.take() else {
            break;
        };
        step((t as f32 / s.long.max(1) as f32).min(1.0));
        // Recorded video calls change their size on the way. Graphics chips spoil the pictures after that.
        if let (true, Some((fps, size))) = (new, l.anew) {
            let n = shape(&s.r, l.from, fps)?;
            let now = unsafe { n.GetUINT64(&MF_MT_FRAME_SIZE)? };
            // Some only say the same size again.
            if now != size {
                if fast {
                    return Err(say("This video changes its size on the way"));
                }
                unsafe { w.SetInputMediaType(l.to, &n, None)? }
                l.anew = Some((fps, now))
            }
        }
        l.put(&w, t, x)?;
        l.next = next(&s.r, l.from)?
    }
    for l in &mut lanes {
        l.turn(&w, true)?
    }
    unsafe { w.Finalize()? };
    Ok(())
}
/// Writes a video or a sound anew. `q` is the place of the dial, for a smaller video.
pub fn make(p: &Path, to: &Path, want: To, q: u8, step: &mut dyn FnMut(f32)) -> Res<()> {
    match run(p, to, want, q, true, step) {
        // The graphics chip is much faster, but it can't do everything. Then it starts again without it.
        // A cancel has no words, and a full drive stays full.
        Err(e) if !["", FULL].contains(&e.0.as_str()) && matches!(want, To::Mp4 | To::Small) => {
            run(p, to, want, q, false, step)
        }
        r => r,
    }
}
/// A song keeps its title, its singer and its album, and an MP3 also its cover.
pub fn names(from: &Path, to: &Path) -> Result<()> {
    unsafe {
        let open = |p: &Path, how| -> Result<IPropertyStore> {
            SHGetPropertyStoreFromParsingName(&HSTRING::from(p), None, how)
        };
        let old = open(from, GPS_BESTEFFORT)?;
        let mut all = vec![];
        for k in [
            PKEY_Title,
            PKEY_Music_Artist,
            PKEY_Music_AlbumTitle,
            PKEY_Music_AlbumArtist,
            PKEY_Music_TrackNumber,
            PKEY_Music_Genre,
            PKEY_Media_Year,
            PKEY_ThumbnailStream,
        ] {
            let v = old.GetValue(&k)?;
            if !v.is_empty() {
                all.push((k, v))
            }
        }
        if all.is_empty() {
            return Ok(());
        }
        let new = open(to, GPS_READWRITE)?;
        for (k, v) in &all {
            // Not every kind of file can hold everything.
            let _ = new.SetValue(k, v);
        }
        new.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Pictures that wait for later ones still get rising decode times, and none after it shows.
    #[test]
    fn decode_times() {
        let shown: Vec<i64> = [0, 4, 2, 1, 3, 8, 6, 5, 7, 9].map(|i| i * 333).into();
        let late = deep(&shown);
        assert_eq!(late, 666);
        let mut o = Order::new();
        for (i, t) in shown.iter().enumerate() {
            o.times.push(Reverse(*t));
            o.wait.push_back((t + late, i));
            assert!(o.turn(false).is_none())
        }
        let all: Vec<_> = std::iter::from_fn(|| o.turn(true)).collect();
        assert_eq!(all.len(), shown.len());
        assert!(all.windows(2).all(|w| w[0].1 < w[1].1 && w[0].2 < w[1].2));
        assert!(all.iter().all(|(t, d, _)| d <= t))
    }
    #[test]
    fn speed() {
        let t = |l: &[i64]| rate(&l.iter().map(|ms| ms * 10_000).collect::<Vec<_>>());
        let even: Vec<i64> = (0..100).map(|i| i * 100 / 3).collect();
        assert!((t(&even) - 30.0).abs() < 0.3);
        // One pause of two seconds changes nothing.
        let gap: Vec<i64> = even.iter().map(|m| m + (*m > 900) as i64 * 2000).collect();
        assert!((t(&gap) - 30.0).abs() < 0.3);
        assert_eq!((t(&[]), t(&[0])), (30.0, 30.0))
    }
    #[test]
    fn dial() {
        let l = Look {
            w: 1920.0,
            h: 1080.0,
            fps: 30.0,
            secs: 60.0,
            bits: 17e6,
            sound: 128e3,
            lag: 0,
            own: false,
        };
        let all: Vec<u64> = (0..=100).map(|q| l.guess(q)).collect();
        assert!(all.windows(2).all(|w| w[0] < w[1]) && all[100] < 17_000_000 / 8 * 60);
        assert_eq!(l.plan(Some(64), false).1, 1920);
        assert!(l.plan(Some(0), false).1 < 1500);
        // A recorded screen has few bits, and its letters must stay readable.
        let screen = Look {
            bits: 2e5,
            ..l.clone()
        };
        assert_eq!(screen.plan(Some(64), false).1, 1920);
        assert!(screen.plan(Some(0), false).1 > 1500);
        // A small video still gets smaller, and a giant one fits into the encoder.
        assert!(
            Look {
                bits: 1e6,
                ..l.clone()
            }
            .guess(100)
                < 1_128_000 / 8 * 60
        );
        assert_eq!(
            Look {
                w: 7680.0,
                h: 4320.0,
                bits: 1e8,
                ..l
            }
            .plan(None, true)
            .1,
            4096
        )
    }
}
