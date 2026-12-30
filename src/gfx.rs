//! Drawing: Windows' own Direct2D and DirectWrite, on see-through windows. One device for everything.
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Imaging::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
        },
        System::{Com::*, LibraryLoader::*},
        UI::WindowsAndMessaging::*,
    },
    core::*,
};
use windows_numerics::{Matrix3x2, Vector2};

pub type Rgba = (u32, f32);
pub const SPACE: u32 = 0x050607;
pub const PANEL: u32 = 0x0F1112;
pub const INK: u32 = 0xF3F5F4;
pub const SOFT: u32 = 0xC9CECC;
pub const DIM: u32 = 0xA9B0AE;
pub const REST: u32 = 0x949B99;
pub const WHITE: u32 = 0xFFFFFF;
pub const GREEN: u32 = 0x39FF5A;
pub fn color(c: u32, a: f32) -> D2D1_COLOR_F {
    let f = |s: u32| ((c >> s) & 255) as f32 / 255.0;
    D2D1_COLOR_F {
        r: f(16),
        g: f(8),
        b: f(0),
        a,
    }
}

/// True for text that reads from right to left, like Urdu.
pub fn rtl(t: &str) -> bool {
    t.chars()
        .find_map(|c| match c as u32 {
            0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF => Some(true),
            _ if c.is_alphabetic() => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn mid(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Gfx {
    pub dc: ID2D1DeviceContext3,
    factory: ID2D1Factory1,
    pub d3d: ID3D11Device,
    /// There is no graphics card, the processor draws everything.
    pub slow: bool,
    dxgi: IDXGIFactory2,
    comp: IDCompositionDevice,
    write: IDWriteFactory5,
    fonts: Option<IDWriteFontCollection1>,
    round: ID2D1StrokeStyle,
    dash: ID2D1StrokeStyle,
    brush: ID2D1SolidColorBrush,
    paths: RefCell<HashMap<String, ID2D1PathGeometry>>,
    formats: RefCell<HashMap<(u32, u32, u8), IDWriteTextFormat>>,
}

impl Gfx {
    pub fn new() -> Result<Rc<Gfx>> {
        unsafe {
            let mut d3d = None;
            let mut slow = false;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT
                    | D3D11_CREATE_DEVICE_SINGLETHREADED
                    | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )
            .or_else(|_| {
                slow = true;
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d),
                    None,
                    None,
                )
            })?;
            let d3d = d3d.unwrap();
            let dx: IDXGIDevice = d3d.cast()?;
            let dxgi: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dc: ID2D1DeviceContext3 = factory
                .CreateDevice(&dx)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
                .cast()?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let stroke = |dashed| -> Result<ID2D1StrokeStyle> {
                let p = D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: if dashed {
                        D2D1_DASH_STYLE_CUSTOM
                    } else {
                        D2D1_DASH_STYLE_SOLID
                    },
                    ..Default::default()
                };
                factory
                    .CreateStrokeStyle(&p, dashed.then_some(&[2.0, 3.5][..]))?
                    .cast()
            };
            let (round, dash) = (stroke(false)?, stroke(true)?);
            let brush = dc.CreateSolidColorBrush(&color(WHITE, 1.0), None)?;
            let comp = DCompositionCreateDevice(&dx)?;
            Ok(Rc::new(Gfx {
                fonts: readex(&write).ok(),
                dc,
                factory,
                d3d,
                slow,
                dxgi,
                comp,
                write,
                round,
                dash,
                brush,
                paths: Default::default(),
                formats: Default::default(),
            }))
        }
    }
    pub fn commit(&self) {
        let _ = unsafe { self.comp.Commit() };
    }
    pub fn ink(&self, c: Rgba) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(c.0, c.1)) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, c: Rgba) {
        unsafe { self.dc.FillRectangle(&r.d2d(), self.ink(c)) }
    }
    pub fn pill(&self, r: Rect, radius: f32, c: Rgba) {
        unsafe {
            self.dc
                .FillRoundedRectangle(&rounded(r, radius), self.ink(c))
        }
    }
    pub fn pill_of(&self, r: Rect, radius: f32, b: &ID2D1LinearGradientBrush) {
        unsafe { self.dc.FillRoundedRectangle(&rounded(r, radius), b) }
    }
    pub fn frame(&self, r: Rect, radius: f32, width: f32, c: Rgba) {
        let i = Rect::new(
            r.x + width / 2.0,
            r.y + width / 2.0,
            r.w - width,
            r.h - width,
        );
        unsafe {
            self.dc.DrawRoundedRectangle(
                &rounded(i, radius - width / 2.0),
                self.ink(c),
                width,
                None,
            )
        }
    }
    /// A frame of short lines: something can go here.
    pub fn dashes(&self, r: Rect, radius: f32, width: f32, c: Rgba) {
        let i = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
        unsafe {
            self.dc
                .DrawRoundedRectangle(&rounded(i, radius - 1.0), self.ink(c), width, &self.dash)
        }
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: Rgba) {
        unsafe { self.dc.FillEllipse(&circle(x, y, r), self.ink(c)) }
    }
    pub fn ring(&self, x: f32, y: f32, r: f32, width: f32, c: Rgba) {
        unsafe {
            self.dc
                .DrawEllipse(&circle(x, y, r), self.ink(c), width, None)
        }
    }
    /// Part of a ring, from the top, clockwise.
    pub fn arc(&self, x: f32, y: f32, r: f32, part: f32, width: f32, c: Rgba) {
        if part <= 0.004 {
            return;
        }
        if part >= 0.996 {
            return self.ring(x, y, r, width, c);
        }
        let a = part * std::f32::consts::TAU;
        let geo = || -> Result<ID2D1PathGeometry> {
            unsafe {
                let g = self.factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(Vector2 { X: x, Y: y - r }, D2D1_FIGURE_BEGIN_HOLLOW);
                s.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2 {
                        X: x + r * a.sin(),
                        Y: y - r * a.cos(),
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if part > 0.5 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                Ok(g.cast()?)
            }
        };
        if let Ok(g) = geo() {
            unsafe { self.dc.DrawGeometry(&g, self.ink(c), width, &self.round) }
        }
    }
    pub fn path(&self, d: &str) -> Option<ID2D1PathGeometry> {
        if let Some(g) = self.paths.borrow().get(d) {
            return Some(g.clone());
        }
        let g = self.shape(d)?;
        self.paths.borrow_mut().insert(d.into(), g.clone());
        Some(g)
    }
    pub fn pen(&self) -> &ID2D1StrokeStyle {
        &self.round
    }
    /// True when x, y lies on a line of this width, or inside it.
    pub fn within(&self, d: &str, x: f32, y: f32, width: f32, fill: bool) -> bool {
        let Some(g) = self.shape(d) else { return false };
        let at = Vector2 { X: x, Y: y };
        unsafe {
            fill && g
                .FillContainsPoint(at, None, 0.05)
                .is_ok_and(|b| b.as_bool())
                || g.StrokeContainsPoint(at, width, &self.round, None, 0.05)
                    .is_ok_and(|b| b.as_bool())
        }
    }
    /// Draws into a square of pixels in normal memory. It needs no window, so it also works while a panel is being drawn.
    pub fn canvas(
        &self,
        n: u32,
        f: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
    ) -> Option<Vec<u8>> {
        let go = || -> Result<Vec<u8>> {
            unsafe {
                let w: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let b =
                    w.CreateBitmap(n, n, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let to = D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: FORMAT,
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                let dc: ID2D1DeviceContext =
                    self.factory.CreateWicBitmapRenderTarget(&b, &to)?.cast()?;
                dc.BeginDraw();
                dc.Clear(None);
                let drawn = f(&dc);
                dc.EndDraw(None, None)?;
                drawn?;
                let mut px = vec![0; (n * n * 4) as usize];
                b.CopyPixels(std::ptr::null(), n * 4, &mut px)?;
                Ok(px)
            }
        };
        go().ok()
    }
    pub fn shape(&self, d: &str) -> Option<ID2D1PathGeometry> {
        unsafe {
            let g: ID2D1PathGeometry = self.factory.CreatePathGeometry().ok()?.cast().ok()?;
            let s = g.Open().ok()?;
            draw_path(d, &s);
            s.Close().ok()?;
            Some(g)
        }
    }
    /// The line of the task manager with its soft fill. It changes every second, so its shape is not kept like that of an icon.
    pub fn graph(&self, area: &str, line: &str, top: f32, zero: f32) {
        let fill = self.linear(
            (0.0, top),
            (0.0, zero),
            &[(0.0, WHITE, 0.24), (1.0, WHITE, 0.0)],
        );
        unsafe {
            if let (Some(a), Some(f)) = (self.shape(area), fill) {
                self.dc.FillGeometry(&a, &f, None)
            }
            if let Some(l) = self.shape(line) {
                self.dc
                    .DrawGeometry(&l, self.ink((0xDDE1DF, 1.0)), 1.5, &self.round)
            }
        }
    }
    /// A 20 x 20 icon from the design page, drawn into a square with its middle at x, y.
    pub fn icon(&self, d: &str, x: f32, y: f32, size: f32, width: f32, c: Rgba, fill: bool) {
        self.at(size / 20.0, x - size / 2.0, y - size / 2.0, || {
            if let Some(g) = self.path(d) {
                unsafe {
                    if fill {
                        self.dc.FillGeometry(&g, self.ink(c), None)
                    } else {
                        self.dc.DrawGeometry(&g, self.ink(c), width, &self.round)
                    }
                }
            }
        })
    }
    pub fn at(&self, scale: f32, x: f32, y: f32, f: impl FnOnce()) {
        self.with(
            Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: x,
                M32: y,
            },
            f,
        )
    }
    pub fn with(&self, m: Matrix3x2, f: impl FnOnce()) {
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc.GetTransform(&mut old);
            self.dc.SetTransform(&(m * old));
            f();
            self.dc.SetTransform(&old)
        }
    }
    pub fn clip(&self, r: Rect, f: impl FnOnce()) {
        unsafe {
            self.dc
                .PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            f();
            self.dc.PopAxisAlignedClip()
        }
    }
    /// Only what lies inside the circle is drawn.
    pub fn through_circle(&self, x: f32, y: f32, r: f32, f: impl FnOnce()) {
        let g = unsafe { self.factory.CreateEllipseGeometry(&circle(x, y, r)) };
        self.through(g.and_then(|g| g.cast()), f)
    }
    pub fn through_pill(&self, r: Rect, radius: f32, f: impl FnOnce()) {
        let g = unsafe {
            self.factory
                .CreateRoundedRectangleGeometry(&rounded(r, radius))
        };
        self.through(g.and_then(|g| g.cast()), f)
    }
    fn through(&self, g: Result<ID2D1Geometry>, f: impl FnOnce()) {
        unsafe {
            let Ok(g) = g else { return f() };
            let far = D2D_RECT_F {
                left: -1e5,
                top: -1e5,
                right: 1e5,
                bottom: 1e5,
            };
            let p = D2D1_LAYER_PARAMETERS1 {
                contentBounds: far,
                geometricMask: std::mem::ManuallyDrop::new(Some(g)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&p, None);
            f();
            self.dc.PopLayer();
            drop(std::mem::ManuallyDrop::into_inner(p.geometricMask));
        }
    }
    /// Everything inside gets lighter together.
    pub fn fade(&self, a: f32, f: impl FnOnce()) {
        if a >= 0.999 {
            return f();
        }
        unsafe {
            let far = D2D_RECT_F {
                left: -1e5,
                top: -1e5,
                right: 1e5,
                bottom: 1e5,
            };
            let p = D2D1_LAYER_PARAMETERS1 {
                contentBounds: far,
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
                maskTransform: Matrix3x2::identity(),
                opacity: a,
                ..Default::default()
            };
            self.dc.PushLayer(&p, None);
            f();
            self.dc.PopLayer()
        }
    }
    pub fn linear(
        &self,
        from: (f32, f32),
        to: (f32, f32),
        stops: &[(f32, u32, f32)],
    ) -> Option<ID2D1LinearGradientBrush> {
        self.shine(&self.dc, from, to, stops)
    }
    pub fn shine(
        &self,
        on: &ID2D1DeviceContext,
        from: (f32, f32),
        to: (f32, f32),
        stops: &[(f32, u32, f32)],
    ) -> Option<ID2D1LinearGradientBrush> {
        unsafe {
            (on as &ID2D1RenderTarget)
                .CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Vector2 {
                            X: from.0,
                            Y: from.1,
                        },
                        endPoint: Vector2 { X: to.0, Y: to.1 },
                    },
                    None,
                    &stop(on, stops)?,
                )
                .ok()
        }
    }
    pub fn radial(
        &self,
        x: f32,
        y: f32,
        r: f32,
        stops: &[(f32, u32, f32)],
    ) -> Option<ID2D1RadialGradientBrush> {
        unsafe {
            self.dc
                .CreateRadialGradientBrush(
                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: Vector2 { X: x, Y: y },
                        gradientOriginOffset: Vector2::default(),
                        radiusX: r,
                        radiusY: r,
                    },
                    None,
                    &stop(&self.dc, stops)?,
                )
                .ok()
        }
    }
    /// A panel: soft shadow, near-black body, and a rim lit from where the light of the day stands.
    pub fn panel(&self, r: Rect, radius: f32, light: f32) {
        self.raised(r, radius, light, 2.4)
    }
    /// `wide`: how far its shadow goes, in steps.
    pub fn raised(&self, r: Rect, radius: f32, light: f32, wide: f32) {
        for i in 0..14 {
            let g = i as f32 * wide;
            self.pill(
                Rect::new(r.x - g, r.y - g + 3.75 * wide, r.w + 2.0 * g, r.h + 2.0 * g),
                radius + g,
                (0, 0.052),
            );
        }
        self.pill(r, radius, (PANEL, 1.0));
        let (x, y) = r.mid();
        let (s, c) = light.to_radians().sin_cos();
        let l = (r.w * s.abs() + r.h * c.abs()) / 2.0;
        if let Some(b) = self.linear(
            (x + s * l, y - c * l),
            (x - s * l, y + c * l),
            &[(0.0, WHITE, 0.5), (0.34, WHITE, 0.15), (1.0, WHITE, 0.1)],
        ) {
            unsafe {
                self.dc.DrawRoundedRectangle(
                    &rounded(
                        Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
                        radius - 0.5,
                    ),
                    &b,
                    1.0,
                    None,
                )
            }
        }
    }

    fn format(
        &self,
        size: f32,
        weight: u32,
        align: Align,
        wrap: bool,
    ) -> Result<IDWriteTextFormat> {
        let key = (
            (size * 10.0) as u32,
            weight,
            align as u8 | (wrap as u8) << 4,
        );
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        let f = unsafe {
            let (name, fonts) = match &self.fonts {
                Some(c) => (w!("Readex Pro"), Some(c.cast::<IDWriteFontCollection>()?)),
                None => (w!("Segoe UI Variable Text"), None),
            };
            let f = self.write.CreateTextFormat(
                name,
                fonts.as_ref(),
                DWRITE_FONT_WEIGHT(weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en"),
            )?;
            f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            if !wrap {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let dots = self.write.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    },
                    &dots,
                )?;
            } else {
                f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * 1.5, size * 1.17)?;
            }
            f
        };
        self.formats.borrow_mut().insert(key, f.clone());
        Ok(f)
    }
    fn layout(
        &self,
        t: &str,
        size: f32,
        weight: u32,
        align: Align,
        wrap: bool,
        w: f32,
        h: f32,
    ) -> Option<IDWriteTextLayout> {
        let u: Vec<u16> = t.encode_utf16().collect();
        unsafe {
            let l = self
                .write
                .CreateTextLayout(&u, &self.format(size, weight, align, wrap).ok()?, w, h)
                .ok()?;
            // Left stays left, also for text that starts at the right.
            if rtl(t) {
                let _ = l.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT);
                let _ = l.SetTextAlignment(match align {
                    Align::Left => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Align::Right => DWRITE_TEXT_ALIGNMENT_LEADING,
                });
            }
            Some(l)
        }
    }
    /// One line in which some letters stand out. Gives the width it takes.
    pub fn line(
        &self,
        t: &str,
        r: Rect,
        size: f32,
        weight: u32,
        hits: &[(u32, u32)],
        c: Rgba,
        hot: Rgba,
    ) -> f32 {
        let Some(l) = self.layout(t, size, weight, Align::Left, false, r.w, r.h) else {
            return 0.0;
        };
        unsafe {
            if !hits.is_empty() {
                if let Ok(b) = self.dc.CreateSolidColorBrush(&color(hot.0, hot.1), None) {
                    for (at, n) in hits {
                        let _ = l.SetDrawingEffect(
                            &b,
                            DWRITE_TEXT_RANGE {
                                startPosition: *at,
                                length: *n,
                            },
                        );
                    }
                }
            }
            self.dc.DrawTextLayout(
                Vector2 { X: r.x, Y: r.y },
                &l,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            let mut m = Default::default();
            let _ = l.GetMetrics(&mut m);
            m.width.min(r.w)
        }
    }
    /// The name under an icon: in the middle, at most two lines.
    pub fn caption(&self, t: &str, x: f32, y: f32, w: f32, c: Rgba) {
        let Some(l) = self.layout(t, 12.0, 400, Align::Center, true, w, 31.0) else {
            return;
        };
        unsafe {
            let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 15.0, 12.0);
            if let Ok(dots) = self.write.CreateEllipsisTrimmingSign(&l) {
                let _ = l.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    },
                    &dots,
                );
            }
            self.dc.DrawTextLayout(
                Vector2 { X: x, Y: y },
                &l,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            )
        }
    }
    /// The text of a text box, moved so that the caret is in sight: the text, how far it moved, where the caret is.
    fn typed(
        &self,
        t: &str,
        r: Rect,
        size: f32,
        weight: u32,
        at: u32,
    ) -> Option<(IDWriteTextLayout, f32, f32)> {
        let w = (self.width(t, size, weight) + 4.0).max(r.w);
        let side = if rtl(t) { Align::Right } else { Align::Left };
        let l = self.layout(t, size, weight, side, false, w, r.h)?;
        let (mut x, mut y, mut m) = (0.0, 0.0, Default::default());
        unsafe {
            l.HitTestTextPosition(at, false, &mut x, &mut y, &mut m)
                .ok()?
        };
        let start = if rtl(t) { w - r.w } else { 0.0 };
        Some((l, start.clamp((x - r.w + 2.0).min(x), x), x))
    }
    /// A text box: `at` is the caret, `from` where the selection began.
    pub fn typing(
        &self,
        t: &str,
        r: Rect,
        size: f32,
        weight: u32,
        (at, from): (u32, u32),
        caret: Option<Rgba>,
        c: Rgba,
    ) {
        let Some((l, off, x)) = self.typed(t, r, size, weight, at) else {
            return;
        };
        self.clip(r, || unsafe {
            if at != from {
                let (a, n) = (at.min(from), at.abs_diff(from));
                let mut m = [DWRITE_HIT_TEST_METRICS::default(); 16];
                let mut k = 0;
                if l.HitTestTextRange(a, n, r.x - off, r.y, Some(&mut m), &mut k)
                    .is_ok()
                {
                    for m in &m[..k as usize] {
                        self.pill(
                            Rect::new(m.left, r.y + r.h / 2.0 - size * 0.72, m.width, size * 1.44),
                            3.0,
                            (WHITE, 0.2),
                        )
                    }
                }
            }
            self.dc.DrawTextLayout(
                Vector2 {
                    X: r.x - off,
                    Y: r.y,
                },
                &l,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            if let Some(c) = caret {
                self.fill(
                    Rect::new(
                        (r.x - off + x).min(r.x + r.w - 1.5),
                        r.y + r.h / 2.0 - size * 0.65,
                        1.5,
                        size * 1.3,
                    ),
                    c,
                )
            }
        })
    }
    /// Which letter of a text box is at x.
    pub fn letter_at(&self, t: &str, r: Rect, size: f32, weight: u32, at: u32, x: f32) -> u32 {
        let Some((l, off, _)) = self.typed(t, r, size, weight, at) else {
            return at;
        };
        let (mut after, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        let _ =
            unsafe { l.HitTestPoint(x - r.x + off, r.h / 2.0, &mut after, &mut inside, &mut m) };
        m.textPosition + if after.as_bool() { m.length } else { 0 }
    }
    /// Lets a list fade into the panel where it goes on. `up` and `down`: there is more that way.
    pub fn fade_ends(&self, r: Rect, up: bool, down: bool, c: u32) {
        for (on, y, a, b) in [(up, r.y, 1.0, 0.0), (down, r.y + r.h - 24.0, 0.0, 1.0)] {
            if on {
                if let Some(k) = self.linear((0.0, y), (0.0, y + 24.0), &[(0.0, c, a), (1.0, c, b)])
                {
                    unsafe {
                        self.dc
                            .FillRectangle(&Rect::new(r.x, y, r.w, 24.0).d2d(), &k)
                    }
                }
            }
        }
    }
    /// One line, in the middle of the height, cut with dots when too long.
    pub fn text(&self, t: &str, r: Rect, size: f32, weight: u32, align: Align, c: Rgba) {
        if let Some(l) = self.layout(t, size, weight, align, false, r.w, r.h) {
            unsafe {
                self.dc.DrawTextLayout(
                    Vector2 { X: r.x, Y: r.y },
                    &l,
                    self.ink(c),
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                )
            }
        }
    }
    /// Several lines. Gives the height it takes. Words you can't see are only measured, also when no picture is being drawn.
    pub fn words(&self, t: &str, x: f32, y: f32, w: f32, size: f32, weight: u32, c: Rgba) -> f32 {
        let Some(l) = self.layout(t, size, weight, Align::Left, true, w, 1000.0) else {
            return 0.0;
        };
        if c.1 > 0.0 {
            unsafe {
                self.dc.DrawTextLayout(
                    Vector2 { X: x, Y: y },
                    &l,
                    self.ink(c),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                )
            };
        }
        let mut m = Default::default();
        let _ = unsafe { l.GetMetrics(&mut m) };
        m.height
    }
    pub fn width(&self, t: &str, size: f32, weight: u32) -> f32 {
        let mut m = Default::default();
        if let Some(l) = self.layout(t, size, weight, Align::Left, false, 4000.0, 40.0) {
            let _ = unsafe { l.GetMetrics(&mut m) };
        }
        m.widthIncludingTrailingWhitespace
    }

    /// A picture from 32-bit pixels (blue first, see-through already multiplied in).
    pub fn bitmap(&self, px: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap> {
        unsafe {
            (&self.dc as &ID2D1RenderTarget)
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: w,
                        height: h,
                    },
                    Some(px.as_ptr().cast()),
                    w * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: FORMAT,
                        dpiX: 96.0,
                        dpiY: 96.0,
                    },
                )
                .ok()
        }
    }
    pub fn picture(&self, b: &ID2D1Bitmap, r: Rect, a: f32) {
        unsafe {
            let d = r.d2d();
            self.dc.DrawBitmap(
                b,
                Some(&d),
                a,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            )
        }
    }
    /// A picture that fills `r`. `round`: the bigger shape whose round corners it follows.
    pub fn cover(&self, b: &ID2D1Bitmap, r: Rect, round: Rect, radius: f32) {
        let s = unsafe { b.GetSize() };
        let k = (r.w / s.width).max(r.h / s.height);
        let m = Matrix3x2 {
            M11: k,
            M12: 0.0,
            M21: 0.0,
            M22: k,
            M31: r.x + (r.w - s.width * k) * 0.5,
            M32: r.y + (r.h - s.height * k) * 0.45,
        };
        let look = D2D1_BRUSH_PROPERTIES {
            opacity: 1.0,
            transform: m,
        };
        self.clip(r, || unsafe {
            if let Ok(k) = (&self.dc as &ID2D1RenderTarget).CreateBitmapBrush(b, None, Some(&look))
            {
                self.dc.FillRoundedRectangle(&rounded(round, radius), &k)
            }
        })
    }
    /// The first lines of a longer text, cut with dots.
    pub fn lines(&self, t: &str, r: Rect, size: f32, line: f32, c: Rgba) {
        let side = if rtl(t) { Align::Right } else { Align::Left };
        let Some(l) = self.layout(t, size, 400, side, true, r.w, r.h) else {
            return;
        };
        unsafe {
            let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.75);
            if let Ok(dots) = self.write.CreateEllipsisTrimmingSign(&l) {
                let _ = l.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    },
                    &dots,
                );
            }
            self.dc.DrawTextLayout(
                Vector2 { X: r.x, Y: r.y },
                &l,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            )
        }
    }
    /// How many lines a text takes at this width.
    pub fn count(&self, t: &str, w: f32, size: f32) -> u32 {
        let mut m = Default::default();
        if let Some(l) = self.layout(t, size, 400, Align::Left, true, w, 1000.0) {
            let _ = unsafe { l.GetMetrics(&mut m) };
        }
        m.lineCount.max(1)
    }
    /// Lines around the middle at x, from y down, cut with dots after `most`. Gives the height they take. Without colour it only measures.
    pub fn middle(
        &self,
        t: &str,
        x: f32,
        y: f32,
        w: f32,
        (size, line): (f32, f32),
        most: u32,
        c: Rgba,
    ) -> f32 {
        let Some(l) = self.layout(t, size, 400, Align::Center, true, w, line * most as f32) else {
            return 0.0;
        };
        let mut m = Default::default();
        unsafe {
            let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.75);
            if let Ok(dots) = self.write.CreateEllipsisTrimmingSign(&l) {
                let cut = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = l.SetTrimming(&cut, &dots);
            }
            if c.1 > 0.0 {
                self.dc.DrawTextLayout(
                    Vector2 {
                        X: x - w / 2.0,
                        Y: y,
                    },
                    &l,
                    self.ink(c),
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                )
            }
            let _ = l.GetMetrics(&mut m);
        }
        m.lineCount.clamp(1, most) as f32 * line
    }
    /// Draws once into a picture, to show it again and again cheaply.
    pub fn keep(&self, w: u32, h: u32, f: impl FnOnce()) -> Option<ID2D1Bitmap1> {
        unsafe {
            let b = self
                .dc
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: w,
                        height: h,
                    },
                    None,
                    0,
                    &D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: FORMAT,
                        dpiX: 96.0,
                        dpiY: 96.0,
                        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                        colorContext: Default::default(),
                    },
                )
                .ok()?;
            self.dc.SetTarget(&b);
            self.dc.SetDpi(96.0, 96.0);
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.BeginDraw();
            self.dc.Clear(None);
            f();
            let r = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            r.ok()?;
            Some(b)
        }
    }
}
impl Gfx {
    /// A picture on the graphics card that something else draws into.
    pub fn shared(&self, t: &ID3D11Texture2D) -> Option<ID2D1Bitmap1> {
        let p = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { alphaMode: D2D1_ALPHA_MODE_IGNORE, ..FORMAT },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: Default::default(),
        };
        unsafe { self.dc.CreateBitmapFromDxgiSurface(&t.cast::<IDXGISurface>().ok()?, Some(&p)).ok() }
    }
    /// What `keep` drew, for a test that looks at it: blue first, see-through already multiplied in.
    #[cfg(test)]
    pub fn pixels(&self, b: &ID2D1Bitmap1) -> Option<(Vec<u8>, u32, u32)> {
        unsafe {
            let size = b.GetPixelSize();
            let p = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: FORMAT,
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: Default::default(),
            };
            let to = self.dc.CreateBitmap(size, None, 0, &p).ok()?;
            to.CopyFromBitmap(None, b, None).ok()?;
            let m = to.Map(D2D1_MAP_OPTIONS_READ).ok()?;
            let line = |y: u32| std::slice::from_raw_parts(m.bits.add((y * m.pitch) as usize), size.width as usize * 4);
            let px = (0..size.height).flat_map(|y| line(y).to_vec()).collect();
            let _ = to.Unmap();
            Some((px, size.width, size.height))
        }
    }
    /// The same picture every time, a little bigger or smaller. Cheaper than `picture`.
    pub fn behind(&self, b: &ID2D1Bitmap1, r: Rect, a: f32) {
        unsafe {
            self.dc.DrawBitmap(b, Some(&r.d2d()), a, D2D1_INTERPOLATION_MODE_LINEAR, None, None)
        }
    }
}
fn stop(on: &ID2D1RenderTarget, s: &[(f32, u32, f32)]) -> Option<ID2D1GradientStopCollection> {
    let s: Vec<_> = s
        .iter()
        .map(|&(position, c, a)| D2D1_GRADIENT_STOP {
            position,
            color: color(c, a),
        })
        .collect();
    unsafe {
        on.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            .ok()
    }
}
const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};
pub fn circle(x: f32, y: f32, r: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: Vector2 { X: x, Y: y },
        radiusX: r,
        radiusY: r,
    }
}
fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: r.d2d(),
        radiusX: radius,
        radiusY: radius,
    }
}
/// Paragraphs under each other, each with its own reading direction. Places in the text are counted in bytes.
pub struct Block {
    parts: Vec<Part>,
    pub high: f32,
    pub line: f32,
    grey: Option<ID2D1SolidColorBrush>,
    said: usize,
}
struct Part {
    at: usize,
    s: String,
    l: IDWriteTextLayout,
    y: f32,
    h: f32,
}
impl Part {
    fn wide(&self, at: usize) -> u32 {
        self.s[..at.saturating_sub(self.at).min(self.s.len())]
            .encode_utf16()
            .count() as u32
    }
}
impl Gfx {
    pub fn block(&self, t: &str, w: f32, size: f32, line: f32) -> Block {
        let (mut parts, mut at, mut y) = (vec![], 0, 0.0);
        for s in t.split('\n') {
            let side = if rtl(s) { Align::Right } else { Align::Left };
            if let Some(l) = self.layout(s, size, 400, side, true, w, 1e6) {
                let mut m = Default::default();
                unsafe {
                    let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.75);
                    let _ = l.GetMetrics(&mut m);
                }
                let h = m.lineCount.max(1) as f32 * line;
                parts.push(Part {
                    at,
                    s: s.into(),
                    l,
                    y,
                    h,
                });
                y += h
            }
            at += s.len() + 1
        }
        Block {
            parts,
            high: y,
            line,
            grey: unsafe { self.dc.CreateSolidColorBrush(&color(0x7F8785, 1.0), None) }.ok(),
            said: 0,
        }
    }
}
impl Block {
    /// Where a place in the text stands: its x and the top of its line.
    pub fn place(&self, at: usize) -> (f32, f32) {
        let Some(p) = self.parts.iter().rev().find(|p| p.at <= at) else {
            return (0.0, 0.0);
        };
        let (mut x, mut y, mut m) = (0.0, 0.0, Default::default());
        let _ = unsafe {
            p.l.HitTestTextPosition(p.wide(at), false, &mut x, &mut y, &mut m)
        };
        (x, p.y + (y / self.line).round() * self.line)
    }
    /// Which place in the text is at x, y.
    pub fn find(&self, x: f32, y: f32) -> usize {
        let Some(p) = self
            .parts
            .iter()
            .find(|p| y < p.y + p.h)
            .or(self.parts.last())
        else {
            return 0;
        };
        let (mut after, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe {
            p.l.HitTestPoint(
                x,
                (y - p.y).clamp(0.0, p.h - 1.0),
                &mut after,
                &mut inside,
                &mut m,
            )
        };
        let u = m.textPosition + if after.as_bool() { m.length } else { 0 };
        let mut n = 0;
        p.at + p
            .s
            .char_indices()
            .find(|(_, c)| {
                let here = n >= u;
                n += c.len_utf16() as u32;
                here
            })
            .map_or(p.s.len(), |c| c.0)
    }
    /// What lies behind a selected piece of the text.
    pub fn marks(&self, a: usize, b: usize) -> Vec<Rect> {
        let mut v = vec![];
        for p in &self.parts {
            let (x, y) = (p.wide(a), p.wide(b));
            if b <= p.at || a > p.at + p.s.len() || x == y {
                continue;
            }
            let mut m =
                vec![DWRITE_HIT_TEST_METRICS::default(); (p.h / self.line) as usize * 4 + 4];
            let mut n = 0;
            let _ = unsafe {
                p.l.HitTestTextRange(x, y - x, 0.0, p.y, Some(&mut m), &mut n)
            };
            v.extend(
                m.iter()
                    .take(n as usize)
                    .map(|m| Rect::new(m.left, m.top, m.width, self.line)),
            )
        }
        v
    }
    /// Everything before this place turns grey.
    pub fn said(&mut self, to: usize) {
        if to == self.said {
            return;
        }
        let (a, b) = (to.min(self.said), to.max(self.said));
        self.said = to;
        for p in self
            .parts
            .iter()
            .filter(|p| p.at <= b && p.at + p.s.len() >= a)
        {
            let n = p.wide(to);
            let r = |a, n| DWRITE_TEXT_RANGE {
                startPosition: a,
                length: n,
            };
            let _ = unsafe { p.l.SetDrawingEffect(None, r(0, u32::MAX)) };
            if let Some(g) = &self.grey {
                let _ = unsafe { p.l.SetDrawingEffect(g, r(0, n)) };
            }
        }
    }
    pub fn paint(&self, g: &Gfx, x: f32, y: f32, view: Rect, c: Rgba) {
        for p in self
            .parts
            .iter()
            .filter(|p| y + p.y < view.y + view.h && y + p.y + p.h > view.y)
        {
            unsafe {
                g.dc.DrawTextLayout(
                    Vector2 { X: x, Y: y + p.y },
                    &p.l,
                    g.ink(c),
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                )
            }
        }
    }
}

/// The design's font, when its file is in `assets` beside the program or in the project. Without it: Windows' own.
fn readex(w: &IDWriteFactory5) -> Result<IDWriteFontCollection1> {
    unsafe {
        let exe = std::env::current_exe().map_err(|_| Error::empty())?;
        let file = exe
            .ancestors()
            .skip(1)
            .take(3)
            .map(|d| d.join("assets/ReadexPro.ttf"))
            .find(|f| f.exists())
            .ok_or_else(Error::empty)?;
        let b = w.CreateFontSetBuilder()?;
        b.AddFontFile(&w.CreateFontFileReference(&HSTRING::from(file.as_path()), None)?)?;
        w.CreateFontCollectionFromFontSet(&b.CreateFontSet()?)
    }
}

/// A see-through window with its own picture. Positions and sizes are real pixels, drawing uses the design's units.
pub struct Surface {
    pub hwnd: HWND,
    pub scale: f32,
    pub w: i32,
    pub h: i32,
    gfx: Rc<Gfx>,
    swap: IDXGISwapChain1,
    visual: IDCompositionVisual,
    _target: IDCompositionTarget,
}
impl Surface {
    pub fn new(
        gfx: &Rc<Gfx>,
        class: PCWSTR,
        proc: WNDPROC,
        ex: WINDOW_EX_STYLE,
        name: PCWSTR,
        r: RECT,
        scale: f32,
    ) -> Result<Surface> {
        unsafe {
            let i = HINSTANCE(GetModuleHandleW(None)?.0);
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: i,
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let hwnd = CreateWindowExW(
                ex | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
                class,
                name,
                WS_POPUP,
                r.left,
                r.top,
                w,
                h,
                None,
                None,
                Some(i),
                None,
            )?;
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: w as u32,
                Height: h as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = gfx.dxgi.CreateSwapChainForComposition(&gfx.d3d, &d, None)?;
            let target = gfx.comp.CreateTargetForHwnd(hwnd, true)?;
            let visual = gfx.comp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            gfx.comp.Commit()?;
            Ok(Surface {
                hwnd,
                scale,
                w,
                h,
                gfx: gfx.clone(),
                swap,
                visual,
                _target: target,
            })
        }
    }
    pub fn size(&self) -> (f32, f32) {
        (self.w as f32 / self.scale, self.h as f32 / self.scale)
    }
    /// Where the mouse is in this window, in design units.
    pub fn mouse(&self) -> (f32, f32) {
        let (mut p, mut r) = (POINT::default(), RECT::default());
        let _ = unsafe { GetCursorPos(&mut p) };
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        let f = |v: i32| v as f32 / self.scale;
        (f(p.x - r.left), f(p.y - r.top))
    }
    /// Moves the picture up and down inside its window.
    pub fn fall(&self, y: f32) {
        let _ = unsafe { self.visual.SetOffsetY2(y * self.scale) };
        self.gfx.commit();
    }
    /// Moves the picture sideways inside its window, in design units.
    pub fn slide(&self, x: f32) {
        let _ = unsafe { self.visual.SetOffsetX2(x * self.scale) };
        self.gfx.commit();
    }
    /// Shows the window at a place, without taking the keyboard.
    pub fn show(&self, x: i32, y: i32) {
        let _ = unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
    }
    pub fn hide(&self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }
    pub fn draw(&self, sync: bool, f: impl FnOnce(&Gfx)) -> Result<()> {
        unsafe {
            let g = &self.gfx;
            let back: IDXGISurface = self.swap.GetBuffer(0)?;
            let b = g.dc.CreateBitmapFromDxgiSurface(
                &back,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: FORMAT,
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: Default::default(),
                }),
            )?;
            g.dc.SetTarget(&b);
            g.dc.SetTransform(&Matrix3x2 {
                M11: self.scale,
                M12: 0.0,
                M21: 0.0,
                M22: self.scale,
                M31: 0.0,
                M32: 0.0,
            });
            g.dc.BeginDraw();
            g.dc.Clear(None);
            f(g);
            let r = g.dc.EndDraw(None, None);
            g.dc.SetTarget(None);
            r?;
            self.swap.Present(sync as u32, DXGI_PRESENT(0)).ok()
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Numbers of an SVG path. Also "1.200.9" (two numbers) and "3-4".
struct Nums<'a> {
    s: &'a [u8],
    i: usize,
}
impl Nums<'_> {
    fn space(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b',' | b'\n') {
            self.i += 1
        }
    }
    fn more(&mut self) -> bool {
        self.space();
        self.i < self.s.len() && !self.s[self.i].is_ascii_alphabetic()
    }
    fn next(&mut self) -> f32 {
        self.space();
        let from = self.i;
        let mut dot = false;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            match c {
                b'-' | b'+' if self.i == from => {}
                b'.' if !dot => dot = true,
                b'0'..=b'9' => {}
                _ => break,
            }
            self.i += 1
        }
        if self.i == from {
            self.i += 1;
            return 0.0;
        }
        std::str::from_utf8(&self.s[from..self.i])
            .unwrap_or("")
            .parse()
            .unwrap_or(0.0)
    }
}
trait Pen {
    fn go(&mut self, x: f32, y: f32);
    fn line(&mut self, x: f32, y: f32);
    fn curve(&mut self, p: [f32; 6]);
    fn arc(&mut self, r: f32, large: bool, sweep: bool, x: f32, y: f32);
    fn end(&mut self, close: bool);
}
fn walk_path(d: &str, pen: &mut dyn Pen) {
    let mut n = Nums {
        s: d.as_bytes(),
        i: 0,
    };
    let (mut x, mut y, mut sx, mut sy, mut open) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, false);
    loop {
        n.space();
        if n.i >= n.s.len() {
            break;
        }
        let c = n.s[n.i];
        if !c.is_ascii_alphabetic() {
            break;
        }
        n.i += 1;
        let rel = c.is_ascii_lowercase();
        let mut first = true;
        if c.eq_ignore_ascii_case(&b'z') {
            if open {
                pen.end(true);
                open = false
            }
            x = sx;
            y = sy;
            continue;
        }
        while first || n.more() {
            let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
            let up = c.to_ascii_uppercase();
            if up == b'M' && first {
                if open {
                    pen.end(false)
                }
                x = ox + n.next();
                y = oy + n.next();
                sx = x;
                sy = y;
                pen.go(x, y);
                open = true;
                first = false;
                continue;
            }
            if !open {
                pen.go(x, y);
                sx = x;
                sy = y;
                open = true
            }
            match up {
                b'M' | b'L' => {
                    x = ox + n.next();
                    y = oy + n.next();
                    pen.line(x, y)
                }
                b'H' => {
                    x = ox + n.next();
                    pen.line(x, y)
                }
                b'V' => {
                    y = oy + n.next();
                    pen.line(x, y)
                }
                b'C' => {
                    let mut p = [0.0; 6];
                    for k in 0..6 {
                        p[k] = n.next() + if k % 2 == 0 { ox } else { oy }
                    }
                    x = p[4];
                    y = p[5];
                    pen.curve(p)
                }
                b'A' => {
                    let r = n.next();
                    n.next();
                    n.next();
                    let (l, s) = (n.next() != 0.0, n.next() != 0.0);
                    x = ox + n.next();
                    y = oy + n.next();
                    pen.arc(r, l, s, x, y)
                }
                _ => {
                    return if open {
                        pen.end(false)
                    };
                }
            }
            first = false;
        }
    }
    if open {
        pen.end(false)
    }
}
struct Sink<'a>(&'a ID2D1GeometrySink);
impl Pen for Sink<'_> {
    fn go(&mut self, x: f32, y: f32) {
        unsafe {
            self.0
                .BeginFigure(Vector2 { X: x, Y: y }, D2D1_FIGURE_BEGIN_FILLED)
        }
    }
    fn line(&mut self, x: f32, y: f32) {
        unsafe { self.0.AddLine(Vector2 { X: x, Y: y }) }
    }
    fn curve(&mut self, p: [f32; 6]) {
        unsafe {
            self.0.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 { X: p[0], Y: p[1] },
                point2: Vector2 { X: p[2], Y: p[3] },
                point3: Vector2 { X: p[4], Y: p[5] },
            })
        }
    }
    fn arc(&mut self, r: f32, large: bool, sweep: bool, x: f32, y: f32) {
        unsafe {
            self.0.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2 { X: x, Y: y },
                size: D2D_SIZE_F {
                    width: r,
                    height: r,
                },
                rotationAngle: 0.0,
                sweepDirection: if sweep {
                    D2D1_SWEEP_DIRECTION_CLOCKWISE
                } else {
                    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                },
                arcSize: if large {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            })
        }
    }
    fn end(&mut self, close: bool) {
        unsafe {
            self.0.EndFigure(if close {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            })
        }
    }
}
fn draw_path(d: &str, s: &ID2D1GeometrySink) {
    unsafe { s.SetFillMode(D2D1_FILL_MODE_WINDING) };
    walk_path(d, &mut Sink(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Log(String);
    impl Pen for Log {
        fn go(&mut self, x: f32, y: f32) {
            self.0 += &format!("M{x:.1} {y:.1} ")
        }
        fn line(&mut self, x: f32, y: f32) {
            self.0 += &format!("L{x:.1} {y:.1} ")
        }
        fn curve(&mut self, p: [f32; 6]) {
            self.0 += &format!("C{p:.1?} ")
        }
        fn arc(&mut self, r: f32, l: bool, s: bool, x: f32, y: f32) {
            self.0 += &format!("A{r} {l} {s} {x:.1} {y:.1} ")
        }
        fn end(&mut self, c: bool) {
            self.0 += if c { "Z" } else { "|" }
        }
    }
    fn read(d: &str) -> String {
        let mut l = Log::default();
        walk_path(d, &mut l);
        l.0
    }
    #[test]
    fn paths() {
        assert_eq!(read("M3 7.9v4.2h2.8z"), "M3.0 7.9 L3.0 12.1 L5.8 12.1 Z");
        assert_eq!(
            read("M10 6v.1M5 5l10 10"),
            "M10.0 6.0 L10.0 6.1 |M5.0 5.0 L15.0 15.0 |"
        );
        assert_eq!(
            read("M4.7 9.4a5.3 5.3 0 0 0 10.6 0"),
            "M4.7 9.4 A5.3 false false 15.3 9.4 |"
        );
        assert!(
            read("M10 2.600c.8 0 1.200.9 1.200 2")
                .starts_with("M10.0 2.6 C[10.8, 2.6, 11.2, 3.5, 11.2, 4.6]")
        );
        assert_eq!(
            read("M0 0L-4.3 -106H4.3"),
            "M0.0 0.0 L-4.3 -106.0 L4.3 -106.0 |"
        );
    }
}
