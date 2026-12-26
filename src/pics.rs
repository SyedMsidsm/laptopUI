//! Pictures: read, turn upright, write as PNG, JPG, WEBP or SVG, and make smaller. Windows does most of it.
use crate::convert::{Fail, Res, say};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Imaging::*,
        System::Com::{StructuredStorage::*, *},
        UI::Shell::SHCreateMemStream,
    },
    core::*,
};

/// Red, green, blue, see-through: four bytes for each point.
#[derive(Clone)]
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}
fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
fn bad<T>(_: T) -> Fail {
    say("This picture is damaged, or of a kind I can't read")
}
impl Img {
    pub fn clear(&self) -> bool {
        self.px.chunks_exact(4).any(|p| p[3] < 255)
    }
    /// On white, for formats that know no see-through.
    fn flat(&self) -> Vec<u8> {
        self.px
            .chunks_exact(4)
            .flat_map(|p| {
                let a = p[3] as u32;
                [p[0], p[1], p[2]].map(|v| ((v as u32 * a + 255 * (255 - a) + 127) / 255) as u8)
            })
            .collect()
    }
    /// The same picture, at most this long at its longer side.
    pub fn fit(&self, most: u32) -> Img {
        let long = self.w.max(self.h);
        if long <= most {
            return self.clone();
        }
        let f = |v: u32| ((v as u64 * most as u64 / long as u64) as u32).max(1);
        let (w, h) = (f(self.w), f(self.h));
        let go = || -> Result<Img> {
            unsafe {
                let k = factory()?;
                let b = k.CreateBitmapFromMemory(
                    self.w,
                    self.h,
                    &GUID_WICPixelFormat32bppRGBA,
                    self.w * 4,
                    &self.px,
                )?;
                // See-through edges only mix well when the colours are weighed by them.
                let p = k.CreateFormatConverter()?;
                p.Initialize(
                    &b,
                    &GUID_WICPixelFormat32bppPRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )?;
                let s = k.CreateBitmapScaler()?;
                s.Initialize(&p, w, h, WICBitmapInterpolationModeFant)?;
                pixels(&k, &s.cast()?)
            }
        };
        go().unwrap_or_else(|_| self.clone())
    }
}
fn pixels(k: &IWICImagingFactory, s: &IWICBitmapSource) -> Result<Img> {
    unsafe {
        let c = k.CreateFormatConverter()?;
        c.Initialize(
            s,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w as u64 * h as u64 > 400_000_000 {
            return Err(E_FAIL.into());
        }
        let mut px = vec![0; w as usize * h as usize * 4];
        c.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        Ok(Img { w, h, px })
    }
}
/// How the camera was held, 1 to 8.
fn held(f: &IWICBitmapFrameDecode) -> u16 {
    unsafe {
        let Ok(q) = f.GetMetadataQueryReader() else {
            return 1;
        };
        let mut v = PROPVARIANT::default();
        match q.GetMetadataByName(w!("System.Photo.Orientation"), &mut v) {
            Ok(()) => u16::try_from(&v).unwrap_or(1),
            Err(_) => 1,
        }
    }
}
/// How a photo was held, and the exact meaning of its colours when it is not the usual one.
pub fn facts(b: &[u8]) -> (u16, Option<Vec<u8>>) {
    let go = || -> Result<(u16, Option<Vec<u8>>)> {
        unsafe {
            let s = SHCreateMemStream(Some(b)).ok_or(E_FAIL)?;
            let k = factory()?;
            let d =
                k.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let f = d.GetFrame(0)?;
            Ok((held(&f), profile(&k, &f).ok()))
        }
    };
    go().unwrap_or((1, None))
}
fn profile(k: &IWICImagingFactory, f: &IWICBitmapFrameDecode) -> Result<Vec<u8>> {
    unsafe {
        let c = k.CreateColorContext()?;
        let mut n = 0;
        f.GetColorContexts(&mut [Some(c.clone())], &mut n)?;
        if n == 0 || c.GetType()? != WICColorContextProfile {
            return Err(E_FAIL.into());
        }
        let mut n = 0;
        let _ = c.GetProfileBytes(&mut [], &mut n);
        let mut b = vec![0; n as usize];
        c.GetProfileBytes(&mut b, &mut n)?;
        // Only for red, green and blue.
        if b.get(16..20) == Some(b"RGB ") {
            Ok(b)
        } else {
            Err(E_FAIL.into())
        }
    }
}
pub fn load(path: &Path) -> Res<Img> {
    read(&std::fs::read(path)?)
}
pub fn read(b: &[u8]) -> Res<Img> {
    decode(b, true)
}
/// The points as they lie in the file: not turned, and without its own meaning of the colours. A PDF wants it so.
pub fn plain(b: &[u8]) -> Res<Img> {
    decode(b, false)
}
fn decode(b: &[u8], right: bool) -> Res<Img> {
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        let i = webp::Decoder::new(b).decode().ok_or_else(|| bad(()))?;
        let px = if i.is_alpha() {
            i.to_vec()
        } else {
            i.chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect()
        };
        return Ok(Img {
            w: i.width(),
            h: i.height(),
            px,
        });
    }
    let go = || -> Result<Img> {
        unsafe {
            let k = factory()?;
            let s = SHCreateMemStream(Some(b)).ok_or(E_FAIL)?;
            let d =
                k.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let f = d.GetFrame(0)?;
            let mut src: IWICBitmapSource = f.cast()?;
            // Phones save a wider range of colours. Other programs expect the usual one.
            if let (true, Ok(t)) = (right, usual(&k, &f)) {
                src = t
            }
            let turn = match if right { held(&f) } else { 1 } {
                2 => WICBitmapTransformFlipHorizontal,
                3 => WICBitmapTransformRotate180,
                4 => WICBitmapTransformFlipVertical,
                5 => WICBitmapTransformOptions(
                    WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0,
                ),
                6 => WICBitmapTransformRotate90,
                7 => WICBitmapTransformOptions(
                    WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0,
                ),
                8 => WICBitmapTransformRotate270,
                _ => WICBitmapTransformRotate0,
            };
            if turn != WICBitmapTransformRotate0 {
                // Turning reads the picture in columns, so it has to be in memory first.
                let all = k.CreateBitmapFromSource(&src, WICBitmapCacheOnLoad)?;
                let r = k.CreateBitmapFlipRotator()?;
                r.Initialize(&all, turn)?;
                src = r.cast()?
            }
            pixels(&k, &src)
        }
    };
    go().map_err(bad)
}
fn usual(k: &IWICImagingFactory, f: &IWICBitmapFrameDecode) -> Result<IWICBitmapSource> {
    unsafe {
        let from = k.CreateColorContext()?;
        let mut n = 0;
        f.GetColorContexts(&mut [Some(from.clone())], &mut n)?;
        let to = k.CreateColorContext()?;
        to.InitializeFromExifColorSpace(1)?;
        if n == 0 || from.GetType()? != WICColorContextProfile {
            return Err(E_FAIL.into());
        }
        let t = k.CreateColorTransformer()?;
        t.Initialize(f, &from, &to, &GUID_WICPixelFormat32bppBGRA)?;
        t.cast()
    }
}

// ---- Writing
/// Writes with one of Windows' own encoders.
fn windows(
    kind: &GUID,
    px: &[u8],
    (w, h): (u32, u32),
    as_: &GUID,
    q: Option<f32>,
    inks: Option<&[u32]>,
) -> Result<Vec<u8>> {
    unsafe {
        let k = factory()?;
        let s = SHCreateMemStream(None).ok_or(E_FAIL)?;
        let e = k.CreateEncoder(kind, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let (mut f, mut bag) = (None, None);
        e.CreateNewFrame(&mut f, &mut bag)?;
        let f = f.ok_or(E_FAIL)?;
        if let (Some(q), Some(b)) = (q, &bag) {
            let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let o = PROPBAG2 {
                pstrName: PWSTR(name.as_mut_ptr()),
                ..Default::default()
            };
            b.Write(1, &o, &q.into())?
        }
        f.Initialize(bag.as_ref())?;
        f.SetSize(w, h)?;
        let mut fmt = *as_;
        if let Some(c) = inks {
            let p = k.CreatePalette()?;
            p.InitializeCustom(c)?;
            f.SetPalette(&p)?
        }
        f.SetPixelFormat(&mut fmt)?;
        if fmt != *as_ {
            return Err(E_FAIL.into());
        }
        let line = px.len() as u32 / h;
        f.WritePixels(h, line, px)?;
        f.Commit()?;
        e.Commit()?;
        let mut st = STATSTG::default();
        s.Stat(&mut st, STATFLAG_NONAME)?;
        s.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0; st.cbSize as usize];
        s.Read(out.as_mut_ptr() as _, out.len() as u32, None).ok()?;
        Ok(out)
    }
}
pub fn blue_first(px: &[u8], n: usize) -> Vec<u8> {
    let mut v = px.to_vec();
    v.chunks_exact_mut(n).for_each(|p| p.swap(0, 2));
    v
}
fn wrote(r: Result<Vec<u8>>) -> Res<Vec<u8>> {
    r.map_err(|e| {
        say(&format!(
            "Windows could not write this picture ({})",
            e.message()
        ))
    })
}
pub fn png(i: &Img) -> Res<Vec<u8>> {
    let size = (i.w, i.h);
    wrote(if i.clear() {
        windows(
            &GUID_ContainerFormatPng,
            &blue_first(&i.px, 4),
            size,
            &GUID_WICPixelFormat32bppBGRA,
            None,
            None,
        )
    } else {
        windows(
            &GUID_ContainerFormatPng,
            &blue_first(&i.flat(), 3),
            size,
            &GUID_WICPixelFormat24bppBGR,
            None,
            None,
        )
    })
}
pub fn jpg(i: &Img, q: f32) -> Res<Vec<u8>> {
    let (px, size) = (blue_first(&i.flat(), 3), (i.w, i.h));
    wrote(windows(
        &GUID_ContainerFormatJpeg,
        &px,
        size,
        &GUID_WICPixelFormat24bppBGR,
        Some(q),
        None,
    ))
}
/// A JPG with only grey in it.
pub fn grey(i: &Img, q: f32) -> Res<Vec<u8>> {
    let px: Vec<u8> = i.px.iter().step_by(4).copied().collect();
    wrote(windows(
        &GUID_ContainerFormatJpeg,
        &px,
        (i.w, i.h),
        &GUID_WICPixelFormat8bppGray,
        Some(q),
        None,
    ))
}
pub fn webp(i: &Img, q: f32) -> Res<Vec<u8>> {
    // WEBP can not hold more than this.
    let i = i.fit(16383);
    let e = webp::Encoder::from_rgba(&i.px, i.w, i.h);
    let b = e
        .encode_simple(false, q * 100.0)
        .map_err(|_| say("This picture could not be saved as WEBP"))?;
    Ok(b.to_vec())
}
/// Lines and areas instead of points: good for logos, not for photos.
pub fn trace(i: &Img) -> Res<String> {
    use vtracer::{ColorImage, Config};
    // shortcut: at most 1200 points a side, more only makes the file bigger.
    let mut i = i.fit(1200);
    // In a photo every colour melts into the next one, and all would become one shape. A drawing keeps its exact colours.
    let mut all: Vec<&[u8]> = i.px.chunks_exact(4).collect();
    all.sort_unstable();
    all.dedup();
    if all.len() > 2000 {
        let c = color_quant::NeuQuant::new(10, 32, &i.px);
        for p in i.px.chunks_exact_mut(4) {
            c.map_pixel(p)
        }
    }
    let c = Config {
        layer_difference: 20,
        ..Config::default()
    };
    let no = |_| say("This picture could not be turned into lines");
    c.build()
        .map_err(no)?
        .to_svg(&ColorImage {
            pixels: i.px,
            width: i.w as usize,
            height: i.h as usize,
        })
        .map_err(no)
}
/// Fewer colours, mixed from small dots, for a PNG that must stay a PNG.
fn few(i: &Img, n: usize, dots: bool) -> Res<Vec<u8>> {
    // Looks at every tenth point at most, so big pictures are quick too.
    let c = color_quant::NeuQuant::new(10, n, &i.px);
    let map = c.color_map_rgba();
    let w = i.w as usize;
    let mut out = Vec::with_capacity(i.px.len() / 4);
    let (mut now, mut next) = (vec![[0f32; 4]; w + 2], vec![[0f32; 4]; w + 2]);
    let clear = i.clear();
    for row in i.px.chunks_exact(w * 4) {
        for (x, p) in row.chunks_exact(4).enumerate() {
            let mut v = [0u8; 4];
            for k in 0..4 {
                v[k] = (p[k] as f32 + now[x + 1][k]).round().clamp(0.0, 255.0) as u8
            }
            // Fully clear and fully solid points stay that way.
            if p[3] == 0 || p[3] == 255 {
                v[3] = p[3]
            }
            let at = c.index_of(&v);
            out.push(at as u8);
            if !dots || (clear && p[3] < 255) {
                continue;
            }
            for k in 0..3 {
                // Seven eighths of the mistake, so it never runs away.
                let e = (v[k] as f32 - map[at * 4 + k] as f32) * 0.875 / 16.0;
                now[x + 2][k] += e * 7.0;
                next[x][k] += e * 3.0;
                next[x + 1][k] += e * 5.0;
                next[x + 2][k] += e
            }
        }
        std::mem::swap(&mut now, &mut next);
        next.fill([0.0; 4])
    }
    let inks: Vec<u32> = map
        .chunks_exact(4)
        .map(|c| {
            let a = if c[3] > 250 {
                255
            } else if c[3] < 5 {
                0
            } else {
                c[3]
            };
            u32::from_be_bytes([a, c[0], c[1], c[2]])
        })
        .collect();
    wrote(windows(
        &GUID_ContainerFormatPng,
        &out,
        (i.w, i.h),
        &GUID_WICPixelFormat8bppIndexed,
        None,
        Some(&inks),
    ))
}
/// The smaller picture and its ending, for 0 (tiny) to 100 (best). It should be smaller than `most`.
pub fn small(i: &Img, ext: &str, q: u8, most: u64) -> Res<(Vec<u8>, String)> {
    let f = q as f32 / 100.0;
    // Under 40 it also gets fewer points.
    let i = &i.fit((i.w.max(i.h) as f32 * (0.35 + 0.65 * (f / 0.4).min(1.0))) as u32 + 1);
    let k = 0.3 + 0.6 * f;
    Ok(match ext {
        "webp" => (webp(i, k)?, ext.into()),
        "jpg" | "jpeg" => (jpg(i, k)?, ext.into()),
        "png" => {
            let n = (32.0 + 224.0 * (f / 0.6).min(1.0)) as usize;
            let mut b = few(i, n, true)?;
            // Logos and drawings pack better without the dots.
            if b.len() as u64 * 2 > most {
                let c = few(i, n, false)?;
                if c.len() < b.len() {
                    b = c
                }
            }
            (b, ext.into())
        }
        // BMP and TIF can not be small, so these change.
        _ if i.clear() => (few(i, 256, true)?, "png".into()),
        _ => (jpg(i, k)?, "jpg".into()),
    })
}

// ---- SVG
fn tree(path: &Path) -> Res<svg2pdf::usvg::Tree> {
    let mut o = svg2pdf::usvg::Options {
        resources_dir: path.parent().map(Into::into),
        ..Default::default()
    };
    // Files beside it and on the net stay closed: only what is inside the drawing counts.
    o.image_href_resolver.resolve_string = Box::new(|_, _| None);
    o.fontdb_mut().load_system_fonts();
    svg2pdf::usvg::Tree::from_data(&std::fs::read(path)?, &o)
        .map_err(|_| say("This SVG is damaged"))
}
pub fn svg(path: &Path) -> Res<Img> {
    use resvg::tiny_skia::{Pixmap, Transform};
    let t = tree(path)?;
    let (w, h) = (t.size().width(), t.size().height());
    // A drawing has no real size. Small ones get enough points to look sharp.
    let k = (1600.0 / w.max(h)).clamp(1.0, 64.0).min(12000.0 / w.max(h));
    let (pw, ph) = ((w * k).ceil() as u32, (h * k).ceil() as u32);
    let mut p = Pixmap::new(pw.max(1), ph.max(1)).ok_or_else(|| bad(()))?;
    resvg::render(&t, Transform::from_scale(k, k), &mut p.as_mut());
    Ok(Img {
        w: p.width(),
        h: p.height(),
        px: p
            .pixels()
            .iter()
            .flat_map(|c| {
                let c = c.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    })
}
pub fn svg_pdf(path: &Path) -> Res<Vec<u8>> {
    svg2pdf::to_pdf(&tree(path)?, Default::default(), Default::default())
        .map_err(|_| say("This SVG could not become a PDF"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn smooth_photo_keeps_its_shapes() {
        let px = (0..200 * 200u32)
            .flat_map(|i| [(i % 200) as u8, (i / 200) as u8, 90, 255])
            .collect();
        let s = trace(&Img { w: 200, h: 200, px }).ok().unwrap();
        assert!(s.matches("<path").count() > 5, "{s}")
    }
}
