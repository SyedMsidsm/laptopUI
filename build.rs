//! A sound of your own: put it in assets/output-check.wav and it plays instead of assets/tone.wav.
//! And the moving backgrounds in src/scenes.hlsl are made ready for the graphics card here, so Quanta itself needs no compiler.
use windows::{
    Win32::Graphics::{Direct3D::Fxc::*, Direct3D::ID3DBlob},
    core::*,
};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(own_tone)");
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/scenes.hlsl");
    if std::path::Path::new("assets/output-check.wav").exists() {
        println!("cargo:rustc-cfg=own_tone")
    }
    let text = std::fs::read("src/scenes.hlsl").unwrap();
    let to = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::thread::scope(|all| {
        for (name, kind) in [
            (s!("whole"), s!("vs_4_0")),
            (s!("planet"), s!("ps_4_0")),
            (s!("hole"), s!("ps_4_0")),
            (s!("meteors"), s!("ps_4_0")),
            (s!("nebula"), s!("ps_4_0")),
        ] {
            let (name, kind) = (name.0 as usize, kind.0 as usize);
            let (text, to) = (&text, &to);
            all.spawn(move || unsafe {
                let (name, kind) = (PCSTR(name as _), PCSTR(kind as _));
                let (mut code, mut bad): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
                let (at, n) = (text.as_ptr().cast(), text.len());
                let r = D3DCompile(at, n, None, None, None, name, kind, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut bad));
                let bytes = |b: ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec();
                let name = name.to_string().unwrap();
                if r.is_err() {
                    panic!("{name}: {}", String::from_utf8_lossy(&bad.map(bytes).unwrap_or_default()))
                }
                std::fs::write(to.join(format!("{name}.cso")), bytes(code.unwrap())).unwrap()
            });
        }
    })
}
