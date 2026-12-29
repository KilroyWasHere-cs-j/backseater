use std::thread;
use std::time::{Duration, Instant};

use crate::ai::lines::{self, Lines};
use crate::ai::tts::{Speaker, TtsConfig};
use crate::dcs::chatter::Chatter;
use crate::dcs::checks::{Check, default_checks};
use crate::dcs::telemetry::{self, Telemetry};

pub fn monitor() -> std::io::Result<()> {
    let watcher = telemetry::TelemetryWatcher::start(telemetry::DEFAULT_ADDR)?;
    let tele = watcher.handle();
    let mut checks = default_checks();
    let mut chatter = Chatter::new();
    let mut lines = Lines::load(&lines::default_path());
    let speaker = Speaker::new(TtsConfig::default()).unwrap();
    let mut last_lamps = String::new();
    let mut last_armament = String::new();

    loop {
        if tele.is_fresh(Duration::from_secs(2)) {
            let t = tele.get();
            // Show what the warning lamps are doing whenever they change.
            let lamps = t.lamp_status();
            if lamps != last_lamps {
                println!("[lamps] {lamps}");
                last_lamps = lamps;
            }
            // Same for ordnance, countermeasures and the RWR.
            let armament = t.armament_status();
            if armament != last_armament {
                println!("[armament] {armament}");
                last_armament = armament;
            }
            let spoke = check_systems(&t, &speaker, &mut lines, &mut checks);
            // Now and then, when it is calm, say something unprompted.
            if let Some(call) = chatter.update(&t, Instant::now(), spoke) {
                say(call.id, false, &speaker, &mut lines);
            }
        } else {
            println!("waiting for DCS...");
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// Run every check against the latest telemetry. Each callout that is switched on in
/// `lines.json` gets a random line, which is printed to the console and spoken.
/// Returns whether anything was said.
pub fn check_systems(
    t: &Telemetry,
    speaker: &Speaker,
    lines: &mut Lines,
    checks: &mut [Box<dyn Check>],
) -> bool {
    let now = Instant::now();
    let mut spoke = false;
    for call in checks.iter_mut().flat_map(|c| c.update(t, now)) {
        spoke |= say(call.id, call.urgent, speaker, lines);
    }
    spoke
}

/// Print and speak a random line for `id`, unless it is switched off in `lines.json`.
fn say(id: &str, urgent: bool, speaker: &Speaker, lines: &mut Lines) -> bool {
    if !lines.is_enabled(id) {
        return false;
    }
    let line = lines.pick(id);
    println!("[backseater] {line}");
    if urgent {
        speaker.say_now(&line);
    } else {
        speaker.say(&line);
    }
    true
}
