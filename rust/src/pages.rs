//! Pages and overlays.

use crate::canvas::{Canvas, H, W};
use crate::config::Config;
use crate::device::Status;
use crate::media::NowPlaying;
use crate::notify::Note;
use crate::sensors::System;
use crate::text::{BigFont, Text};
use crate::timer::{self, Timer};
use crate::viz::{Frame, Visualizer};
use crate::weather::{describe, Report};
use chrono::Local;
use std::time::Instant;

pub const BOTTOM: i32 = H - 2; // baseline of bottom text rows (1 px spare for the burn-in shift)
pub const ANIMATED: &[&str] = &["music", "visualizer"]; // pages that use audio
pub const ALWAYS_MOVING: &[&str] = &["dolphin", "warp"]; // styles that animate in silence

pub struct Ctx<'a> {
    pub cfg: &'a Config,
    pub text: &'a Text,
    pub big: &'a BigFont,
    pub status: &'a Status,
    pub now: &'a NowPlaying,
    pub system: Option<&'a mut System>, // None until the system page is first shown
    pub viz: &'a mut Visualizer,
    pub weather: &'a Report,
    pub timer: &'a Timer,
    pub frame: &'a Frame,
    pub viz_style: &'a str,
    pub t: f64,
}

pub fn draw_page(name: &str, c: &mut Canvas, ctx: &mut Ctx) {
    match name {
        "system" => page_system(c, ctx),
        "music" => page_music(c, ctx),
        "visualizer" => {
            ctx.viz.draw(c, ctx.viz_style, ctx.frame, 0, H - 1, ctx.t, ctx.cfg.visualizer_peaks)
        }
        "headset" => page_headset(c, ctx),
        "weather" => page_weather(c, ctx),
        "timer" => page_timer(c, ctx),
        _ => page_clock(c, ctx),
    }
}

fn battery_icon(c: &mut Canvas, x: i32, y: i32, level: Option<u8>) {
    c.rect(x, y, x + 9, y + 5);
    c.fill_rect(x + 10, y + 2, x + 10, y + 3, true);
    if let Some(l) = level.filter(|l| *l > 0) {
        c.fill_rect(x + 2, y + 2, x + 2 + (5.0 * l.min(8) as f32 / 8.0).round() as i32, y + 3, true);
    }
}

/// Draw s clipped to width with its top at y, scrolling it back and forth when too long.
fn scroll_text(c: &mut Canvas, text: &Text, x: i32, y: i32, s: &str, width: i32, t: f64) {
    let tw = text.width(s) as f64;
    let mut off = 0.0;
    if tw > width as f64 {
        // 20 px/s, 1.5 s pause at each end
        let span = tw - width as f64;
        let mv = span / 20.0;
        let p = t % (2.0 * mv + 3.0);
        off = if p < 1.5 {
            0.0
        } else if p < 1.5 + mv {
            (p - 1.5) * 20.0
        } else if p < 3.0 + mv {
            span
        } else {
            span - (p - 3.0 - mv) * 20.0
        };
    }
    let mut layer = Canvas::new(width, text.height(s) + 1);
    text.draw(&mut layer, -(off.round() as f32), 0, s);
    c.paste(&layer, x, y);
}

/// Hours and minutes, and AM/PM for a 12-hour clock.
fn clock_parts(h24: bool) -> (String, &'static str) {
    let now = Local::now();
    if h24 {
        return (now.format("%H:%M").to_string(), "");
    }
    use chrono::Timelike;
    (now.format("%I:%M").to_string().trim_start_matches('0').to_string(), if now.hour() < 12 { "AM" } else { "PM" })
}

fn clock_text(h24: bool) -> String {
    let (hhmm, ampm) = clock_parts(h24);
    format!("{hhmm}{ampm}")
}

/// Text drawn as large as fits in w x h: the chosen pixel font scaled by a whole number, so it stays crisp.
fn big_text(text: &Text, s: &str, w: i32, h: i32) -> Canvas {
    let small = text.render(s);
    let k = (w / small.w).min(h / small.h).max(1);
    small.scale(k)
}

fn page_clock(c: &mut Canvas, ctx: &mut Ctx) {
    let text = ctx.text;
    let now = Local::now();
    let (hhmm, ampm) = clock_parts(ctx.cfg.clock_24h);
    let date = now.format("%a %d %b").to_string();
    let date_top = BOTTOM - text.cap;
    text.draw_base(c, 0.0, BOTTOM, &date);
    let mut area = date_top - 3; // rows available for the big time
    if ctx.cfg.clock_seconds_bar {
        area -= 2;
        let sec = now.format("%S").to_string().parse::<f32>().unwrap_or(0.0);
        c.line(0, area + 1, (sec / 59.0 * (W - 1) as f32).round() as i32, area + 1);
    }
    let side = if ampm.is_empty() { 0 } else { text.width(ampm).ceil() as i32 + 3 };
    let big = if ctx.cfg.clock_font == "pixel" { big_text(text, &hhmm, W - 2 - side, area) } else { ctx.big.render(&hhmm) };
    let (x, y) = ((W - big.w - side) / 2, ((area - big.h) / 2).max(0));
    c.overlay(&big, x, y);
    text.draw_base(c, (x + big.w + 3) as f32, y + big.h, ampm);
    let room = W as f32 - text.width(&date); // big fonts: skip the status rather than overlap the date
    if ctx.status.connected == Some(false) && room > text.width("off") + 4.0 {
        text.draw_base(c, W as f32 - text.width("off"), BOTTOM, "off");
    } else if ctx.status.battery.is_some() && room > 15.0 {
        // a low battery blinks
        if !ctx.status.battery_low() || now.timestamp() % 2 == 0 {
            battery_icon(c, W - 12, BOTTOM - text.cap / 2 - 3, ctx.status.battery);
        }
    }
}

fn bar(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, frac: f32) {
    c.rect(x, y, x + w - 1, y + h - 1);
    let fill = ((w - 2) as f32 * frac.clamp(0.0, 1.0)).round() as i32;
    if fill > 0 {
        c.fill_rect(x + 1, y + 1, x + fill, y + h - 2, true);
    }
}

fn human(bps: f64) -> String {
    let mut v = bps;
    for unit in ["B", "K", "M", "G"] {
        if v < 1000.0 {
            return if unit == "B" || v >= 10.0 { format!("{v:.0}{unit}") } else { format!("{v:.1}{unit}") };
        }
        v /= 1024.0;
    }
    format!("{v:.0}T")
}

fn gb(n: u64) -> String {
    format!("{:.1}", n as f64 / (1u64 << 30) as f64)
}

/// Right-hand columns for a clock + temperature, longest first.
fn mhz_variants(mhz: Option<f64>, temp: Option<f64>) -> Vec<Vec<String>> {
    let t_long: Vec<String> = temp.map(|t| format!("{t:.0}\u{b0}C")).into_iter().collect();
    let t_short: Vec<String> = temp.map(|t| format!("{t:.0}\u{b0}")).into_iter().collect();
    let mut out = vec![];
    if let Some(m) = mhz.filter(|m| *m > 0.0) {
        out.push([vec![format!("{m:.0}MHz")], t_long.clone()].concat());
        out.push([vec![format!("{:.2}G", m / 1000.0)], t_short.clone()].concat());
        out.push([vec![format!("{:.1}G", m / 1000.0)], t_short.clone()].concat());
    }
    out.push(t_long);
    out.push(t_short);
    out.push(vec![]);
    out
}

/// Table of CPU / GPU / RAM / VRAM rows (label, %, details) with thin usage bars, then network.
/// Columns shrink to fit the chosen font; rows that don't fit are dropped, least important first.
fn page_system(c: &mut Canvas, ctx: &mut Ctx) {
    let text = ctx.text;
    let Some(s) = ctx.system.as_deref_mut() else { return };
    s.update();
    let cap = text.cap;
    let pitch = cap + 3; // text, 1 px gap, 1 px bar, 1 px gap
    let mut rows: Vec<(&str, f32, Vec<Vec<String>>)> = vec![("CPU", s.cpu, mhz_variants(s.cpu_mhz, s.cpu_temp))];
    if let Some(g) = &s.gpu {
        rows.push(("GPU", g.usage as f32, mhz_variants(g.clock.map(f64::from), g.temp.map(f64::from))));
    }
    rows.push((
        "RAM",
        s.ram,
        vec![vec![format!("{}/{}G", gb(s.ram_used), gb(s.ram_total))], vec![format!("{}G", gb(s.ram_used))], vec![]],
    ));
    if let Some(g) = &s.gpu {
        let pct = g.vram_used as f32 / g.vram_total.max(1) as f32 * 100.0;
        rows.push(("VRAM", pct, vec![
            vec![format!("{}/{}G", gb(g.vram_used), gb(g.vram_total))],
            vec![format!("{}G", gb(g.vram_used))],
            vec![],
        ]));
    }
    let fit = ((BOTTOM - cap - 2) / pitch) as usize; // rows that fit above the network line
    for drop in ["VRAM", "GPU", "RAM"] {
        if rows.len() <= fit {
            break;
        }
        rows.retain(|r| r.0 != drop);
    }
    rows.truncate(fit.max(1));

    let label_w = rows.iter().map(|r| text.width(r.0)).fold(0.0, f32::max);
    let pct_right = label_w + 4.0 + text.width("100%");
    let mut y = 0;
    for (label, pct, variants) in &rows {
        text.draw_base(c, 0.0, y + cap, label);
        let p = format!("{pct:.0}%");
        text.draw_base(c, pct_right - text.width(&p), y + cap, &p);
        for cols in variants {
            // first set of right-aligned columns that fits
            let widths: Vec<f32> = cols.iter().map(|s| text.width(s)).collect();
            let total: f32 = widths.iter().sum::<f32>() + 5.0 * cols.len().saturating_sub(1) as f32;
            if W as f32 - total >= pct_right + 5.0 {
                let mut x = W as f32;
                for (s, w) in cols.iter().zip(&widths).rev() {
                    text.draw_base(c, x - w, y + cap, s);
                    x -= w + 5.0;
                }
                break;
            }
        }
        let by = y + cap + 1; // usage bar: dotted track, solid fill
        let fill = (pct.clamp(0.0, 100.0) / 100.0 * (W - 1) as f32).round() as i32;
        c.line(0, by, fill, by);
        let mut x = fill + 2;
        while x < W {
            c.on(x, by);
            x += 3;
        }
        y += pitch;
    }

    // spare room (small fonts): CPU history graph
    let bot = BOTTOM - cap - 3;
    if bot - y >= 6 {
        for (x, v) in s.hist.iter().enumerate() {
            let h = (v / 100.0 * (bot - y) as f32).round() as i32;
            if h > 0 {
                c.line(x as i32, bot - h, x as i32, bot);
            }
        }
    }
    let net = format!("\u{2193}{} \u{2191}{}", human(s.down), human(s.up));
    text.draw_base(c, 0.0, BOTTOM, &net);
    let clock = clock_text(ctx.cfg.clock_24h);
    if text.width(&net) + text.width(&clock) + 6.0 <= W as f32 {
        text.draw_base(c, W as f32 - text.width(&clock), BOTTOM, &clock);
    }
}

/// Dotted track with a solid part, one row high.
fn thin_bar(c: &mut Canvas, y: i32, frac: f32) {
    let fill = (frac.clamp(0.0, 1.0) * (W - 1) as f32).round() as i32;
    c.line(0, y, fill, y);
    for x in (fill + 2..W).step_by(3) {
        c.on(x, y);
    }
}

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn page_music(c: &mut Canvas, ctx: &mut Ctx) {
    let text = ctx.text;
    let np = ctx.now;
    let batt = ctx.status.battery.is_some();
    let paused = np.paused();
    let mut right = W; // icons in the top right corner
    if batt {
        right -= 11;
        battery_icon(c, right, ((text.cap - 6) / 2).max(0), ctx.status.battery);
    }
    if paused {
        right -= if batt { 7 } else { 5 };
        c.fill_rect(right, 1, right + 1, 7, true);
        c.fill_rect(right + 3, 1, right + 4, 7, true);
    }
    let mut top;
    if !np.title.is_empty() {
        scroll_text(c, text, 0, 0, &np.title, if right < W { right - 2 } else { W }, ctx.t);
        top = text.height(&np.title) + 2;
        if !np.artist.is_empty() {
            scroll_text(c, text, 0, top, &np.artist, W, ctx.t + 1.0);
            top += text.height(&np.artist) + 2;
        }
    } else {
        text.draw(c, 0.0, 0, &clock_text(ctx.cfg.clock_24h));
        top = text.cap + 3;
    }
    let position = np.position().filter(|_| ctx.cfg.music_progress);
    if let Some((pos, len)) = position.filter(|_| top <= H - 18) {
        thin_bar(c, top - 1, (pos / len) as f32);
        top += 2;
    }
    if paused && !ctx.frame.playing {
        // nothing to visualize: show where it stopped
        let s = position.map_or("Paused".into(), |(pos, len)| format!("{} / {}", mmss(pos), mmss(len)));
        let y = top + (H - top - text.cap) / 2;
        text.draw_base(c, ((W as f32 - text.width(&s)) / 2.0).max(0.0), y + text.cap, &s);
        return;
    }
    ctx.viz.draw(c, ctx.viz_style, ctx.frame, top.min(H - 16), H - 1, ctx.t, ctx.cfg.visualizer_peaks);
}

/// Headset and spare battery. The dock reports 8 steps.
fn page_headset(c: &mut Canvas, ctx: &mut Ctx) {
    let (text, st) = (ctx.text, ctx.status);
    if st.battery.is_none() && st.connected.is_none() {
        centred(c, text, &["No battery info"]);
        return;
    }
    let off = st.connected == Some(false);
    let pitch = H / 2;
    for (i, (label, level, off)) in [("Headset", st.battery, off), ("Spare", st.spare, false)].into_iter().enumerate() {
        let y = i as i32 * pitch;
        let level = level.filter(|l| *l > 0 && !off);
        let value = match level {
            _ if off => "off".to_string(),
            Some(l) => format!("{}%", percent(l)),
            None => "--".to_string(),
        };
        text.draw_base(c, 0.0, y + text.cap, label);
        text.draw_base(c, W as f32 - text.width(&value), y + text.cap, &value);
        bar(c, 0, y + text.cap + 4, W, (pitch - text.cap - 8).clamp(4, 12), level.map_or(0.0, |l| percent(l) as f32 / 100.0));
    }
}

pub fn percent(level: u8) -> u32 {
    level.min(8) as u32 * 100 / 8
}

fn centred(c: &mut Canvas, text: &Text, lines: &[&str]) {
    let pitch = text.cap + 6;
    let y0 = (H - pitch * lines.len() as i32 + 6) / 2;
    for (i, l) in lines.iter().enumerate() {
        text.draw_base(c, ((W as f32 - text.width(l)) / 2.0).max(0.0), y0 + i as i32 * pitch + text.cap, l);
    }
}

fn cloud(c: &mut Canvas, x: i32, y: i32, v: bool) {
    // drawn twice, first without the pixels and one larger, so it stands out from the sun behind it
    let g = if v { 0.0 } else { 1.5 };
    let (x, y) = (x as f32, y as f32);
    for (x0, y0, x1, y1) in [(0.0, 6.0, 10.0, 15.0), (5.0, 0.0, 17.0, 13.0), (13.0, 5.0, 23.0, 15.0), (5.0, 9.0, 18.0, 15.0)] {
        c.ellipse(x + x0 - g, y + y0 - g, x + x1 + g, y + y1 + g, Some(v));
    }
}

/// 26 x 26 weather symbol.
fn weather_icon(c: &mut Canvas, x: i32, y: i32, code: u32, day: bool) {
    let sky = |c: &mut Canvas, cx: i32, cy: i32, r: i32| {
        let (fx, fy, fr) = (cx as f32, cy as f32, r as f32);
        c.ellipse(fx - fr, fy - fr, fx + fr, fy + fr, Some(true));
        if day {
            for i in 0..8 {
                let (s, k) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                c.linef(fx + k * (fr + 3.0), fy + s * (fr + 3.0), fx + k * (fr + 5.0), fy + s * (fr + 5.0));
            }
        } else {
            c.ellipse(fx - fr * 0.2, fy - fr * 1.3, fx + fr * 1.6, fy + fr * 0.5, Some(false)); // crescent
        }
    };
    match code {
        0 => sky(c, x + 13, y + 13, 7),
        1 | 2 => {
            sky(c, x + 16, y + 9, 5);
            cloud(c, x, y + 9, false);
            cloud(c, x, y + 9, true);
        }
        45 | 48 => {
            for (i, (a, b)) in [(3, 20), (0, 24), (5, 25), (1, 21)].into_iter().enumerate() {
                c.fill_rect(x + a, y + 4 + i as i32 * 5, x + b, y + 5 + i as i32 * 5, true);
            }
        }
        _ => {
            cloud(c, x + 1, y + if code == 3 { 6 } else { 0 }, true);
            match code {
                71..=77 | 85 | 86 => {
                    for (dx, dy) in [(4, 18), (12, 18), (20, 18), (8, 23), (16, 23)] {
                        c.fill_rect(x + dx, y + dy, x + dx + 1, y + dy + 1, true);
                    }
                }
                95..=99 => c.polyline(&[(x + 14, y + 17), (x + 10, y + 21), (x + 15, y + 21), (x + 11, y + 26)]),
                51..=67 | 80..=82 => {
                    let long = if code < 60 { 3 } else { 6 }; // drizzle or rain
                    for dx in [6, 13, 20] {
                        c.line(x + dx, y + 18, x + dx - long / 2, y + 18 + long);
                    }
                }
                _ => {}
            }
        }
    }
}

fn page_weather(c: &mut Canvas, ctx: &mut Ctx) {
    let text = ctx.text;
    let w = match ctx.weather {
        _ if ctx.cfg.weather_location.trim().is_empty() => return centred(c, text, &["Weather", "Set a place", "in Settings"]),
        Report::Loading => return centred(c, text, &["Weather", "Loading..."]),
        Report::Failed(e) => return centred(c, text, &["Weather", e]),
        Report::Ready(w) => w,
    };
    let range = format!("{:.0}/{:.0}\u{b0}", w.high, w.low);
    let range_w = text.width(&range).ceil() as i32;
    text.draw_base(c, (W - range_w) as f32, BOTTOM, &range);
    let label = |c: &mut Canvas, base: i32, s: &str, width: i32| scroll_text(c, text, 0, base - text.above(s), s, width, ctx.t);
    label(c, BOTTOM, describe(w.code), W - range_w - 4);
    let mut area = BOTTOM - text.cap - 4;
    if text.cap <= 11 {
        label(c, area, &w.place, W);
        area -= text.above(&w.place) + 3;
    }
    weather_icon(c, 8, ((area - 26) / 2).max(0), w.code, w.day);
    let temp = big_text(text, &format!("{:.0}\u{b0}", w.temp), 78, area - 2);
    c.overlay(&temp, 44 + (78 - temp.w) / 2, ((area - temp.h) / 2).max(0));
}

fn page_timer(c: &mut Canvas, ctx: &mut Ctx) {
    let (text, tm, now) = (ctx.text, ctx.timer, Instant::now());
    let area = BOTTOM - text.cap - 8;
    let left = if tm.active() { tm.remaining(now) } else { std::time::Duration::from_secs(ctx.cfg.timer_minutes as u64 * 60) };
    let big = big_text(text, &timer::format(left), W - 4, area);
    c.overlay(&big, (W - big.w) / 2, ((area - big.h) / 2).max(0));
    thin_bar(c, area + 3, if tm.active() { tm.fraction(now) } else { 1.0 });
    let state = if tm.running() { "Timer" } else if tm.active() { "Paused" } else { "Ready" };
    text.draw_base(c, 0.0, BOTTOM, state);
    let clock = clock_text(ctx.cfg.clock_24h);
    if text.width(state) + text.width(&clock) + 6.0 <= W as f32 {
        text.draw_base(c, W as f32 - text.width(&clock), BOTTOM, &clock);
    }
}

/// Split into lines no wider than `width`, at spaces where possible.
fn wrap(text: &Text, s: &str, width: f32) -> Vec<String> {
    let mut lines = vec![];
    let mut line = String::new();
    for word in s.split_whitespace() {
        let joined = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if text.width(&joined) <= width {
            line = joined;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        for ch in word.chars() {
            // a word wider than the screen, or a language without spaces
            if !line.is_empty() && text.width(&line) + text.width(&ch.to_string()) > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push(ch);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Full-screen notification: the app in an inverted title bar, then as much text as fits.
pub fn draw_note(c: &mut Canvas, text: &Text, n: &Note, t: f64) {
    c.fill_rect(0, 0, W - 1, H - 1, false);
    let app = if n.app.is_empty() { "Notification" } else { &n.app };
    let bar_h = text.height(app) + 2;
    let mut title = Canvas::new(W - 4, bar_h);
    text.draw(&mut title, 0.0, 1, app);
    c.fill_rect(0, 0, W - 1, bar_h - 1, true);
    for y in 0..title.h {
        for x in 0..title.w {
            if title.get(x, y) {
                c.set(x + 2, y, false);
            }
        }
    }
    let mut y = bar_h + 2;
    if !n.title.is_empty() {
        scroll_text(c, text, 0, y, &n.title, W, t);
        y += text.height(&n.title) + 2;
    }
    for l in wrap(text, &n.body, W as f32) {
        if y + text.above(&l) > BOTTOM {
            break;
        }
        text.draw(c, 0.0, y, &l);
        y += text.height(&l) + 1;
    }
}

/// Centred box with a label and, optionally, a percentage bar.
pub fn overlay_box(c: &mut Canvas, text: &Text, label: &str, value: Option<f32>) {
    let cap = text.cap;
    let inner = cap + if value.is_some() { 10 } else { 0 };
    let y0 = (H - inner) / 2 - 4;
    c.fill_rect(4, y0, W - 5, y0 + inner + 7, false);
    c.rect(4, y0, W - 5, y0 + inner + 7);
    text.draw(c, 8.0, y0 + 4, label);
    if let Some(v) = value {
        let pct = format!("{:.0}%", v * 100.0);
        text.draw(c, W as f32 - 8.0 - text.width(&pct), y0 + 4, &pct);
        bar(c, 8, y0 + cap + 7, W - 16, 6, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::Status;
    use crate::weather::Weather;

    fn fonts_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fonts")
    }

    #[test]
    fn every_page_draws_with_every_font() {
        let big = BigFont::bahnschrift();
        let mut timer = Timer::default();
        timer.start(25, Instant::now());
        let status = Status { battery: Some(6), spare: Some(8), connected: Some(true), ..Default::default() };
        let now = NowPlaying { title: "A title that is far too long to fit".into(), artist: "\u{5468}".into(), ..Default::default() };
        for (key, ..) in crate::text::BUILTIN {
            let text = Text::new(&fonts_dir(), key);
            for page in crate::config::PAGES.iter().filter(|p| !["system", "visualizer"].contains(p)) {
                for code in [0, 2, 3, 45, 53, 63, 75, 95] {
                    let cfg = Config { clock_24h: code != 0, weather_location: "x".into(), ..Default::default() };
                    let w = Report::Ready(Weather { place: "Istanbul".into(), temp: -12.0, high: 3.0, low: -14.0, code, day: code != 2 });
                    let mut c = Canvas::screen();
                    let mut ctx = Ctx {
                        cfg: &cfg, text: &text, big: &big, status: &status, now: &now, system: None, viz: &mut Visualizer::new(),
                        weather: &w, timer: &timer, frame: &Frame::default(), viz_style: "bars", t: 3.0,
                    };
                    draw_page(page, &mut c, &mut ctx);
                    assert!(c.bbox().is_some(), "{page} is blank with {key}");
                }
            }
        }
    }

    #[test]
    fn wraps_words_and_languages_without_spaces() {
        let text = Text::new(&fonts_dir(), "pixel-operator");
        for s in ["the quick brown fox jumps over the lazy dog", "\u{6674}\u{5929}\u{5468}\u{6770}\u{4f26}\u{6674}\u{5929}\u{5468}\u{6770}\u{4f26}"] {
            let lines = wrap(&text, s, 60.0);
            assert!(lines.len() > 1 && lines.iter().all(|l| text.width(l) <= 60.0));
            assert_eq!(lines.concat().replace(' ', ""), s.replace(' ', ""));
        }
    }

    #[test]
    fn battery_steps() {
        assert_eq!([0, 2, 4, 8, 9].map(percent), [0, 25, 50, 100, 100]);
    }
}
