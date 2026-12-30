//! Render loop plus the state the tray menu and settings window read and change.

use crate::audio::Audio;
use crate::canvas::{Canvas, H, W};
use crate::config::{self, Config};
use crate::device::{pixel_shift, Dock, DockStatus, Status};
use crate::idle;
use crate::log;
use crate::pages::{self, Ctx, ALWAYS_MOVING, ANIMATED};
use crate::sensors::System;
use crate::text::{BigFont, FontDef, Text};
use crate::timer::Timer;
use crate::viz::{Frame, Visualizer, STYLES};
use crate::weather::Report;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Resolves the visualizer style: fixed, or "auto" = new style per track and every N seconds.
pub struct StylePicker {
    pub over: Option<String>, // set by hotkey: a style name or "auto"
    auto_i: usize,
    auto_t: Instant,
    track: Option<String>,
    label_t: Option<Instant>,
}

impl StylePicker {
    fn new() -> Self {
        StylePicker { over: None, auto_i: 0, auto_t: Instant::now(), track: None, label_t: None }
    }

    fn cycle(&mut self, cfg: &Config) {
        let opts: Vec<&str> = std::iter::once("auto").chain(STYLES.iter().copied()).collect();
        let cur = self.over.clone().unwrap_or(cfg.visualizer.clone());
        let i = opts.iter().position(|o| *o == cur).unwrap_or(0);
        self.over = Some(opts[(i + 1) % opts.len()].to_string());
        self.label_t = Some(Instant::now());
    }

    fn style(&mut self, cfg: &Config, title: &str) -> String {
        let mode = self.over.clone().unwrap_or(cfg.visualizer.clone());
        if mode != "auto" {
            return mode;
        }
        if self.track.as_deref() != Some(title) || self.auto_t.elapsed().as_secs() > cfg.visualizer_auto_seconds as u64 {
            if self.track.is_some() {
                self.auto_i += 1;
            }
            self.track = Some(title.to_string());
            self.auto_t = Instant::now();
        }
        STYLES[self.auto_i % STYLES.len()].to_string()
    }

    fn label(&self, cfg: &Config) -> Option<String> {
        self.label_t
            .filter(|t| t.elapsed() < Duration::from_millis(1500))
            .map(|_| self.over.clone().unwrap_or(cfg.visualizer.clone()))
    }
}

pub struct State {
    pub cfg: Config,
    pub page_i: usize,
    page_t: Instant,
    manual_t: Option<Instant>,
    pub paused: bool,
    pub page: String,          // page currently on screen
    pub frame: Canvas,         // last frame, for the settings preview
    pub connected: bool,
    pub viz_style: String,
    pub asleep: bool,
    pub timer: Timer,
    pub hotkey_problems: Vec<String>,
    pub notify_problem: Option<String>,
    pub picker: StylePicker,
    pub stop: bool,
    pub changed: bool,         // tray menu / tooltip need a refresh
}

pub type Shared = Arc<Mutex<State>>;

pub fn new_state() -> Shared {
    Arc::new(Mutex::new(State {
        cfg: config::load(None),
        page_i: 0,
        page_t: Instant::now(),
        manual_t: None,
        paused: false,
        page: String::new(),
        frame: Canvas::screen(),
        connected: false,
        viz_style: "bars".into(),
        asleep: false,
        timer: Timer::default(),
        hotkey_problems: vec![],
        notify_problem: None,
        picker: StylePicker::new(),
        stop: false,
        changed: true,
    }))
}

// --- controls (called from tray / hotkeys / settings window) ---
impl State {
    pub fn step_page(&mut self, step: i32) {
        let n = self.cfg.pages.len() as i32;
        self.page_i = ((self.page_i as i32 + step).rem_euclid(n)) as usize;
        self.page_t = Instant::now();
        self.manual_t = Some(Instant::now());
    }

    pub fn show_page(&mut self, name: &str) {
        if let Some(i) = self.cfg.pages.iter().position(|p| p == name) {
            self.page_i = i;
            self.page_t = Instant::now();
            self.manual_t = Some(Instant::now());
        }
    }

    pub fn timer_toggle(&mut self) {
        self.timer.toggle(self.cfg.timer_minutes, Instant::now());
        self.show_timer();
    }

    pub fn timer_start(&mut self, minutes: u32) {
        self.timer.start(minutes, Instant::now());
        self.show_timer();
    }

    /// A timer that was started should be visible, even if its page wasn't turned on yet.
    fn show_timer(&mut self) {
        if !self.timer.active() {
            return;
        }
        if !self.cfg.pages.iter().any(|p| p == "timer") {
            self.cfg.pages.push("timer".into());
            config::set("pages", self.cfg.pages.clone());
        }
        self.show_page("timer");
    }

    /// Things the user should know about, for the settings window.
    pub fn problem(&self) -> Option<String> {
        config::problem().or_else(|| self.hotkey_problems.first().cloned()).or_else(|| self.notify_problem.clone())
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.changed = true;
    }

    pub fn on_key(&mut self, k: usize) {
        match k {
            3 => self.paused = !self.paused,
            5 => self.timer_toggle(),
            4 => {
                let cfg = self.cfg.clone();
                self.picker.cycle(&cfg)
            }
            1 => self.step_page(1),
            _ => self.step_page(-1),
        }
        self.changed = true;
    }
}

/// Everything the loop owns (not shared with other threads).
struct Engine {
    text: Text,
    font: String,
    fonts: Arc<Vec<FontDef>>,
    big: BigFont,
    system: Option<System>, // created the first time the system page is shown (NVML costs ~28 MB)
    viz: Visualizer,
    audio: Option<Audio>,
    audio_retry: Instant,
    outputs: Arc<AtomicU32>, // changes when an output device comes, goes or becomes the default
    outputs_seen: u32,
    now: Arc<Mutex<crate::media::NowPlaying>>,
    weather: crate::weather::Client,
    notes: crate::notify::Watcher,
    battery_seen: Option<u8>,
    battery_warned: Option<Instant>,
    battery_logged: bool,
    idle_t: Option<Instant>,
    idle: (u32, bool), // seconds without input, locked
    started: Instant,
}

impl Engine {
    /// Capture from the right device: reopened when it disappears, when Windows switches output, and
    /// every few seconds while there is none.
    fn update_audio(&mut self, device: &str) {
        let outputs = self.outputs.load(Ordering::Relaxed);
        if outputs != self.outputs_seen || self.audio.as_ref().is_some_and(|a| a.dead()) {
            self.outputs_seen = outputs;
            self.audio = None;
            self.audio_retry = Instant::now();
        }
        if self.audio.is_none() && Instant::now() >= self.audio_retry {
            match Audio::new(device) {
                Ok(a) => self.audio = Some(a),
                Err(e) => log!("audio capture unavailable: {e}"),
            }
            self.audio_retry = Instant::now() + Duration::from_secs(5);
        }
    }

    /// True for a few seconds after the headset battery drops to a low step.
    fn battery_warning(&mut self, status: &Status) -> bool {
        if !self.battery_logged && status.battery.is_some() {
            self.battery_logged = true;
            log!("headset: connected {:?}, battery {:?}, spare {:?} (of 8)", status.connected, status.battery, status.spare);
        }
        if battery_dropped(&mut self.battery_seen, status) {
            self.battery_warned = Some(Instant::now());
        }
        self.battery_warned.is_some_and(|t| t.elapsed() < Duration::from_secs(6))
    }
}

/// Low, and lower than last time. The dock reports 0 while the headset is off, which doesn't count.
fn battery_dropped(seen: &mut Option<u8>, status: &Status) -> bool {
    let Some(b) = status.battery.filter(|b| *b > 0 && status.connected != Some(false)) else { return false };
    let dropped = status.battery_low() && seen.is_none_or(|s| b < s);
    *seen = Some(b);
    dropped
}

/// Everything about a frame except its pixels, which go to State.
struct Rendered {
    next: Duration,
    brightness: u8,
}

pub fn run(shared: Shared) {
    let dir = config::data_dir();
    let font = shared.lock().unwrap().cfg.font.clone();
    let mut e = Engine {
        text: Text::new(&dir.join("fonts"), &font),
        font,
        fonts: crate::text::fonts(),
        big: BigFont::bahnschrift(),
        system: None,
        viz: Visualizer::new(),
        audio: None,
        audio_retry: Instant::now(),
        outputs: crate::audio::watch_outputs(),
        outputs_seen: 0,
        now: crate::media::start(),
        weather: crate::weather::Client::start(),
        notes: crate::notify::Watcher::start(),
        battery_seen: None,
        battery_warned: None,
        battery_logged: false,
        idle_t: None,
        idle: (0, false),
        started: Instant::now(),
    };
    let mut cfg_mtime = config::mtime();
    let mut fonts_t = Instant::now();
    let mut dock: Option<(Dock, DockStatus)> = None;
    let mut brightness = 0; // what the dock is set to
    let mut stock_shown = false;
    let mut next_t = Instant::now();

    while !shared.lock().unwrap().stop {
        let step = (|| -> anyhow::Result<Duration> {
            if dock.is_none() {
                let d = Dock::connect()?;
                let st = DockStatus::start(&d);
                dock = Some((d, st));
                brightness = 0;
                stock_shown = false;
                let mut s = shared.lock().unwrap();
                s.connected = true;
                s.changed = true;
                log!("connected to base station");
            }
            let (d, st) = dock.as_mut().unwrap();

            // config and font hot reload
            let m = config::mtime();
            let mut fonts_changed = false;
            if fonts_t.elapsed() > Duration::from_secs(2) {
                fonts_t = Instant::now();
                let f = crate::text::fonts();
                fonts_changed = !Arc::ptr_eq(&f, &e.fonts);
                e.fonts = f;
            }
            if m != cfg_mtime || fonts_changed {
                let mut s = shared.lock().unwrap();
                if m != cfg_mtime {
                    s.picker.over = None;
                }
                cfg_mtime = m;
                let old = s.cfg.clone();
                s.cfg = config::load(Some(&old));
                s.page_i %= s.cfg.pages.len();
                s.changed = true;
                if s.cfg.audio_device != old.audio_device {
                    e.audio = None;
                    e.audio_retry = Instant::now();
                }
                if s.cfg.font != e.font || fonts_changed {
                    e.font = s.cfg.font.clone();
                    e.text = Text::new(&dir.join("fonts"), &e.font);
                }
            }
            let cfg = shared.lock().unwrap().cfg.clone();
            e.update_audio(&cfg.audio_device);
            e.notes.enable(cfg.notifications);

            if shared.lock().unwrap().paused {
                if !stock_shown {
                    if brightness != cfg.brightness {
                        d.brightness(cfg.brightness)?;
                        brightness = cfg.brightness;
                    }
                    d.stock_ui()?;
                    stock_shown = true;
                }
                return Ok(Duration::from_millis(200));
            }
            stock_shown = false;

            let r = render(&shared, &mut e, &st.get());
            if r.brightness != brightness {
                d.brightness(r.brightness)?;
                brightness = r.brightness;
            }
            let frame = shared.lock().unwrap().frame.clone();
            d.draw(&frame)?;
            Ok(r.next)
        })();
        match step {
            Ok(interval) => {
                // sleep until the next frame is due, so drawing time doesn't lower the frame rate
                next_t = (next_t + interval).max(Instant::now());
                std::thread::sleep(next_t.saturating_duration_since(Instant::now()));
            }
            Err(err) => {
                log!("dock: {err}; retrying");
                dock = None;
                {
                    let mut s = shared.lock().unwrap();
                    s.connected = false;
                    s.changed = true;
                }
                std::thread::sleep(Duration::from_secs(3));
                next_t = Instant::now();
            }
        }
    }
    if let Some((d, _)) = &dock {
        let _ = d.brightness(shared.lock().unwrap().cfg.brightness); // it may be dimmed
    }
    drop(dock); // Dock::drop restores the stock UI
    log!("stopped, SteelSeries screen restored");
}

/// Music takes over when a media app plays. Other sounds (a chat ping, a game) don't count, unless
/// Windows can't tell what is playing.
fn music_playing(np: &crate::media::NowPlaying, sound: bool) -> bool {
    sound && (np.playing || !np.available)
}

fn render(shared: &Shared, e: &mut Engine, status: &Status) -> Rendered {
    let now_playing = e.now.lock().unwrap().clone();
    let sound = e.audio.as_ref().is_some_and(|a| a.playing());
    let every = if shared.lock().unwrap().asleep { 200 } else { 1000 }; // wake up quickly
    if e.idle_t.is_none_or(|t| t.elapsed() > Duration::from_millis(every)) {
        e.idle_t = Some(Instant::now());
        e.idle = (idle::idle_seconds(), idle::locked());
    }
    let (cfg, name, style, label, timer, ringing, asleep) = {
        let mut s = shared.lock().unwrap();
        let n = s.cfg.pages.len();
        if s.cfg.rotate_seconds > 0 && s.page_t.elapsed().as_secs() > s.cfg.rotate_seconds as u64 {
            s.page_i = (s.page_i + 1) % n;
            s.page_t = Instant::now();
        }
        let ringing = s.timer.ringing(Instant::now());
        let mut name = s.cfg.pages[s.page_i % n].clone();
        // auto-switch to music while it plays, unless a page was picked recently or a timer is being watched
        let recent = s.manual_t.is_some_and(|t| t.elapsed() < Duration::from_secs(30));
        let watching = name == "timer" && s.timer.active();
        if s.cfg.auto_music && music_playing(&now_playing, sound) && !recent && !watching && !ANIMATED.contains(&name.as_str()) {
            name = "music".into();
        }
        if name != s.page {
            s.page = name.clone();
            s.changed = true;
        }
        let now = idle::Now {
            idle: e.idle.0,
            locked: e.idle.1,
            headset_off: status.connected == Some(false),
            busy: sound || s.timer.running(),
        };
        let asleep = idle::should_sleep(&s.cfg, &now) && !ringing && !status.volume_overlay();
        if asleep != s.asleep {
            log!("screen {}", if asleep { "asleep" } else { "awake" });
            s.asleep = asleep;
        }
        s.notify_problem = e.notes.problem();
        let cfg = s.cfg.clone();
        let style = if ANIMATED.contains(&name.as_str()) { s.picker.style(&cfg, &now_playing.title) } else { s.viz_style.clone() };
        s.viz_style = style.clone();
        let label = s.picker.label(&cfg);
        (cfg, name, style, label, s.timer.clone(), ringing, s.asleep)
    };
    let warning = e.battery_warning(status) && cfg.low_battery_warning;
    let weather = if cfg.pages.iter().any(|p| p == "weather") && !cfg.weather_location.trim().is_empty() {
        e.weather.report(&cfg.weather_location, cfg.weather_fahrenheit)
    } else {
        e.weather.stop();
        Report::Loading
    };
    if asleep && cfg.sleep_mode == "off" {
        shared.lock().unwrap().frame = Canvas::new(W, H);
        return Rendered { next: Duration::from_millis(250), brightness: cfg.brightness };
    }

    let frame = if ANIMATED.contains(&name.as_str()) {
        e.audio.as_mut().map(|a| a.analyze()).unwrap_or_default()
    } else {
        Frame::default()
    };
    if name == "system" {
        e.system.get_or_insert_with(System::new);
    }
    let mut c = Canvas::new(W, H);
    let t = e.started.elapsed().as_secs_f64();
    let mut ctx = Ctx {
        cfg: &cfg,
        text: &e.text,
        big: &e.big,
        status,
        now: &now_playing,
        system: e.system.as_mut(),
        viz: &mut e.viz,
        weather: &weather,
        timer: &timer,
        frame: &frame,
        viz_style: &style,
        t,
    };
    pages::draw_page(&name, &mut c, &mut ctx);
    // nothing private on a locked or unattended screen
    let note = if asleep || e.idle.1 { None } else { e.notes.current(cfg.notification_seconds) };
    if let Some(n) = &note {
        pages::draw_note(&mut c, &e.text, n, t);
    }
    if ringing {
        pages::overlay_box(&mut c, &e.text, "Time's up", None);
        if (t * 2.0) as u64 % 2 == 0 {
            c.px.iter_mut().for_each(|p| *p = !*p); // flash
        }
    } else if status.volume_overlay() {
        pages::overlay_box(&mut c, &e.text, "VOL", status.volume);
    } else if warning {
        pages::overlay_box(&mut c, &e.text, "Battery", status.battery.map(|b| pages::percent(b) as f32 / 100.0));
    } else if let Some(l) = &label {
        pages::overlay_box(&mut c, &e.text, &format!("style: {l}"), None);
    }
    shared.lock().unwrap().frame = pixel_shift(&c, cfg.pixel_shift_minutes);
    // some animations keep moving in silence; the rest only need speed while sound plays
    let animated = ANIMATED.contains(&name.as_str()) && (sound || ALWAYS_MOVING.contains(&style.as_str()));
    let fast = animated || status.volume_overlay() || label.is_some() || note.is_some();
    Rendered {
        next: match () {
            _ if asleep => Duration::from_millis(500),
            _ if fast => Duration::from_micros(33_333),
            _ if ringing || (name == "timer" && timer.running()) => Duration::from_millis(100),
            _ => Duration::from_millis(500),
        },
        brightness: if asleep { 1 } else { cfg.brightness },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::NowPlaying;

    #[test]
    fn only_media_apps_switch_to_music() {
        let np = |available, playing| NowPlaying { available, playing, ..Default::default() };
        assert!(music_playing(&np(true, true), true));
        assert!(!music_playing(&np(true, false), true), "a chat ping");
        assert!(!music_playing(&np(true, true), false), "muted");
        assert!(music_playing(&np(false, false), true), "no media controls: go by sound");
    }

    #[test]
    fn warns_once_per_low_battery_step() {
        let st = |battery, on| Status { battery: Some(battery), connected: Some(on), ..Default::default() };
        let mut seen = None;
        let steps = [(0, false), (2, true), (2, true), (1, true), (0, false), (1, true), (8, true), (3, true), (2, true)];
        let warned = steps.map(|(b, on)| battery_dropped(&mut seen, &st(b, on)));
        assert_eq!(warned, [false, true, false, true, false, false, false, false, true]);
    }
}
