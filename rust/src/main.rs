//! nova-dock (Rust): custom screens for the SteelSeries Arctis Nova Pro base station OLED.
//!
//!   nova-dock.exe              tray app
//!   nova-dock.exe --no-tray    console mode, Ctrl+C restores the stock screen
//!   nova-dock.exe --preview F  render every page / style / font to F (PGM) without the dock
//!   nova-dock.exe --screens D  write sample screens and visualizer animations to folder D (for the README)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod canvas;
mod config;
mod device;
mod gpu;
mod hotkeys;
mod idle;
mod log;
mod media;
mod notify;
mod pages;
mod preview;
mod sensors;
mod settings;
mod text;
mod timer;
mod tray;
mod viz;
mod weather;

use std::sync::OnceLock;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

static SHARED: OnceLock<app::Shared> = OnceLock::new();

/// False if nova-dock is already running (named mutex, held until exit).
fn single_instance() -> bool {
    unsafe {
        let _ = CreateMutexW(None, false, w!("Local\\nova-dock")); // leaked on purpose: held until exit
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--settings") {
        if let Err(e) = settings::run() {
            log!("settings: {e}");
        }
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--preview") {
        preview::sheet(args.get(i + 1).map(String::as_str).unwrap_or("preview.pgm"));
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--screens") {
        preview::screens(args.get(i + 1).map(String::as_str).unwrap_or("screens"));
        return;
    }
    if !single_instance() {
        eprintln!("already running");
        return;
    }
    log::init(if args.iter().any(|a| a == "--no-tray") { "(console)" } else { "(tray)" });
    let shared = app::new_state();
    let _ = SHARED.set(shared.clone());
    if args.iter().any(|a| a == "--no-tray") {
        unsafe extern "system" fn on_ctrl(_: u32) -> windows::core::BOOL {
            if let Some(s) = SHARED.get() {
                s.lock().unwrap().stop = true;
            }
            true.into()
        }
        unsafe {
            // release builds are GUI programs, which don't get Ctrl+C unless they join the terminal
            use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), true);
        }
        app::run(shared);
        return;
    }
    let s2 = shared.clone();
    let render = std::thread::spawn(move || app::run(s2));
    if let Err(e) = tray::run(shared.clone()) {
        log!("tray: {e}");
    }
    shared.lock().unwrap().stop = true;
    let _ = render.join();
}
