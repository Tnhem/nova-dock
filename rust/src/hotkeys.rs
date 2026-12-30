//! Global hotkeys from config.json, e.g. "Ctrl+Alt+Right".

use crate::config::Hotkeys;
use crate::log;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Registration id -> what the key does.
pub const ACTIONS: &[(i32, &str)] = &[
    (1, "Next page"),
    (2, "Previous page"),
    (3, "SteelSeries screen on/off"),
    (4, "Next visualizer style"),
    (5, "Start / pause timer"),
];

pub fn combo(h: &Hotkeys, id: i32) -> &str {
    match id {
        1 => &h.next_page,
        2 => &h.prev_page,
        3 => &h.toggle_screen,
        4 => &h.next_style,
        _ => &h.timer,
    }
}

pub fn with(h: &Hotkeys, id: i32, combo: &str) -> Hotkeys {
    let mut h = h.clone();
    *match id {
        1 => &mut h.next_page,
        2 => &mut h.prev_page,
        3 => &mut h.toggle_screen,
        4 => &mut h.next_style,
        _ => &mut h.timer,
    } = combo.to_string();
    h
}

fn key(name: &str) -> Option<u16> {
    let n = name.to_lowercase();
    let vk = match n.as_str() {
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "space" => VK_SPACE,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "insert" => VK_INSERT,
        "delete" => VK_DELETE,
        _ => {
            if let Some(f) = n.strip_prefix('f').and_then(|d| d.parse::<u16>().ok()) {
                return (1..=24).contains(&f).then(|| VK_F1.0 + f - 1);
            }
            let mut c = n.chars();
            return match (c.next(), c.next()) {
                (Some(ch), None) if ch.is_ascii_alphanumeric() => Some(ch.to_ascii_uppercase() as u16),
                _ => None,
            };
        }
    };
    Some(vk.0)
}

/// Modifiers + virtual key. A plain key without a modifier is refused, except F1-F24: it would stop
/// that key from working in every other program.
pub fn parse(combo: &str) -> Result<(HOT_KEY_MODIFIERS, u16), String> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk = None;
    for part in combo.split('+').map(str::trim) {
        match part.to_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" => mods |= MOD_WIN,
            _ if vk.is_none() => vk = Some(key(part).ok_or(format!("unknown key \"{part}\" in \"{combo}\""))?),
            _ => return Err(format!("\"{combo}\" has more than one key")),
        }
    }
    let vk = vk.ok_or(format!("\"{combo}\" has no key"))?;
    let function_key = (VK_F1.0..=VK_F24.0).contains(&vk);
    if (mods.0 & !MOD_SHIFT.0) == 0 && !function_key {
        return Err(format!("\"{combo}\" needs Ctrl, Alt or Win"));
    }
    Ok((mods, vk))
}

/// (Re)register every hotkey on the calling thread, which must run a message loop.
/// Returns what went wrong, for the settings window.
pub fn register(h: &Hotkeys) -> Vec<String> {
    let mut problems = vec![];
    for &(id, _) in ACTIONS {
        let _ = unsafe { UnregisterHotKey(None, id) };
    }
    for &(id, what) in ACTIONS {
        let c = combo(h, id).trim();
        if c.is_empty() {
            continue;
        }
        match parse(c) {
            Ok((mods, vk)) => {
                if unsafe { RegisterHotKey(None, id, mods | MOD_NOREPEAT, vk as u32) }.is_err() {
                    problems.push(format!("{c} ({what}) is already used by another program"));
                }
            }
            Err(e) => problems.push(e),
        }
    }
    for p in &problems {
        log!("hotkey: {p}");
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combinations() {
        assert_eq!(parse("Ctrl+Alt+Right"), Ok((MOD_CONTROL | MOD_ALT, VK_RIGHT.0)));
        assert_eq!(parse("ctrl + shift + p"), Ok((MOD_CONTROL | MOD_SHIFT, b'P' as u16)));
        assert_eq!(parse("F13"), Ok((HOT_KEY_MODIFIERS(0), VK_F13.0)));
    }

    #[test]
    fn refuses_bad_combinations() {
        for bad in ["", "P", "Shift+P", "Ctrl+Alt", "Ctrl+Banana", "Ctrl+A+B"] {
            assert!(parse(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn defaults_are_valid_and_editable() {
        let h = Hotkeys::default();
        for &(id, _) in ACTIONS.iter().filter(|a| !combo(&h, a.0).is_empty()) {
            assert!(parse(combo(&h, id)).is_ok());
        }
        assert_eq!(combo(&with(&h, 5, "Ctrl+Alt+T"), 5), "Ctrl+Alt+T");
    }
}
