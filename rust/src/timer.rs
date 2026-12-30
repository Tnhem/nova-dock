//! Countdown timer.

use std::time::{Duration, Instant};

const RING: Duration = Duration::from_secs(15);

#[derive(Clone, Default)]
pub struct Timer {
    total: Duration,
    left: Duration, // when `since` was set
    since: Option<Instant>,
    done: Option<Instant>,
}

impl Timer {
    pub fn start(&mut self, minutes: u32, now: Instant) {
        let total = Duration::from_secs(minutes as u64 * 60);
        *self = Timer { total, left: total, since: Some(now), done: None };
    }

    pub fn reset(&mut self) {
        *self = Timer::default();
    }

    /// Start, pause, continue, or dismiss the alarm.
    pub fn toggle(&mut self, minutes: u32, now: Instant) {
        if self.done.is_some() {
            self.reset();
        } else if self.since.is_some() {
            self.left = self.remaining(now);
            self.since = None;
        } else if self.active() {
            self.since = Some(now);
        } else {
            self.start(minutes, now);
        }
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.left.saturating_sub(self.since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s)))
    }

    /// Started and not finished; it may be paused.
    pub fn active(&self) -> bool {
        self.total > Duration::ZERO && self.done.is_none()
    }

    pub fn running(&self) -> bool {
        self.since.is_some()
    }

    pub fn fraction(&self, now: Instant) -> f32 {
        if self.total.is_zero() { 0.0 } else { self.remaining(now).as_secs_f32() / self.total.as_secs_f32() }
    }

    /// True while "Time's up" should show. Call every frame.
    pub fn ringing(&mut self, now: Instant) -> bool {
        if self.running() && self.remaining(now).is_zero() {
            self.since = None;
            self.left = Duration::ZERO;
            self.done = Some(now);
        }
        if self.done.is_some_and(|d| now.saturating_duration_since(d) >= RING) {
            self.reset();
        }
        self.done.is_some()
    }
}

/// 1:05, 25:00 or 1:30:00. Rounded up, so a fresh 25 minute timer reads 25:00.
pub fn format(d: Duration) -> String {
    let s = d.as_millis().div_ceil(1000);
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_pauses_and_rings() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let mut t = Timer::default();
        assert!(!t.active());
        t.toggle(1, t0);
        assert_eq!(format(t.remaining(at(10))), "0:50");
        t.toggle(1, at(10)); // pause
        assert_eq!(format(t.remaining(at(500))), "0:50");
        assert!(!t.ringing(at(500)) && t.active() && !t.running());
        t.toggle(1, at(500)); // continue
        assert!(!t.ringing(at(549)));
        assert!(t.ringing(at(550)));
        assert!(!t.active());
        assert!(!t.ringing(at(550) + RING), "stops by itself");
        assert_eq!(t.fraction(at(600)), 0.0);
    }

    #[test]
    fn formats() {
        assert_eq!(format(Duration::from_millis(1_499_100)), "25:00");
        assert_eq!(format(Duration::from_secs(5400)), "1:30:00");
    }
}
