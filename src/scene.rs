//! The moving backgrounds. The graphics card draws them with the small programs in scenes.hlsl, into a picture that lies behind the clock and the games.
use crate::gfx::Gfx;
use std::rc::Rc;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::ID2D1Bitmap1,
            Direct3D::{D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST},
            Direct3D11::*,
            Dxgi::Common::*,
        },
    },
    core::*,
};

/// What each one is called. The first is the stars, which need none of this.
pub const NAMES: [&str; 5] = ["Stars", "First light", "Black hole", "Meteor night", "Nebula"];
macro_rules! made {
    ($n:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $n, ".cso"))
    };
}
/// The program, how many of the screen's pixels it draws, how often in milliseconds, and the hour it looks best at.
struct Kind {
    code: &'static [u8],
    size: f32,
    wait: u64,
    hour: f32,
}
fn kind(n: u8) -> Option<Kind> {
    let k = |code: &'static [u8], size, wait, hour| Some(Kind { code, size, wait, hour });
    match n {
        1 => k(made!("planet"), 1.0, 66, 6.2),
        2 => k(made!("hole"), 0.75, 66, 20.0),
        3 => k(made!("meteors"), 1.0, 33, 0.5),
        4 => k(made!("nebula"), 0.75, 100, 21.0),
        _ => None,
    }
}
pub fn wait(n: u8) -> u64 {
    kind(n).map_or(33, |k| k.wait)
}

pub struct Scene {
    pub kind: u8,
    hour: f32,
    size: (u32, u32),
    to: ID3D11RenderTargetView,
    pub pic: ID2D1Bitmap1,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    now: ID3D11Buffer,
    /// Direct2D keeps its own settings on the card, and these are ours.
    ctx: ID3D11DeviceContext1,
    mine: ID3DDeviceContextState,
}
impl Scene {
    /// `w` and `h`: how many pixels it covers. None: the stars, or a card that can't do it.
    pub fn new(g: &Gfx, n: u8, w: u32, h: u32) -> Option<Scene> {
        // Without a graphics card the processor would do nothing else.
        let k = kind(n).filter(|_| !g.slow)?;
        let px = |v: u32| ((v as f32 * k.size) as u32).max(1);
        let (w, h) = (px(w), px(h));
        Self::make(g, n, k, w, h).ok()
    }
    fn make(g: &Gfx, n: u8, k: Kind, w: u32, h: u32) -> Result<Scene> {
        unsafe {
            let d: ID3D11Device1 = g.d3d.cast()?;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut t = None;
            d.CreateTexture2D(&desc, None, Some(&mut t))?;
            let t = t.ok_or_else(Error::empty)?;
            let (mut to, mut vs, mut ps, mut now, mut mine) = (None, None, None, None, None);
            d.CreateRenderTargetView(&t, None, Some(&mut to))?;
            d.CreateVertexShader(made!("whole"), None, Some(&mut vs))?;
            d.CreatePixelShader(k.code, None, Some(&mut ps))?;
            let b = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            d.CreateBuffer(&b, None, Some(&mut now))?;
            let one = if d.GetCreationFlags() & D3D11_CREATE_DEVICE_SINGLETHREADED.0 != 0 {
                D3D11_1_CREATE_DEVICE_CONTEXT_STATE_SINGLETHREADED.0 as u32
            } else {
                0
            };
            d.CreateDeviceContextState(
                one,
                &[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0],
                D3D11_SDK_VERSION,
                &ID3D11Device1::IID,
                None,
                Some(&mut mine),
            )?;
            let get = |_| Error::from(E_FAIL);
            Ok(Scene {
                kind: n,
                hour: k.hour,
                size: (w, h),
                pic: g.shared(&t).ok_or_else(Error::empty)?,
                to: to.ok_or(()).map_err(get)?,
                vs: vs.ok_or(()).map_err(get)?,
                ps: ps.ok_or(()).map_err(get)?,
                now: now.ok_or(()).map_err(get)?,
                mine: mine.ok_or(()).map_err(get)?,
                ctx: d.GetImmediateContext()?.cast()?,
            })
        }
    }
    /// Draws the next picture. Never while Direct2D is drawing. `hour`: None for the one it looks best at.
    pub fn draw(&self, time: f32, hour: Option<f32>) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let now = [w, h, time + 40.0, hour.unwrap_or(self.hour)];
        unsafe {
            let c = &self.ctx;
            let mut old = None;
            c.SwapDeviceContextState(&self.mine, Some(&mut old));
            c.UpdateSubresource(&self.now, 0, None, now.as_ptr().cast(), 0, 0);
            c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.now.clone())]));
            let v = D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() };
            c.RSSetViewports(Some(&[v]));
            c.OMSetRenderTargets(Some(&[Some(self.to.clone())]), None);
            c.Draw(3, 0);
            c.OMSetRenderTargets(None, None);
            if let Some(o) = old {
                c.SwapDeviceContextState(&o, None)
            }
        }
    }
}
/// All of them, small, to choose from.
pub fn small(g: &Rc<Gfx>, w: u32, h: u32) -> Vec<Option<ID2D1Bitmap1>> {
    (0..NAMES.len() as u8)
        .map(|n| {
            let k = kind(n).filter(|_| !g.slow)?;
            let s = Scene::make(g, n, k, w, h).ok()?;
            s.draw(0.0, None);
            Some(s.pic)
        })
        .collect()
}
