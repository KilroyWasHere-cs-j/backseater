//! State shared between the monitor thread (which watches DCS and speaks) and the window.

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use crate::ai::lines::{self, Lines};
use crate::dcs::telemetry::Telemetry;

/// How many callouts the log remembers.
pub const LOG_LIMIT: usize = 200;

pub struct LogEntry {
    pub at: Instant,
    pub id: String,
    pub text: String,
    pub urgent: bool,
    /// Shown in the log but not spoken, because the backseater was muted.
    pub muted: bool,
}

/// What the voice-question feature is doing, shown in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VoiceState {
    #[default]
    Idle,
    /// Reading the manuals for the current aircraft.
    Indexing,
    Listening,
    /// Waiting for the user to press the key or button to bind.
    Binding,
    Transcribing,
    Thinking,
}

#[derive(Default)]
pub struct Status {
    /// The push-to-talk key or joystick button.
    pub ptt: crate::dcs::ptt::Binding,
    pub voice: VoiceState,
    /// The aircraft folder (`f16`, `c130j`) whose settings and callouts are loaded, if known.
    pub profile: Option<String>,
    /// The manual module picked in the selector; `None` follows the aircraft DCS reports.
    pub module_choice: Option<String>,
    /// The module whose manual is in use now (the choice, or what DCS reported).
    pub module_active: Option<String>,
    /// Latest voice-question message (readiness or a problem), shown in the window.
    pub voice_note: Option<String>,
    /// Telemetry has arrived from DCS recently.
    pub connected: bool,
    /// The latest telemetry snapshot (default values until the first packet).
    pub telemetry: Telemetry,
    pub log: VecDeque<LogEntry>,
    /// Something went wrong starting up, shown in the window.
    pub error: Option<String>,
}

pub struct Shared {
    pub lines: Mutex<Lines>,
    pub status: Mutex<Status>,
    /// When set, callouts are logged but not spoken.
    pub muted: AtomicBool,
    /// The window asked to choose a new push-to-talk binding.
    pub bind_requested: AtomicBool,
    /// The window asked to forget the current question thread.
    pub reset_conversation: AtomicBool,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            lines: Mutex::new(Lines::load(&lines::default_path())),
            status: Mutex::new(Status {
                ptt: crate::dcs::ptt::load(),
                module_choice: crate::ai::modules::load_choice(),
                ..Default::default()
            }),
            reset_conversation: AtomicBool::new(false),
            bind_requested: AtomicBool::new(false),
            muted: AtomicBool::new(false),
        }
    }

    /// An aircraft was recognised (or lost): load its settings and callouts from its files.
    /// With no files of its own, an aircraft uses the shared settings and the default callouts.
    pub fn activate_aircraft(&self, aircraft: crate::dcs::aircraft::AircraftType) {
        let dir = aircraft.docs_dir();
        crate::utils::config::activate(dir);
        let path = dir.map_or_else(lines::default_path, lines::path_for);
        let loaded = if path.exists() { Lines::load_strict(&path) } else { Ok(Lines::defaults()) };
        let loaded = loaded.unwrap_or_else(|e| {
            eprintln!("could not load callouts: {e}");
            Lines::defaults()
        });
        self.lines().replace_with(loaded);
        self.status().profile = dir.map(str::to_owned);
        println!("[profile] {}", aircraft.display_name());
    }

    pub fn set_voice(&self, state: VoiceState) {
        self.status().voice = state;
    }

    pub fn lines(&self) -> MutexGuard<'_, Lines> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn push_log(&self, entry: LogEntry) {
        let mut s = self.status();
        s.log.push_back(entry);
        while s.log.len() > LOG_LIMIT {
            s.log.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize) -> LogEntry {
        LogEntry { at: Instant::now(), id: "x".into(), text: n.to_string(), urgent: false, muted: false }
    }

    #[test]
    fn log_keeps_only_the_most_recent_entries() {
        let shared = Shared::new();
        for n in 0..LOG_LIMIT + 25 {
            shared.push_log(entry(n));
        }
        let s = shared.status();
        assert_eq!(s.log.len(), LOG_LIMIT);
        assert_eq!(s.log.front().unwrap().text, "25");
        assert_eq!(s.log.back().unwrap().text, (LOG_LIMIT + 24).to_string());
    }
}
