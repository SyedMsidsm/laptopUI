//! Text on paper: Windows' own PDF printer writes the file, so every letter stays a letter, Urdu too.
use crate::{
    convert::{Res, say},
    gfx::rtl,
    words::{Block, Doc, Line, Run, plain, run},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectWrite::*,
            Dxgi::IDXGIDevice,
            Imaging::*,
        },
        Storage::Xps::Printing::*,
        System::Com::*,
        UI::Shell::SHCreateMemStream,
    },
    core::*,
};
use windows_numerics::Vector2;

/// A4, in units of 1/96 inch.
const A4: (f32, f32) = (793.7, 1122.5);
const EDGE: f32 = 84.0;
const WIDE: f32 = A4.0 - 2.0 * EDGE;

struct Paper {
    dc: ID2D1DeviceContext,
    write: IDWriteFactory,
    out: ID2D1PrintControl,
    ink: ID2D1SolidColorBrush,
    page: Option<ID2D1CommandList>,
    y: f32,
}
pub fn print(d: &Doc, to: &Path) -> Res<()> {
    let name = |e: Error| {
        say(&format!(
            "Windows' own PDF printer did not work ({})",
            e.message().trim()
        ))
    };
    let s = unsafe { SHCreateMemStream(None) }.ok_or_else(|| name(E_FAIL.into()))?;
    draw(d, &s).map_err(name)?;
    // The printer writes a moment longer than this program draws.
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let b = all(&s).map_err(name)?;
        if b[b.len().saturating_sub(64)..]
            .windows(5)
            .any(|w| w == b"%%EOF")
        {
            return Ok(std::fs::write(to, b)?);
        }
        if Instant::now() > end {
            return Err(say("Windows' own PDF printer did not answer"));
        }
        crate::convert::go()?;
        std::thread::sleep(Duration::from_millis(40))
    }
}
/// Everything that is in the stream by now. The copy has its own place, so the printer is not disturbed.
fn all(s: &IStream) -> Result<Vec<u8>> {
    unsafe {
        let s = s.Clone()?;
        let mut st = STATSTG::default();
        s.Stat(&mut st, STATFLAG_NONAME)?;
        s.Seek(0, STREAM_SEEK_SET, None)?;
        let mut b = vec![0; st.cbSize as usize];
        s.Read(b.as_mut_ptr().cast(), b.len() as u32, None).ok()?;
        Ok(b)
    }
}
fn draw(d: &Doc, s: &IStream) -> Result<()> {
    unsafe {
        let mut dev = None;
        // By the processor: this must also work without a graphics card.
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
        let dx: IDXGIDevice = dev.ok_or(E_FAIL)?.cast()?;
        let f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dev = f.CreateDevice(&dx)?;
        let dc = dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let k: IPrintDocumentPackageTargetFactory = CoCreateInstance(
            &PrintDocumentPackageTargetFactory,
            None,
            CLSCTX_INPROC_SERVER,
        )?;
        let job = k.CreateDocumentPackageTargetForPrintJob(
            w!("Microsoft Print to PDF"),
            w!("Quanta"),
            s,
            None,
        )?;
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let out = dev.CreatePrintControl(&wic, &job, None)?;
        let ink = dc.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 0.07,
                g: 0.07,
                b: 0.07,
                a: 1.0,
            },
            None,
        )?;
        let mut p = Paper {
            dc,
            write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            out,
            ink,
            page: None,
            y: EDGE,
        };
        let r = p.all(d);
        r.and_then(|()| p.turn()).and_then(|()| p.out.Close())
    }
}
struct Look {
    size: f32,
    font: PCWSTR,
    before: f32,
    after: f32,
    /// How far from the edge.
    by: f32,
    mark: String,
}
impl Paper {
    /// Ends this page.
    fn turn(&mut self) -> Result<()> {
        if self.page.is_none() {
            self.start()?
        }
        let Some(p) = self.page.take() else {
            return Ok(());
        };
        unsafe {
            self.dc.EndDraw(None, None)?;
            p.Close()?;
            self.out.AddPage(
                &p,
                D2D_SIZE_F {
                    width: A4.0,
                    height: A4.1,
                },
                None,
                None,
                None,
            )
        }
    }
    fn start(&mut self) -> Result<()> {
        unsafe {
            let c = self.dc.CreateCommandList()?;
            self.dc.SetTarget(&c);
            self.dc.BeginDraw();
            self.page = Some(c)
        }
        self.y = EDGE;
        Ok(())
    }
    fn room(&mut self, h: f32) -> Result<()> {
        if self.page.is_some() && self.y + h > A4.1 - EDGE {
            self.turn()?
        }
        if self.page.is_none() {
            self.start()?
        }
        Ok(())
    }
    fn lay(&self, l: &[Run], size: f32, font: PCWSTR, wide: f32) -> Result<IDWriteTextLayout> {
        let t = plain(l);
        let v: Vec<u16> = t.encode_utf16().collect();
        unsafe {
            let f = self.write.CreateTextFormat(
                font,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            f.SetIncrementalTabStop(size * 2.6)?;
            if rtl(&t) {
                f.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?
            }
            let o = self.write.CreateTextLayout(&v, &f, wide, 1e6)?;
            let mut at = 0;
            for r in l {
                let n = r.t.encode_utf16().count() as u32;
                let to = DWRITE_TEXT_RANGE {
                    startPosition: at,
                    length: n,
                };
                if r.bold {
                    o.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, to)?
                }
                if r.slant {
                    o.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, to)?
                }
                at += n
            }
            Ok(o)
        }
    }
    /// A paragraph, over as many pages as it needs.
    fn text(&mut self, l: &[Run], k: &Look) -> Result<()> {
        if self.page.is_some() {
            self.y += k.before
        }
        let mut rest: Line = l.to_vec();
        if rest.is_empty() {
            rest.push(run(" "))
        }
        let mut first = true;
        let urdu = rtl(&plain(&rest));
        while !rest.is_empty() {
            let o = self.lay(&rest, k.size, k.font, WIDE - k.by)?;
            let m = lines(&o, &rest)?;
            // A heading never stays alone at the bottom.
            let need =
                m.first().map_or(0.0, |l| l.height) * if k.before > 10.0 { 3.5 } else { 1.0 };
            self.room(need)?;
            let (mut h, mut fits, mut chars) = (0.0, 0, 0);
            for l in &m {
                if self.y + h + l.height > A4.1 - EDGE + 0.5 {
                    break;
                }
                h += l.height;
                fits += 1;
                chars += l.length
            }
            let fits = fits.max(1);
            let now = if fits < m.len() && chars > 0 {
                cut(&mut rest, chars)
            } else {
                std::mem::take(&mut rest)
            };
            let o = self.lay(&now, k.size, k.font, WIDE - k.by)?;
            let x = if urdu { EDGE } else { EDGE + k.by };
            unsafe {
                if first && !k.mark.is_empty() {
                    let g = self.lay(&[run(&k.mark)], k.size, k.font, k.by - 6.0)?;
                    g.SetTextAlignment(if urdu {
                        DWRITE_TEXT_ALIGNMENT_LEADING
                    } else {
                        DWRITE_TEXT_ALIGNMENT_TRAILING
                    })?;
                    let x = if urdu { A4.0 - EDGE - k.by + 6.0 } else { EDGE };
                    self.dc.DrawTextLayout(
                        Vector2 { X: x, Y: self.y },
                        &g,
                        &self.ink,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    )
                }
                self.dc.DrawTextLayout(
                    Vector2 { X: x, Y: self.y },
                    &o,
                    &self.ink,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                )
            }
            first = false;
            self.y += h;
            if !rest.is_empty() {
                self.turn()?
            }
        }
        self.y += k.after;
        Ok(())
    }
    /// A row, over as many pages as its tallest cell needs.
    fn row(&mut self, r: &[Line]) -> Result<()> {
        let w = WIDE / r.len().max(1) as f32;
        let most = A4.1 - 2.0 * EDGE - 10.0;
        let mut rest = r.to_vec();
        loop {
            let mut now = vec![];
            for c in &mut rest {
                let o = self.lay(c, 13.5, w!("Segoe UI"), w - 16.0)?;
                let (mut h, mut chars) = (0.0, 0);
                for l in lines(&o, c)? {
                    h += l.height;
                    if h > most && chars > 0 {
                        break;
                    }
                    chars += l.length
                }
                now.push(cut(c, chars))
            }
            self.part(&now, w)?;
            if rest.iter().all(Vec::is_empty) {
                return Ok(());
            }
        }
    }
    /// The part of a row that fits on one page.
    fn part(&mut self, r: &[Line], w: f32) -> Result<()> {
        let all: Result<Vec<_>> = r
            .iter()
            .map(|c| self.lay(c, 13.5, w!("Segoe UI"), w - 16.0))
            .collect();
        let all = all?;
        let mut h = 0f32;
        for o in &all {
            let mut m = DWRITE_TEXT_METRICS::default();
            unsafe { o.GetMetrics(&mut m)? };
            h = h.max(m.height)
        }
        let h = h + 10.0;
        self.room(h)?;
        // The first cell of an Urdu row stands at the right.
        let urdu = r.iter().any(|c| rtl(&plain(c)));
        for (i, o) in all.iter().enumerate() {
            let x = EDGE + w * if urdu { r.len() - 1 - i } else { i } as f32;
            let b = D2D_RECT_F {
                left: x,
                top: self.y,
                right: x + w,
                bottom: self.y + h,
            };
            unsafe {
                self.dc.DrawRectangle(&b, &self.ink, 0.5, None);
                self.dc.DrawTextLayout(
                    Vector2 {
                        X: x + 8.0,
                        Y: self.y + 5.0,
                    },
                    o,
                    &self.ink,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                )
            }
        }
        self.y += h;
        Ok(())
    }
    fn pic(&mut self, b: &[u8]) -> Result<()> {
        let Ok(i) = crate::pics::read(b) else {
            return Ok(());
        };
        let k = (WIDE / i.w as f32)
            .min((A4.1 - 2.0 * EDGE) / i.h as f32)
            .min(1.0);
        let (w, h) = (i.w as f32 * k, i.h as f32 * k);
        self.room(h)?;
        let px: Vec<u8> =
            i.px.chunks_exact(4)
                .flat_map(|p| {
                    let a = p[3] as u32;
                    let m = |v: u8| (v as u32 * a / 255) as u8;
                    [m(p[2]), m(p[1]), m(p[0]), p[3]]
                })
                .collect();
        let f = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        unsafe {
            let m = self.dc.CreateBitmap(
                D2D_SIZE_U {
                    width: i.w,
                    height: i.h,
                },
                Some(px.as_ptr().cast()),
                i.w * 4,
                &f,
            )?;
            let to = D2D_RECT_F {
                left: EDGE,
                top: self.y,
                right: EDGE + w,
                bottom: self.y + h,
            };
            self.dc.DrawBitmap(
                &m,
                Some(&to),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            )
        }
        self.y += h + 10.0;
        Ok(())
    }
    fn all(&mut self, d: &Doc) -> Result<()> {
        let mut count = crate::words::Count::default();
        let mut rows = false;
        for b in d {
            let n = count.next(b);
            if std::mem::replace(&mut rows, matches!(b, Block::Row(_))) && !rows {
                self.y += 12.0
            }
            let mut k = Look {
                size: 14.67,
                font: w!("Segoe UI"),
                before: 0.0,
                after: 7.0,
                by: 0.0,
                mark: String::new(),
            };
            match b {
                Block::Head(h, l) => {
                    k.size = [28.0, 22.0, 18.5, 16.5, 15.5, 15.0][(*h as usize - 1).min(5)];
                    k.before = 14.0;
                    let l: Line = l
                        .iter()
                        .map(|r| Run {
                            bold: true,
                            ..r.clone()
                        })
                        .collect();
                    self.text(&l, &k)?
                }
                // An empty line in a text file is only air.
                Block::Para(l) if l.is_empty() => {
                    if self.page.is_some() {
                        self.y += 10.0
                    }
                }
                Block::Para(l) => self.text(l, &k)?,
                Block::Item(num, deep, l) => {
                    k.by = 28.0 + 24.0 * *deep as f32;
                    k.after = 3.0;
                    k.mark = if *num { format!("{n}.") } else { "•".into() };
                    self.text(l, &k)?
                }
                Block::Row(r) => self.row(r)?,
                Block::Code(t) => {
                    k.font = w!("Consolas");
                    k.size = 13.0;
                    self.text(&[run(t)], &k)?
                }
                Block::Pic(b, _) => self.pic(b)?,
                Block::Page => {
                    if self.page.is_some() {
                        self.turn()?
                    }
                }
            }
        }
        Ok(())
    }
}
fn lines(o: &IDWriteTextLayout, l: &[Run]) -> Result<Vec<DWRITE_LINE_METRICS>> {
    let mut n = 0;
    let mut m = vec![DWRITE_LINE_METRICS::default(); plain(l).encode_utf16().count() + 1];
    unsafe { o.GetLineMetrics(Some(&mut m), &mut n)? };
    m.truncate(n as usize);
    Ok(m)
}
/// Takes the first letters off, counted the way Windows counts them.
fn cut(l: &mut Line, chars: u32) -> Line {
    let (mut out, mut left) = (vec![], chars as usize);
    while left > 0 && !l.is_empty() {
        let n = l[0].t.encode_utf16().count();
        if n <= left {
            left -= n;
            out.push(l.remove(0));
            continue;
        }
        let mut at = 0;
        for c in l[0].t.chars() {
            if left < c.len_utf16() {
                break;
            }
            left -= c.len_utf16();
            at += c.len_utf8()
        }
        let rest = l[0].t.split_off(at);
        out.push(Run {
            t: std::mem::replace(&mut l[0].t, rest),
            ..l[0].clone()
        });
        break;
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tall_row_loses_no_word() {
        use windows::Win32::System::Com::*;
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let f = std::env::temp_dir().join(format!("quanta-row-{}.pdf", std::process::id()));
        // Letters, not numbers: lines that differ only in numbers at every edge are taken for page numbers.
        let abc = |i: usize| (b'a' + (i % 26) as u8) as char;
        let long: Vec<String> = (0..2000)
            .map(|i| format!("w{}{}{}", abc(i / 676), abc(i / 26), abc(i)))
            .collect();
        let row = Block::Row(vec![vec![run("short")], vec![run(&long.join(" "))]]);
        assert!(print(&vec![row, Block::Para(vec![run("after")])], &f).is_ok());
        let d = crate::lines::read(&f, |_, _| {}).ok().unwrap();
        std::fs::remove_file(f).unwrap();
        let t = crate::words::to_text(&d);
        let lost: Vec<_> = long.iter().filter(|w| !t.contains(*w)).collect();
        assert!(lost.is_empty() && t.contains("short") && t.contains("after"), "{lost:?}")
    }
}
