//! nova-dock.log next to config.json. The tray app has no console, so this is where problems show up.
//! Song titles and notification text are never written here.

use std::io::Write;
use std::sync::Mutex;

const MAX_BYTES: u64 = 256 * 1024; // then it moves to nova-dock.old.log

static LAST: Mutex<String> = Mutex::new(String::new());

pub fn path() -> std::path::PathBuf {
    crate::config::data_dir().join("nova-dock.log")
}

/// Append a line. A message identical to the previous one is skipped, so retry loops don't fill the file.
pub fn write(msg: &str) {
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if *last == msg {
            return;
        }
        *last = msg.to_string();
    }
    eprintln!("{msg}");
    let path = path();
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_file_name("nova-dock.old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {msg}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

/// Log the start of a process, and any panic that ends it.
pub fn init(what: &str) {
    write(&format!("nova-dock {} {what} started", env!("CARGO_PKG_VERSION")));
    std::panic::set_hook(Box::new(|info| write(&format!("crashed: {info}"))));
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
