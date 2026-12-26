//! A sound of your own: put it in assets/output-check.wav and it plays instead of assets/tone.wav.
fn main() {
    println!("cargo:rustc-check-cfg=cfg(own_tone)");
    println!("cargo:rerun-if-changed=assets");
    if std::path::Path::new("assets/output-check.wav").exists() {
        println!("cargo:rustc-cfg=own_tone")
    }
}
