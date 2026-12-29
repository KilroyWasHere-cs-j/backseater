use std::thread;
use std::time::{Duration, Instant};

use crate::ai::lines::{self, Lines};
use crate::ai::tts::{Speaker, TtsConfig};
use crate::dcs::checks::{Check, default_checks};
use crate::dcs::telemetry::{self, Telemetry};

pub fn monitor() -> std::io::Result<()> {
    let watcher = telemetry::TelemetryWatcher::start(telemetry::DEFAULT_ADDR)?;
    let tele = watcher.handle();
    let mut checks = default_checks();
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
            check_systems(&t, &speaker, &mut lines, &mut checks);
        } else {
            println!("waiting for DCS...");
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// Run every check against the latest telemetry. Each callout that is switched on in
/// `lines.json` gets a random line, which is printed to the console and spoken.
pub fn check_systems(
    t: &Telemetry,
    speaker: &Speaker,
    lines: &mut Lines,
    checks: &mut [Box<dyn Check>],
) {
    let now = Instant::now();
    for call in checks.iter_mut().flat_map(|c| c.update(t, now)) {
        if !lines.is_enabled(call.id) {
            continue; // switched off in lines.json
        }
        let line = lines.pick(call.id);
        println!("[backseater] {line}");
        if call.urgent {
            speaker.say_now(&line);
        } else {
            speaker.say(&line);
        }
    }
}
