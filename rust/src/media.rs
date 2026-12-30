//! Now playing from Windows media controls (Spotify, browsers, ...), polled every second in a thread.

use crate::log;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

#[derive(Clone, Default)]
pub struct NowPlaying {
    pub available: bool, // false: Windows media controls can't be read
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub progress: Option<Progress>,
}

#[derive(Clone)]
pub struct Progress {
    pub pos: f64, // seconds, at `at`
    pub len: f64,
    pub at: Instant,
}

impl NowPlaying {
    /// (position, length) in seconds right now; the position is carried forward between polls.
    pub fn position(&self) -> Option<(f64, f64)> {
        let p = self.progress.as_ref()?;
        let run = if self.playing { p.at.elapsed().as_secs_f64() } else { 0.0 };
        Some(((p.pos + run).clamp(0.0, p.len), p.len))
    }

    pub fn paused(&self) -> bool {
        !self.playing && !self.title.is_empty()
    }
}

fn is_playing(s: &Session) -> bool {
    s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|p| p == Status::Playing)
}

/// 100 ns ticks since 1601, like WinRT's DateTime.
fn now_ticks() -> i64 {
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (unix.as_nanos() / 100) as i64 + 116_444_736_000_000_000
}

fn progress(s: &Session, playing: bool) -> Option<Progress> {
    let t = s.GetTimelineProperties().ok()?;
    let (start, end) = (t.StartTime().ok()?.Duration, t.EndTime().ok()?.Duration);
    let len = (end - start) as f64 / 1e7;
    if len <= 1.0 {
        return None; // live streams and apps that don't report it
    }
    let mut pos = (t.Position().ok()?.Duration - start) as f64 / 1e7;
    let updated = t.LastUpdatedTime().ok()?.UniversalTime;
    if playing && updated > 0 {
        // apps only report the position now and then
        pos += ((now_ticks() - updated) as f64 / 1e7).max(0.0);
    }
    Some(Progress { pos: pos.clamp(0.0, len), len, at: Instant::now() })
}

/// The session that is playing, else the one Windows considers current.
fn poll(mgr: &Manager) -> windows::core::Result<NowPlaying> {
    let current = mgr.GetCurrentSession();
    let s = match &current {
        Ok(s) if is_playing(s) => s.clone(),
        _ => match mgr.GetSessions()?.into_iter().find(is_playing) {
            Some(s) => s,
            None => current?,
        },
    };
    let p = s.TryGetMediaPropertiesAsync()?.get()?;
    let playing = is_playing(&s);
    Ok(NowPlaying {
        available: true,
        title: p.Title()?.to_string_lossy(),
        artist: p.Artist()?.to_string_lossy(),
        playing,
        progress: progress(&s, playing),
    })
}

pub fn start() -> Arc<Mutex<NowPlaying>> {
    let state = Arc::new(Mutex::new(NowPlaying::default()));
    let st = state.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let mgr = loop {
            match Manager::RequestAsync().and_then(|r| r.get()) {
                Ok(m) => break m,
                Err(e) => {
                    log!("media controls unavailable: {e}");
                    std::thread::sleep(Duration::from_secs(10));
                }
            }
        };
        loop {
            let np = poll(&mgr).unwrap_or(NowPlaying { available: true, ..Default::default() });
            *st.lock().unwrap() = np;
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_runs_only_while_playing_and_stops_at_the_end() {
        let at = Instant::now() - Duration::from_secs(10);
        let mut np = NowPlaying { playing: true, progress: Some(Progress { pos: 50.0, len: 200.0, at }), ..Default::default() };
        assert!((np.position().unwrap().0 - 60.0).abs() < 0.5);
        np.playing = false;
        assert_eq!(np.position().unwrap().0, 50.0);
        np.playing = true;
        np.progress.as_mut().unwrap().len = 55.0;
        assert_eq!(np.position().unwrap(), (55.0, 55.0));
    }
}
