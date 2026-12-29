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

    loop {
        if tele.is_fresh(Duration::from_secs(2)) {
            check_systems(&tele.get(), &speaker, &mut lines, &mut checks);
        } else {
            println!("waiting for DCS...");
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// Run every check against the latest telemetry. Each callout gets a random line,
/// which is printed to the console and spoken.
pub fn check_systems(
    t: &Telemetry,
    speaker: &Speaker,
    lines: &mut Lines,
    checks: &mut [Box<dyn Check>],
) {
    let now = Instant::now();
    for call in checks.iter_mut().flat_map(|c| c.update(t, now)) {
        let line = lines.pick(call.id);
        println!("[backseater] {line}");
        if call.urgent {
            speaker.say_now(&line);
        } else {
            speaker.say(&line);
        }
    }
}
