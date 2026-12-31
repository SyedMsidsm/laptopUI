//! Quanta: a calm, light space desktop for Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod access;
mod apps;
mod assist;
mod back;
mod bar;
mod bits;
mod cards;
mod clips;
mod convert;
mod cursor;
mod deep;
mod desk;
mod drawer;
mod emoji;
mod fetch;
mod files;
mod find;
mod flip;
mod folders;
mod games;
mod get;
mod gfx;
mod hear;
mod jump;
mod keys;
mod lines;
mod live;
mod load;
mod media;
mod names;
mod notch;
mod notify;
mod office;
mod paper;
mod pdf;
mod pics;
mod pins;
mod playing;
mod pointer;
mod prism;
mod prompt;
mod quick;
mod recent;
mod remind;
mod record;
mod ring;
mod run;
mod safety;
mod scene;
mod screens;
mod setup;
mod sheet;
mod shot;
mod skin;
mod side;
mod sky;
mod snap;
mod spaces;
mod spot;
mod start;
mod sum;
mod switches;
mod sys;
mod tasks;
mod time;
mod tray;
mod tune;
mod ui;
mod voice;
mod watch;
mod weather;
mod words;
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::{Ole::OleInitialize, Threading::GetCurrentThreadId},
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

fn main() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // Until a new program gets its first message, Windows shows the busy pointer, up to five seconds. The helpers get no others.
    unsafe {
        if PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0)).is_ok() {
            let _ = GetMessageW(&mut MSG::default(), None, 0, 0);
        }
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id = args.get(1).and_then(|a| a.parse().ok());
    match (args.first().map(String::as_str), id) {
        (Some("desktop"), Some(guard)) => desktop(guard),
        (Some("guard"), Some(desktop)) => safety::guard_for(desktop),
        (Some("off"), _) => safety::off(),
        // The helper that lists all file names. It ends with the desktop it works for.
        (Some("names"), Some(desktop)) => {
            safety::end_with(desktop);
            let all = args.get(2).is_some_and(|a| a == "all");
            std::process::exit(names::walk(all).is_err() as i32)
        }
        // The window to choose files or a folder, for the task manager, the converter and a download.
        (Some("pick"), Some(desktop)) => {
            safety::end_with(desktop);
            let owner = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(0);
            print!("{}", watch::choose(owner, args.get(3).map_or("", |a| a)).unwrap_or_default())
        }
        // The helper that hears whether you talk, while the teleprompter follows you.
        (Some("voice"), Some(desktop)) => {
            safety::end_with(desktop);
            voice::listen(std::env::var_os("QUANTA_VOICE"))
        }
        // The helper that hears what you say to Quanta.
        (Some("hear"), Some(desktop)) => {
            safety::end_with(desktop);
            hear::helper()
        }
        // The window "Quanta voice".
        (Some("tune"), Some(desktop)) => {
            safety::end_with(desktop);
            if let Err(e) = tune::run() {
                eprintln!("{e}")
            }
        }
        // The helper that converts files. It ends when the desktop stops talking to it.
        (Some("convert"), _) => convert::helper(),
        // The helper that downloads. It ends when the desktop stops talking to it.
        (Some("fetch"), _) => fetch::helper(args.get(1).map_or("", |a| a)),
        // The helper that films the screen. When the desktop ends it saves the film first.
        (Some("record"), _) => record::helper(&args[1..]),
        _ => safety::guard(),
    }
}
fn desktop(guard: u32) {
    let Some(off) = safety::claim() else { return };
    // The same as CoInitializeEx, and it can carry things into other programs.
    let _ = unsafe { OleInitialize(None) };
    safety::keep_guarded(guard);
    let end = desk::run(off);
    clips::settle();
    match end {
        Ok(()) => {
            safety::restore();
            std::process::exit(0)
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(safety::AGAIN)
        }
    }
}
