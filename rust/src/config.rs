//! config.json: typed settings with defaults; unknown keys are preserved when saving.

use crate::log;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Key combinations such as "Ctrl+Alt+Right"; "" = not assigned.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    pub next_page: String,
    pub prev_page: String,
    pub next_style: String,
    pub toggle_screen: String,
    pub timer: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys {
            next_page: "Ctrl+Alt+Right".into(),
            prev_page: "Ctrl+Alt+Left".into(),
            next_style: "Ctrl+Alt+Up".into(),
            toggle_screen: "Ctrl+Alt+Down".into(),
            timer: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub pages: Vec<String>,
    pub rotate_seconds: u32,
    pub auto_music: bool,
    pub music_progress: bool,
    pub brightness: u8,
    pub sleep_minutes: u32,
    pub sleep_on_lock: bool,
    pub sleep_headset_off: bool,
    pub sleep_mode: String,
    pub low_battery_warning: bool,
    pub clock_24h: bool,
    pub clock_seconds_bar: bool,
    pub clock_font: String,
    pub font: String,
    pub visualizer: String,
    pub visualizer_auto_seconds: u32,
    pub visualizer_peaks: bool,
    pub audio_device: String,
    pub weather_location: String,
    pub weather_fahrenheit: bool,
    pub timer_minutes: u32,
    pub notifications: bool,
    pub notification_seconds: u32,
    pub pixel_shift_minutes: u32,
    pub hotkeys: Hotkeys,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            pages: vec!["clock".into(), "system".into(), "music".into()],
            rotate_seconds: 0,
            auto_music: true,
            music_progress: true,
            brightness: 6,
            sleep_minutes: 10,
            sleep_on_lock: true,
            sleep_headset_off: false,
            sleep_mode: "off".into(),
            low_battery_warning: true,
            clock_24h: true,
            clock_seconds_bar: true,
            clock_font: "classic".into(),
            font: "pixel-operator".into(),
            visualizer: "auto".into(),
            visualizer_auto_seconds: 45,
            visualizer_peaks: false,
            audio_device: String::new(),
            weather_location: String::new(),
            weather_fahrenheit: false,
            timer_minutes: 25,
            notifications: false,
            notification_seconds: 5,
            pixel_shift_minutes: 3,
            hotkeys: Hotkeys::default(),
        }
    }
}

pub const PAGES: &[&str] = &["clock", "system", "music", "visualizer", "headset", "weather", "timer"];

/// Last contents that parsed, so a broken file can be repaired without losing settings.
static LAST_GOOD: Mutex<Option<Map<String, Value>>> = Mutex::new(None);
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

/// What is wrong with config.json right now, if anything.
pub fn problem() -> Option<String> {
    PROBLEM.lock().unwrap().clone()
}

/// Folder holding config.json and fonts/: $NOVA_DOCK_HOME, else the nearest ancestor of the
/// executable that has a fonts/ folder (so rust/target/release/nova-dock.exe finds the project root).
pub fn data_dir() -> PathBuf {
    if let Ok(h) = std::env::var("NOVA_DOCK_HOME") {
        return PathBuf::from(h);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let mut d = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    loop {
        if d.join("fonts").is_dir() {
            return d;
        }
        if !d.pop() {
            return exe.parent().map(Path::to_path_buf).unwrap_or_default();
        }
    }
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// Held while config.json is read or changed. The settings window is a separate process, so this is a
/// named mutex.
struct FileLock(windows::Win32::Foundation::HANDLE);

impl FileLock {
    fn new() -> Option<FileLock> {
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        unsafe {
            let h = CreateMutexW(None, false, windows::core::w!("Local\\nova-dock-config")).ok()?;
            WaitForSingleObject(h, 2000);
            Some(FileLock(h))
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.0);
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

enum Contents {
    Missing,
    Unreadable(String), // locked or no access: leave it alone
    Broken(String),     // not valid JSON
    Good(Map<String, Value>),
}

fn read(path: &Path) -> Contents {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Contents::Missing,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Contents::Broken("not UTF-8 text".into()),
        Err(e) => return Contents::Unreadable(e.to_string()),
    };
    // Notepad can save a byte order mark, which JSON doesn't allow
    match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(m)) => Contents::Good(m),
        Ok(_) => Contents::Broken("expected { ... }".into()),
        Err(e) => Contents::Broken(e.to_string()),
    }
}

/// Write through a temporary file, so a crash or a reader never sees half a file.
fn write(path: &Path, m: &Map<String, Value>) {
    let Ok(text) = serde_json::to_string_pretty(m) else { return };
    let tmp = path.with_file_name("config.json.tmp");
    if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)) {
        log!("can't save config.json: {e}");
    }
}

fn defaults() -> Map<String, Value> {
    match serde_json::to_value(Config::default()) {
        Ok(Value::Object(m)) => m,
        _ => unreachable!(),
    }
}

/// Typed settings. A key with a wrong type falls back to its default without affecting the others.
fn typed(user: &Map<String, Value>) -> (Config, Vec<String>) {
    let mut m = defaults();
    let mut bad = vec![];
    for (k, v) in user {
        let Some(old) = m.get(k).cloned() else { continue };
        m.insert(k.clone(), v.clone());
        if serde_json::from_value::<Config>(Value::Object(m.clone())).is_err() {
            m.insert(k.clone(), old);
            bad.push(k.clone());
        }
    }
    (serde_json::from_value(Value::Object(m)).unwrap_or_default(), bad)
}

fn sanitize(cfg: &mut Config) {
    cfg.pages.retain(|p| PAGES.contains(&p.as_str()));
    if cfg.pages.is_empty() {
        cfg.pages = vec!["clock".into()];
    }
    if cfg.visualizer != "auto" && !crate::viz::STYLES.contains(&cfg.visualizer.as_str()) {
        cfg.visualizer = "auto".into();
    }
    if !["off", "dim"].contains(&cfg.sleep_mode.as_str()) {
        cfg.sleep_mode = "off".into();
    }
    if !crate::text::fonts().iter().any(|f| f.key == cfg.font) {
        cfg.font = "pixel-operator".into();
    }
    cfg.brightness = cfg.brightness.clamp(1, 10);
    cfg.timer_minutes = cfg.timer_minutes.clamp(1, 24 * 60);
    cfg.notification_seconds = cfg.notification_seconds.clamp(1, 60);
}

/// Load, creating the file and adding any missing keys so new settings are discoverable.
pub fn load(prev: Option<&Config>) -> Config {
    load_from(&config_path(), prev)
}

fn load_from(path: &Path, prev: Option<&Config>) -> Config {
    let _lock = FileLock::new();
    let mut user = match read(path) {
        Contents::Good(m) => m,
        Contents::Missing => {
            write(path, &defaults());
            defaults()
        }
        Contents::Broken(e) | Contents::Unreadable(e) => {
            log!("config.json can't be used ({e}); keeping the last good settings");
            *PROBLEM.lock().unwrap() = Some(format!("config.json has a mistake: {e}"));
            return prev.cloned().unwrap_or_default();
        }
    };
    let mut added = false;
    for (k, v) in defaults() {
        if !user.contains_key(&k) {
            user.insert(k, v);
            added = true;
        }
    }
    if added {
        write(path, &user);
    }
    let (mut cfg, bad) = typed(&user);
    sanitize(&mut cfg);
    *PROBLEM.lock().unwrap() = (!bad.is_empty()).then(|| format!("config.json: wrong value for {}", bad.join(", ")));
    if !bad.is_empty() {
        log!("config.json: wrong value for {}; using the default", bad.join(", "));
    }
    *LAST_GOOD.lock().unwrap() = Some(user);
    cfg
}

/// Merge changes into config.json; the render loop picks them up on its next frame.
pub fn save(changes: Map<String, Value>) {
    let good = LAST_GOOD.lock().unwrap().clone();
    save_to(&config_path(), changes, good);
}

fn save_to(path: &Path, changes: Map<String, Value>, last_good: Option<Map<String, Value>>) {
    let _lock = FileLock::new();
    let mut user = match read(path) {
        Contents::Good(m) => m,
        Contents::Missing => last_good.unwrap_or_else(defaults),
        Contents::Broken(_) => {
            // keep the hand-edited file for the user, and carry on from the last settings that worked
            let kept = path.with_file_name("config.broken.json");
            if let Err(e) = std::fs::copy(path, &kept) {
                log!("config.json is broken and can't be backed up ({e}); change not saved");
                return;
            }
            log!("config.json was broken: kept as config.broken.json, restored the last good settings");
            last_good.unwrap_or_else(defaults)
        }
        Contents::Unreadable(e) => {
            log!("can't read config.json ({e}); change not saved");
            return;
        }
    };
    for (k, v) in changes {
        user.insert(k, v);
    }
    write(path, &user);
}

pub fn set(key: &str, value: impl Into<Value>) {
    let mut m = Map::new();
    m.insert(key.to_string(), value.into());
    save(m);
}

pub fn mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(config_path()).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config.json of its own for each test.
    fn file(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-dock-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(&p, text).unwrap();
        p
    }

    fn one(key: &str, v: Value) -> Map<String, Value> {
        Map::from_iter([(key.to_string(), v)])
    }

    fn good(path: &Path) -> Map<String, Value> {
        match read(path) {
            Contents::Good(m) => m,
            _ => panic!("config.json is not valid"),
        }
    }

    #[test]
    fn saving_over_a_broken_file_keeps_the_settings() {
        let p = file("broken", "{ \"brightness\": 9, oops");
        let last = Map::from_iter([("brightness".to_string(), 9.into()), ("clock_24h".to_string(), false.into())]);
        save_to(&p, one("rotate_seconds", 5.into()), Some(last));
        let m = good(&p);
        assert_eq!((&m["brightness"], &m["clock_24h"], &m["rotate_seconds"]), (&9.into(), &false.into(), &5.into()));
        let kept = std::fs::read_to_string(p.with_file_name("config.broken.json")).unwrap();
        assert!(kept.contains("oops"));
    }

    #[test]
    fn loading_a_broken_file_leaves_it_alone() {
        let p = file("load-broken", "{ nope");
        let prev = Config { brightness: 3, ..Default::default() };
        assert_eq!(load_from(&p, Some(&prev)).brightness, 3);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ nope");
    }

    #[test]
    fn one_wrong_value_does_not_reset_the_rest() {
        let (cfg, bad) = typed(&Map::from_iter([
            ("brightness".to_string(), "bright".into()),
            ("clock_24h".to_string(), false.into()),
        ]));
        assert_eq!((cfg.brightness, cfg.clock_24h), (6, false));
        assert_eq!(bad, ["brightness"]);
    }

    #[test]
    fn unknown_keys_and_byte_order_mark_survive() {
        let p = file("bom", "\u{feff}{\"mine\": 1, \"brightness\": 4}");
        assert_eq!(load_from(&p, None).brightness, 4);
        save_to(&p, one("brightness", 5.into()), None);
        let m = good(&p);
        assert_eq!((&m["mine"], &m["brightness"]), (&1.into(), &5.into()));
    }

    #[test]
    fn removed_pages_and_styles_are_ignored() {
        let mut cfg = Config { pages: vec!["gone".into()], visualizer: "gone".into(), ..Default::default() };
        sanitize(&mut cfg);
        assert_eq!((cfg.pages, cfg.visualizer), (vec!["clock".to_string()], "auto".to_string()));
    }
}
