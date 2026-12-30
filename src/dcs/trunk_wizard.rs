use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use crate::ai::tts::{Speaker, TtsConfig};
use crate::dcs::aircraft::AircraftType;
use crate::dcs::assistant;
use crate::dcs::bios::Bios;
use crate::dcs::chatter::Chatter;
use crate::dcs::checks::{Check, default_checks};
use crate::dcs::shared::{LogEntry, Shared};
use crate::dcs::telemetry::{self, Telemetry};

/// Watch DCS and speak callouts, forever. Meant to run on its own thread: the window
/// reads what it publishes through `shared`.
pub fn monitor(shared: Arc<Shared>) -> std::io::Result<()> {
    let watcher = telemetry::TelemetryWatcher::start(telemetry::DEFAULT_ADDR)?;
    let tele = watcher.handle();
    let mut bios = Bios::connect(AircraftType::Unknown)?;
    let mut checks = default_checks();
    let mut chatter = Chatter::new();
    let speaker = match Speaker::new(TtsConfig::default()) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            shared.status().error = Some(format!("text-to-speech failed to start: {e}"));
            return Err(std::io::Error::other(e.to_string()));
        }
    };
    // Voice questions about the manual run on their own thread so slow answers never delay callouts.
    {
        let (shared, speaker) = (Arc::clone(&shared), Arc::clone(&speaker));
        thread::spawn(move || assistant::run(shared, speaker));
    }
    let mut current_aircraft: Option<AircraftType> = None;
    let mut last_lamps = String::new();
    let mut last_armament = String::new();

    loop {
        if tele.is_fresh(crate::utils::config::secs(crate::utils::config::get().app.telemetry_fresh_s)) {
            let t = tele.get();
            let aircraft = AircraftType::from_dcs_name(t.aircraft.as_deref().unwrap_or(""));
            bios.set_aircraft_type(aircraft);
            // Load this aircraft's settings and callouts the moment it is recognised.
            if current_aircraft != Some(aircraft) {
                current_aircraft = Some(aircraft);
                shared.activate_aircraft(aircraft);
            }
            {
                let mut s = shared.status();
                s.connected = true;
                s.telemetry = t.clone();
            }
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
            let spoke = check_systems(&t, &speaker, &shared, &mut checks);
            // Now and then, when it is calm, say something unprompted.
            if let Some(call) = chatter.update(&t, Instant::now(), spoke) {
                say(call.id, false, call.text.as_deref(), &speaker, &shared);
            }
        } else {
            let mut s = shared.status();
            if s.connected {
                println!("waiting for DCS...");
            }
            s.connected = false;
        }
        thread::sleep(Duration::from_millis(u64::from(crate::utils::config::get().app.poll_ms.max(20))));
    }
}

/// Run every check against the latest telemetry. Each callout that is switched on
/// gets a random line, which is printed to the console, logged and spoken.
/// Returns whether anything was said.
pub fn check_systems(
    t: &Telemetry,
    speaker: &Speaker,
    shared: &Shared,
    checks: &mut [Box<dyn Check>],
) -> bool {
    let now = Instant::now();
    let mut spoke = false;
    for call in checks.iter_mut().flat_map(|c| c.update(t, now)) {
        spoke |= say(call.id, call.urgent, call.text.as_deref(), speaker, shared);
    }
    spoke
}

/// Print, log and speak `text` (or a random line for `id`), unless the callout is switched off.
/// While muted the line is still printed and logged, just not spoken.
fn say(id: &str, urgent: bool, text: Option<&str>, speaker: &Speaker, shared: &Shared) -> bool {
    let line = {
        let mut lines = shared.lines();
        if !lines.is_enabled(id) {
            return false;
        }
        text.map_or_else(|| lines.pick(id), str::to_owned)
    };
    let muted = shared.muted.load(Ordering::Relaxed);
    println!("[backseater] {line}{}", if muted { " (muted)" } else { "" });
    shared.push_log(LogEntry {
        at: Instant::now(),
        id: id.to_owned(),
        text: line.clone(),
        urgent,
        muted,
    });
    if !muted {
        if urgent {
            speaker.say_now(&line);
        } else {
            speaker.say(&line);
        }
    }
    !muted
}
