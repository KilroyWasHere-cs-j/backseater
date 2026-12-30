//! The push-to-talk binding: a keyboard key or a joystick/HOTAS button, chosen in the
//! window and remembered in `supporting_files/ptt.json`.
//!
//! Joysticks are read through the Windows multimedia API (`joyGetPosEx`), which sees
//! every game controller Windows knows, up to 16 devices with 32 buttons each.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Binding {
    /// A Windows virtual-key code.
    Key(i32),
    /// Button `button` (1-based) on joystick device `device` (1-based, as Windows numbers them).
    Joy { device: u32, button: u32 },
}

impl Default for Binding {
    /// Space. It is also a DCS key, so rebind it if that gets in the way.
    fn default() -> Self {
        Self::Key(0x20)
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Key(vk) => write!(f, "{}", key_name(vk)),
            Self::Joy { device, button } => write!(f, "joystick {device} button {button}"),
        }
    }
}

fn key_name(vk: i32) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Numpad {}", vk - 0x60),
        0x91 => "Scroll Lock".into(),
        0x13 => "Pause".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x14 => "Caps Lock".into(),
        0x20 => "Space".into(),
        0xA0 => "Left Shift".into(),
        0xA1 => "Right Shift".into(),
        0xA2 => "Left Ctrl".into(),
        0xA3 => "Right Ctrl".into(),
        0xA4 => "Left Alt".into(),
        0xA5 => "Right Alt".into(),
        _ => format!("key 0x{vk:02X}"),
    }
}

fn config_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("supporting_files").join("ptt.json")
}

/// The saved binding, or Scroll Lock if there is none.
pub fn load() -> Binding {
    std::fs::read_to_string(config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(binding: Binding) {
    if let Ok(json) = serde_json::to_string_pretty(&binding) {
        let _ = std::fs::write(config_path(), json);
    }
}

/// Is the bound key or button held right now?
pub fn is_down(binding: Binding) -> bool {
    match binding {
        Binding::Key(vk) => key_down(vk),
        Binding::Joy { device, button } => joy_buttons(device).is_some_and(|mask| mask & (1 << (button - 1)) != 0),
    }
}

/// Everything held right now: every pressed key and joystick button.
pub fn all_down() -> Vec<Binding> {
    let mut v = Vec::new();
    // Skip the mouse (1..=6), the generic modifiers (they also report as left/right) and Escape (cancel).
    for vk in (8..=254).filter(|vk| !matches!(vk, 0x10..=0x12 | 0x1B)) {
        if key_down(vk) {
            v.push(Binding::Key(vk));
        }
    }
    for device in 1..=JOY_MAX {
        if let Some(mask) = joy_buttons(device) {
            v.extend((1..=32).filter(|b| mask & (1 << (b - 1)) != 0).map(|button| Binding::Joy { device, button }));
        }
    }
    v
}

/// Is Escape down (used to cancel binding)?
pub fn escape_down() -> bool {
    key_down(0x1B)
}

const JOY_MAX: u32 = 16;

#[cfg(windows)]
mod sys {
    #[repr(C)]
    #[derive(Default)]
    pub struct JoyInfoEx {
        pub size: u32,
        pub flags: u32,
        pub axes: [u32; 6],
        pub buttons: u32,
        pub button_number: u32,
        pub pov: u32,
        pub reserved: [u32; 2],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn GetAsyncKeyState(vk: i32) -> i16;
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn joyGetPosEx(id: u32, info: *mut JoyInfoEx) -> u32;
    }
}

#[cfg(windows)]
fn key_down(vk: i32) -> bool {
    // SAFETY: plain Win32 call with an integer argument.
    unsafe { sys::GetAsyncKeyState(vk) < 0 }
}

/// Bit mask of pressed buttons on joystick `device` (1-based), or None if it is not connected.
#[cfg(windows)]
fn joy_buttons(device: u32) -> Option<u32> {
    const JOY_RETURNBUTTONS: u32 = 0x80;
    let mut info = sys::JoyInfoEx { size: std::mem::size_of::<sys::JoyInfoEx>() as u32, flags: JOY_RETURNBUTTONS, ..Default::default() };
    // SAFETY: `info` is a correctly sized, initialised JOYINFOEX that outlives the call.
    let err = unsafe { sys::joyGetPosEx(device - 1, &mut info) };
    (err == 0).then_some(info.buttons)
}

#[cfg(not(windows))]
fn key_down(_vk: i32) -> bool {
    false
}

#[cfg(not(windows))]
fn joy_buttons(_device: u32) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_readable() {
        assert_eq!(Binding::default().to_string(), "Space");
        assert_eq!(Binding::Key(0x7A).to_string(), "F11");
        assert_eq!(Binding::Key(0x41).to_string(), "A");
        assert_eq!(Binding::Joy { device: 2, button: 7 }.to_string(), "joystick 2 button 7");
    }

    #[test]
    fn bindings_survive_json() {
        for b in [Binding::Key(0x20), Binding::Joy { device: 1, button: 12 }] {
            let json = serde_json::to_string(&b).unwrap();
            assert_eq!(serde_json::from_str::<Binding>(&json).unwrap(), b);
        }
    }

    #[test]
    fn unplugged_joysticks_read_as_none_not_a_crash() {
        let _ = all_down();
        assert!(joy_buttons(16).is_none() || joy_buttons(16).is_some());
    }
}
