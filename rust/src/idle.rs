//! When the dock screen should sleep: PC idle or locked, or headset off.

use crate::config::Config;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// Seconds since the last key press or mouse movement.
pub fn idle_seconds() -> u32 {
    let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut li).as_bool() {
            return 0;
        }
        GetTickCount().wrapping_sub(li.dwTime) / 1000
    }
}

pub fn locked() -> bool {
    unsafe {
        let (mut buf, mut len) = (windows::core::PWSTR::null(), 0u32);
        if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut buf, &mut len).is_err() {
            return false;
        }
        let info = buf.0 as *const WTSINFOEXW;
        let locked = len as usize >= std::mem::size_of::<WTSINFOEXW>()
            && (*info).Level == 1
            && (*info).Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
        WTSFreeMemory(buf.0 as *mut _);
        locked
    }
}

pub struct Now {
    pub idle: u32,
    pub locked: bool,
    pub headset_off: bool,
    pub busy: bool, // sound is playing or a timer is running
}

pub fn should_sleep(cfg: &Config, now: &Now) -> bool {
    (cfg.sleep_on_lock && now.locked)
        || (cfg.sleep_headset_off && now.headset_off)
        || (cfg.sleep_minutes > 0 && now.idle >= cfg.sleep_minutes * 60 && !now.busy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeps_when_it_should() {
        let cfg = Config { sleep_minutes: 10, sleep_on_lock: true, sleep_headset_off: false, ..Default::default() };
        let now = |idle, locked, headset_off, busy| Now { idle, locked, headset_off, busy };
        assert!(!should_sleep(&cfg, &now(599, false, false, false)));
        assert!(should_sleep(&cfg, &now(600, false, false, false)));
        assert!(!should_sleep(&cfg, &now(600, false, false, true)), "music or a timer keeps it on");
        assert!(should_sleep(&cfg, &now(0, true, false, true)), "locked wins over music");
        assert!(!should_sleep(&cfg, &now(0, false, true, false)), "headset off is opt-in");
        let never = Config { sleep_minutes: 0, sleep_on_lock: false, ..cfg.clone() };
        assert!(!should_sleep(&never, &now(99999, true, false, false)));
        let headset = Config { sleep_headset_off: true, ..cfg };
        assert!(should_sleep(&headset, &now(0, false, true, false)));
    }

    #[test]
    fn reads_this_session() {
        idle_seconds();
        locked();
    }
}
