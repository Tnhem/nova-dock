//! Renders pages with sample data, for checking the drawing code and for the README. No dock needed.

use crate::canvas::{Canvas, H, W};
use crate::config::Config;
use crate::device::Status;
use crate::media::{NowPlaying, Progress};
use crate::notify::Note;
use crate::sensors::{Gpu, System};
use crate::text::{BigFont, Text};
use crate::timer::Timer;
use crate::viz::{Frame, Visualizer, STYLES};
use crate::weather::{Report, Weather};
use crate::{config, pages};
use std::time::{Duration, Instant};

struct Sample {
    cfg: Config,
    status: Status,
    system: System,
    big: BigFont,
    weather: Report,
    timer: Timer,
}

impl Sample {
    fn new() -> Sample {
        let mut system = System::new();
        std::thread::sleep(Duration::from_millis(1100));
        system.update();
        let mut timer = Timer::default();
        timer.start(25, Instant::now() - Duration::from_secs(433));
        Sample {
            cfg: Config { weather_location: "Istanbul".into(), ..Default::default() },
            status: Status { battery: Some(6), spare: Some(8), connected: Some(true), volume: Some(0.6), ..Default::default() },
            system,
            big: BigFont::bahnschrift(),
            weather: Report::Ready(Weather { place: "Istanbul".into(), temp: 21.0, high: 24.0, low: 15.0, code: 2, day: true }),
            timer,
        }
    }

    fn page(&mut self, text: &Text, page: &str, now: &NowPlaying, frame: &Frame, style: &str, viz: &mut Visualizer, t: f64) -> Canvas {
        let mut c = Canvas::screen();
        let mut ctx = pages::Ctx {
            cfg: &self.cfg, text, big: &self.big, status: &self.status, now, system: Some(&mut self.system), viz,
            weather: &self.weather, timer: &self.timer, frame, viz_style: style, t,
        };
        pages::draw_page(page, &mut c, &mut ctx);
        c
    }
}

fn song(title: &str, artist: &str) -> NowPlaying {
    let progress = Some(Progress { pos: 83.0, len: 251.0, at: Instant::now() });
    NowPlaying { available: true, title: title.into(), artist: artist.into(), playing: true, progress }
}

/// Made-up music: a 120 bpm beat under slowly moving bands.
fn music(t: f32) -> Frame {
    let beat = t % 0.5;
    let kick = (-beat * 7.0).exp();
    let mut f = Frame { playing: true, loud: 0.4 + 0.25 * kick, bass: 0.35 + 0.6 * kick, beat: beat < 1.0 / 30.0, ..Default::default() };
    for (i, b) in f.bands.iter_mut().enumerate() {
        let x = i as f32;
        let wave = 0.5 + 0.5 * (x * 0.45 + t * 2.3).sin() * (x * 0.17 - t * 3.1).cos();
        *b = ((0.85 - x / 110.0) * (0.35 + 0.65 * wave) + kick * 0.45 * (-x / 9.0).exp()).clamp(0.0, 1.0);
    }
    for (x, w) in f.wave.iter_mut().enumerate() {
        let x = x as f32;
        *w = ((x * 0.11 + t * 9.0).sin() * 0.55 + (x * 0.31 - t * 5.0).sin() * 0.3) * (0.5 + 0.5 * kick);
    }
    f
}

fn write_pgm(path: &std::path::Path, tiles: &[Canvas], cols: usize, scale: usize, gap: usize) {
    let (tw, th) = (W as usize * scale + gap, H as usize * scale + gap);
    let (sw, sh) = (cols * tw, tiles.len().div_ceil(cols) * th);
    let mut img = vec![70u8; sw * sh];
    for (i, t) in tiles.iter().enumerate() {
        let (ox, oy) = ((i % cols) * tw, (i / cols) * th);
        for y in 0..H as usize * scale {
            for x in 0..W as usize * scale {
                img[(oy + y) * sw + ox + x] = if t.get((x / scale) as i32, (y / scale) as i32) { 255 } else { 0 };
            }
        }
    }
    let mut data = format!("P5 {sw} {sh} 255\n").into_bytes();
    data.extend(img);
    match std::fs::write(path, data) {
        Ok(()) => println!("wrote {}", path.display()),
        Err(e) => println!("can't write {}: {e}", path.display()),
    }
}

/// Contact sheet: every font x page, then every visualizer style.
pub fn sheet(out: &str) {
    let dir = config::data_dir().join("fonts");
    let mut s = Sample::new();
    let mut viz = Visualizer::new();
    let f = music(0.1);
    let mut tiles = vec![];
    for font in crate::text::fonts().iter() {
        let text = Text::new(&dir, &font.key);
        for (page, now, clock_font, h24) in [
            ("clock", song("", ""), "classic", true),
            ("clock", song("", ""), "pixel", false),
            ("system", song("", ""), "classic", true),
            ("music", song("With A Smile", "SYNDRA & Flerian"), "classic", true),
            ("music", song("\u{6674}\u{5929}", "\u{5468}\u{6770}\u{4f26}"), "classic", true),
            ("headset", song("", ""), "classic", true),
            ("weather", song("", ""), "classic", true),
            ("timer", song("", ""), "classic", true),
        ] {
            s.cfg.clock_font = clock_font.into();
            s.cfg.clock_24h = h24;
            tiles.push(s.page(&text, page, &now, &f, "bars", &mut viz, 0.0));
        }
        let paused = NowPlaying { playing: false, ..song("With A Smile", "SYNDRA & Flerian") };
        tiles.push(s.page(&text, "music", &paused, &Frame::default(), "bars", &mut viz, 0.0));
        let mut c = Canvas::screen();
        pages::overlay_box(&mut c, &text, "VOL", Some(0.6));
        tiles.push(c);
        let mut c = Canvas::screen();
        let note = Note { app: "Discord".into(), title: "Alex".into(), body: "are you coming online tonight? we need one more".into() };
        pages::draw_note(&mut c, &text, &note, 0.0);
        tiles.push(c);
    }
    let text = Text::new(&dir, "pixel-operator");
    for style in STYLES {
        tiles.push(animation(&mut s, &text, style, "visualizer", 40).pop().unwrap());
    }
    write_pgm(out.as_ref(), &tiles, 11, 2, 6);
}

fn animation(s: &mut Sample, text: &Text, style: &str, page: &str, frames: usize) -> Vec<Canvas> {
    let mut viz = Visualizer::new();
    let now = song("Night Drive", "Sample Artist");
    (0..frames).map(|i| {
        let t = i as f32 / 30.0;
        s.page(text, page, &now, &music(t), style, &mut viz, 100.0 + t as f64)
    }).collect()
}

/// One file per page, and one tall file of stacked frames per visualizer style.
pub fn screens(out: &str) {
    let out = std::path::Path::new(out);
    if let Err(e) = std::fs::create_dir_all(out) {
        println!("can't create {}: {e}", out.display());
        return;
    }
    let text = Text::new(&config::data_dir().join("fonts"), "pixel-operator");
    let mut s = Sample::new();
    // sample readings instead of this PC's
    s.system.cpu = 23.0;
    s.system.cpu_mhz = Some(4880.0);
    s.system.cpu_temp = Some(54.0);
    (s.system.ram, s.system.ram_used, s.system.ram_total) = (47.0, 15 << 30, 32 << 30);
    s.system.gpu = Some(Gpu { usage: 38, clock: Some(2610), temp: Some(61), vram_used: 6 << 30, vram_total: 16 << 30 });
    (s.system.down, s.system.up) = (2.4e6, 310e3);
    let save = |name: &str, frames: &[Canvas]| write_pgm(&out.join(format!("{name}.pgm")), frames, 1, 1, 0);
    let idle = song("", "");
    for page in ["clock", "system", "headset", "weather", "timer"] {
        let c = s.page(&text, page, &idle, &Frame::default(), "bars", &mut Visualizer::new(), 0.0);
        save(page, &[c]);
    }
    let mut c = Canvas::screen();
    let note = Note { app: "Discord".into(), title: "Alex".into(), body: "are you coming online tonight?".into() };
    pages::draw_note(&mut c, &text, &note, 0.0);
    save("notification", &[c]);
    save("music", &animation(&mut s, &text, "bars", "music", 120)[60..]); // skip the warm-up
    for style in STYLES {
        save(style, &animation(&mut s, &text, style, "visualizer", 120)[60..]);
    }
}
