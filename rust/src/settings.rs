//! Settings window (`nova-dock --settings`), started by the tray process.
//! Settings go straight to config.json; the live preview and status arrive on stdin;
//! page / pause buttons are sent back on stdout.

use crate::config::{self, Config, PAGES};
use crate::hotkeys;
use crate::text::fonts;
use crate::tray::{autostart_enabled, icon_rgba, open_file, set_autostart, PAGE_NAMES};
use crate::viz::STYLES;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Feed {
    frame: Vec<bool>,
    status: String,
    problem: String,
    paused: bool,
    raise: bool,
    ctx: Option<egui::Context>,
}

struct App {
    cfg: Config,
    mtime: Option<std::time::SystemTime>,
    feed: Arc<Mutex<Feed>>,
    tex: Option<TextureHandle>,
    devices: Vec<String>,
    autostart: bool,
    tab: usize,
    place: String,                  // weather place while it is being typed
    capture: Option<(i32, String)>, // hotkey being set, and what was wrong with the last try
}

const TABS: &[&str] = &["Display", "Pages", "Music", "Sleep", "Alerts", "Hotkeys"];

fn send(line: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn set(key: &str, v: impl Into<Value>) {
    config::set(key, v);
}

fn combo(ui: &mut egui::Ui, id: &str, current: &str, options: &[(String, String)], width: f32) -> Option<String> {
    let mut picked = None;
    let shown = options.iter().find(|o| o.0 == current).map_or(current.to_string(), |o| o.1.clone());
    egui::ComboBox::from_id_salt(id).width(width).selected_text(shown).show_ui(ui, |ui| {
        for (value, label) in options {
            if ui.selectable_label(value == current, label).clicked() {
                picked = Some(value.clone());
            }
        }
    });
    picked
}

fn number(ui: &mut egui::Ui, key: &str, v: u32, lo: u32, hi: u32) {
    let mut x = v;
    if ui.add(egui::DragValue::new(&mut x).range(lo..=hi)).changed() {
        set(key, x);
    }
}

fn check(ui: &mut egui::Ui, key: &str, v: bool, label: &str) {
    let mut x = v;
    if ui.checkbox(&mut x, label).changed() {
        set(key, x);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // follow changes made from the tray menu
        let m = config::mtime();
        if m != self.mtime {
            self.mtime = m;
            self.cfg = config::load(Some(&self.cfg));
        }
        let (frame, status, problem, paused, raise) = {
            let mut f = self.feed.lock().unwrap();
            f.ctx.get_or_insert_with(|| ctx.clone());
            let r = f.raise;
            f.raise = false;
            (f.frame.clone(), f.status.clone(), f.problem.clone(), f.paused, r)
        };
        if raise {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if frame.len() == 128 * 64 {
            let on = Color32::from_rgb(0xa8, 0xdc, 0xff);
            let img = ColorImage {
                size: [128, 64],
                pixels: frame.iter().map(|b| if *b { on } else { Color32::BLACK }).collect(),
            };
            match &mut self.tex {
                Some(t) => t.set(img, TextureOptions::NEAREST),
                None => self.tex = Some(ctx.load_texture("preview", img, TextureOptions::NEAREST)),
            }
        }
        let cfg = self.cfg.clone();

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                if let Some(t) = &self.tex {
                    ui.image(egui::load::SizedTexture::new(t.id(), [384.0, 192.0]));
                }
                ui.weak(&status);
                ui.horizontal(|ui| {
                    if ui.button("◀ Page").clicked() {
                        send("PAGE -1");
                    }
                    if ui.button("Page ▶").clicked() {
                        send("PAGE 1");
                    }
                    let mut p = paused;
                    if ui.checkbox(&mut p, "SteelSeries screen").changed() {
                        send(if p { "PAUSE 1" } else { "PAUSE 0" });
                    }
                });
            });
            if !problem.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, &problem);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (i, name) in TABS.iter().enumerate() {
                    ui.selectable_value(&mut self.tab, i, *name);
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().max_height(ui.available_height() - 34.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                match TABS[self.tab] {
                    "Display" => self.display(ui, &cfg),
                    "Pages" => self.pages(ui, &cfg),
                    "Music" => self.music(ui, &cfg),
                    "Sleep" => sleep(ui, &cfg),
                    "Alerts" => alerts(ui, &cfg),
                    _ => self.hotkeys(ui, &cfg),
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut self.autostart, "Start with Windows").changed() {
                    set_autostart(self.autostart);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button("Open config.json").clicked() {
                        open_file(&config::config_path());
                    }
                    if ui.button("Log").clicked() {
                        open_file(&crate::log::path());
                    }
                });
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn grid(ui: &mut egui::Ui, id: &str, f: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([14.0, 9.0]).show(ui, f);
}

fn sleep(ui: &mut egui::Ui, cfg: &Config) {
    ui.label("Rests the screen to protect it from burn-in.");
    ui.horizontal(|ui| {
        ui.label("After");
        number(ui, "sleep_minutes", cfg.sleep_minutes, 0, 600);
        ui.label("min without keyboard or mouse (0 = never)");
    });
    ui.weak("Sound or a running timer keeps it awake.");
    check(ui, "sleep_on_lock", cfg.sleep_on_lock, "When the PC is locked");
    check(ui, "sleep_headset_off", cfg.sleep_headset_off, "When the headset is off");
    ui.horizontal(|ui| {
        ui.label("Then");
        if let Some(v) = combo(ui, "sleepmode", &cfg.sleep_mode, &pairs(&[("off", "Blank the screen"), ("dim", "Dim the screen")]), 160.0) {
            set("sleep_mode", v);
        }
    });
    ui.horizontal(|ui| {
        ui.label("While awake, shift the picture every");
        number(ui, "pixel_shift_minutes", cfg.pixel_shift_minutes, 0, 60);
        ui.label("min (0 = off)");
    });
}

fn alerts(ui: &mut egui::Ui, cfg: &Config) {
    check(ui, "low_battery_warning", cfg.low_battery_warning, "Warn when the headset battery is low");
    ui.separator();
    check(ui, "notifications", cfg.notifications, "Show Windows notifications");
    ui.weak("Discord, mail and other apps. Message text appears on the dock, except while the PC is locked or the screen is asleep.");
    ui.horizontal(|ui| {
        ui.label("Show each for");
        number(ui, "notification_seconds", cfg.notification_seconds, 1, 60);
        ui.label("s");
    });
}

impl App {
    fn display(&mut self, ui: &mut egui::Ui, cfg: &Config) {
        grid(ui, "display", |ui| {
            ui.label("Brightness");
            let mut b = cfg.brightness;
            if ui.add(egui::Slider::new(&mut b, 1..=10)).changed() {
                set("brightness", b);
            }
            ui.end_row();
            ui.label("Font");
            let opts: Vec<(String, String)> = fonts().iter().map(|f| (f.key.clone(), f.label.clone())).collect();
            if let Some(v) = combo(ui, "font", &cfg.font, &opts, 240.0) {
                set("font", v);
            }
            ui.end_row();
            ui.label("Big clock");
            if let Some(v) = combo(ui, "clockfont", &cfg.clock_font, &pairs(&[("classic", "Classic"), ("pixel", "Pixel (uses the font)")]), 240.0) {
                set("clock_font", v);
            }
            ui.end_row();
        });
        check(ui, "clock_24h", cfg.clock_24h, "24-hour clock");
        check(ui, "clock_seconds_bar", cfg.clock_seconds_bar, "Clock seconds bar");
    }

    fn pages(&mut self, ui: &mut egui::Ui, cfg: &Config) {
        ui.columns(2, |cols| {
            for (i, (p, label)) in PAGE_NAMES.iter().enumerate() {
                let mut on = cfg.pages.iter().any(|x| x == p);
                if cols[i % 2].checkbox(&mut on, *label).changed() {
                    let mut pages: Vec<&str> =
                        PAGES.iter().copied().filter(|q| if q == p { on } else { cfg.pages.iter().any(|x| x == q) }).collect();
                    if pages.is_empty() {
                        pages.push("clock");
                    }
                    set("pages", json!(pages));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Change page every");
            number(ui, "rotate_seconds", cfg.rotate_seconds, 0, 3600);
            ui.label("s (0 = off)");
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Weather for");
            let edit = ui.add(egui::TextEdit::singleline(&mut self.place).hint_text("Istanbul, Turkey").desired_width(180.0));
            if edit.lost_focus() {
                if self.place != cfg.weather_location {
                    set("weather_location", self.place.trim());
                }
            } else if !edit.has_focus() {
                self.place = cfg.weather_location.clone();
            }
            check(ui, "weather_fahrenheit", cfg.weather_fahrenheit, "°F");
        });
        ui.weak("The place name is sent to open-meteo.com while the weather page is on.");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Timer");
            number(ui, "timer_minutes", cfg.timer_minutes, 1, 1440);
            ui.label("min");
            if ui.button("Start / pause").clicked() {
                send("TIMER TOGGLE");
            }
            if ui.button("Stop").clicked() {
                send("TIMER RESET");
            }
        });
    }

    fn music(&mut self, ui: &mut egui::Ui, cfg: &Config) {
        check(ui, "auto_music", cfg.auto_music, "Show the music page while a media app plays");
        check(ui, "music_progress", cfg.music_progress, "Progress bar");
        check(ui, "visualizer_peaks", cfg.visualizer_peaks, "Peak markers");
        grid(ui, "music", |ui| {
            ui.label("Visualizer");
            let opts: Vec<(String, String)> =
                std::iter::once("auto").chain(STYLES.iter().copied()).map(|s| (s.to_string(), s.to_string())).collect();
            if let Some(v) = combo(ui, "viz", &cfg.visualizer, &opts, 240.0) {
                set("visualizer", v);
            }
            ui.end_row();
            ui.label("Auto: switch every");
            ui.horizontal(|ui| {
                number(ui, "visualizer_auto_seconds", cfg.visualizer_auto_seconds, 5, 600);
                ui.label("s");
            });
            ui.end_row();
            ui.label("Audio source");
            let opts: Vec<(String, String)> = std::iter::once((String::new(), "(default output)".to_string()))
                .chain(self.devices.iter().map(|d| (d.clone(), d.clone())))
                .collect();
            if let Some(v) = combo(ui, "dev", &cfg.audio_device, &opts, 240.0) {
                set("audio_device", v);
            }
            ui.end_row();
        });
    }

    fn hotkeys(&mut self, ui: &mut egui::Ui, cfg: &Config) {
        self.capture_key(ui, cfg);
        grid(ui, "hotkeys", |ui| {
            for &(id, what) in hotkeys::ACTIONS {
                ui.label(what);
                let current = hotkeys::combo(&cfg.hotkeys, id);
                ui.horizontal(|ui| {
                    let waiting = self.capture.as_ref().is_some_and(|c| c.0 == id);
                    let label = if waiting { "Press keys..." } else if current.is_empty() { "(none)" } else { current };
                    if ui.add_sized([150.0, 20.0], egui::Button::new(label)).clicked() {
                        self.capture = if waiting { None } else { Some((id, String::new())) };
                    }
                    if !current.is_empty() && ui.small_button("Clear").clicked() {
                        set("hotkeys", json!(hotkeys::with(&cfg.hotkeys, id, "")));
                    }
                });
                ui.end_row();
            }
        });
        match &self.capture {
            Some((_, e)) if !e.is_empty() => ui.colored_label(ui.visuals().warn_fg_color, e),
            Some(_) => ui.weak("Hold Ctrl, Alt or Shift and press a key. Esc cancels."),
            None => ui.weak("Click a combination to change it."),
        };
    }

    fn capture_key(&mut self, ui: &mut egui::Ui, cfg: &Config) {
        let Some((id, _)) = self.capture else { return };
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, m)) = pressed else { return };
        if key == egui::Key::Escape {
            self.capture = None;
            return;
        }
        let mut combo = String::new();
        for (on, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
            if on {
                combo += name;
            }
        }
        combo += key.name();
        match hotkeys::parse(&combo) {
            Ok(_) => {
                set("hotkeys", json!(hotkeys::with(&cfg.hotkeys, id, &combo)));
                self.capture = None;
            }
            Err(e) => self.capture = Some((id, e)),
        }
    }
}

pub fn run() -> anyhow::Result<()> {
    let feed = Arc::new(Mutex::new(Feed::default()));
    let f = feed.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let mut g = f.lock().unwrap();
            if let Some(hex) = line.strip_prefix("FRAME ") {
                g.frame = hex
                    .chars()
                    .flat_map(|c| {
                        let n = c.to_digit(16).unwrap_or(0);
                        (0..4).rev().map(move |i| n >> i & 1 == 1)
                    })
                    .collect();
            } else if let Some(s) = line.strip_prefix("STATUS ") {
                g.status = s.to_string();
            } else if let Some(s) = line.strip_prefix("PROBLEM ") {
                g.problem = s.to_string();
            } else if let Some(p) = line.strip_prefix("PAUSED ") {
                g.paused = p == "1";
            } else if line == "RAISE" {
                g.raise = true;
                if let Some(c) = &g.ctx {
                    c.request_repaint();
                }
            }
        }
        // the tray process went away: close too
        if let Some(c) = &f.lock().unwrap().ctx {
            c.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    });
    let cfg = config::load(None);
    let app = App {
        place: cfg.weather_location.clone(),
        cfg,
        mtime: config::mtime(),
        feed,
        tex: None,
        devices: crate::audio::output_devices(),
        autostart: autostart_enabled(),
        tab: 0,
        capture: None,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("nova-dock")
            .with_inner_size([440.0, 580.0])
            .with_resizable(false)
            .with_icon(egui::IconData { rgba: icon_rgba(true), width: 32, height: 32 }),
        ..Default::default()
    };
    eframe::run_native("nova-dock", options, Box::new(|_| Ok(Box::new(app)))).map_err(|e| anyhow::anyhow!("{e}"))
}
