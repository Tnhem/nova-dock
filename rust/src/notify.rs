//! Windows notifications (Discord, mail, ...), read only while the setting is on.

use crate::log;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus as Access};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};

#[derive(Clone)]
pub struct Note {
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Default)]
struct State {
    latest: Option<(Note, Instant)>,
    problem: Option<String>,
}

pub struct Watcher {
    on: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
}

fn read(n: &UserNotification) -> windows::core::Result<Note> {
    let app = n.AppInfo().and_then(|a| a.DisplayInfo()).and_then(|d| d.DisplayName()).unwrap_or_default();
    let binding = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let mut lines = binding.GetTextElements()?.into_iter().filter_map(|t| Some(t.Text().ok()?.to_string_lossy()));
    let title = lines.next().unwrap_or_default();
    Ok(Note { app: app.to_string_lossy(), title, body: lines.collect::<Vec<_>>().join(" ") })
}

fn listen(on: &AtomicBool, state: &Mutex<State>) -> anyhow::Result<()> {
    let listener = UserNotificationListener::Current()?;
    if listener.GetAccessStatus()? != Access::Allowed && listener.RequestAccessAsync()?.get()? != Access::Allowed {
        anyhow::bail!("Windows blocks it: allow notification access in Settings > Privacy & security > Notifications");
    }
    state.lock().unwrap().problem = None;
    let mut seen: Option<HashSet<u32>> = None; // what is already in the notification centre isn't new
    while on.load(Ordering::Relaxed) {
        let list: Vec<UserNotification> = listener.GetNotificationsAsync(NotificationKinds::Toast)?.get()?.into_iter().collect();
        let ids: HashSet<u32> = list.iter().filter_map(|n| n.Id().ok()).collect();
        if let Some(old) = &seen {
            for n in list.iter().filter(|n| n.Id().is_ok_and(|i| !old.contains(&i))) {
                if let Ok(note) = read(n) {
                    state.lock().unwrap().latest = Some((note, Instant::now()));
                }
            }
        }
        seen = Some(ids);
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

impl Watcher {
    pub fn start() -> Watcher {
        let w = Watcher { on: Arc::new(AtomicBool::new(false)), state: Arc::new(Mutex::new(State::default())) };
        let (on, state) = (w.on.clone(), w.state.clone());
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            while Arc::strong_count(&on) > 1 {
                if on.load(Ordering::Relaxed) {
                    if let Err(e) = listen(&on, &state) {
                        log!("notifications: {e}");
                        state.lock().unwrap().problem = Some(format!("Notifications: {e}"));
                        std::thread::sleep(Duration::from_secs(10));
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        w
    }

    pub fn enable(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            *self.state.lock().unwrap() = State::default();
        }
    }

    /// The newest notification, for `secs` after it arrived.
    pub fn current(&self, secs: u32) -> Option<Note> {
        let s = self.state.lock().unwrap();
        s.latest.as_ref().filter(|(_, t)| t.elapsed() < Duration::from_secs(secs as u64)).map(|(n, _)| n.clone())
    }

    pub fn problem(&self) -> Option<String> {
        self.state.lock().unwrap().problem.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a desktop session: `cargo test -- --ignored --nocapture`. Prints counts only, no contents.
    #[test]
    #[ignore]
    fn access_from_this_pc() {
        let l = UserNotificationListener::Current().unwrap();
        println!("access: {:?}", l.GetAccessStatus());
        let list = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|r| r.get());
        match list {
            Ok(l) => {
                let all: Vec<_> = l.into_iter().collect();
                println!("{} notifications, {} readable", all.len(), all.iter().filter(|n| read(n).is_ok()).count());
            }
            Err(e) => println!("error: {e}"),
        }
    }
}
