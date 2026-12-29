use std::thread;
use std::time::{Duration, Instant};

use crate::dcs::telemetry::{self, Telemetry};

pub fn monitor() -> std::io::Result<()> {
    let watcher = telemetry::TelemetryWatcher::start(telemetry::DEFAULT_ADDR)?;
    let tele = watcher.handle();
    let mut motion = MotionDetector::new();

    loop {
        if tele.is_fresh(Duration::from_secs(2)) {
            let t = tele.get(); // copy of the latest data
            check_systems(t, &mut motion);
        } else {
            println!("waiting for DCS...");
        }
        thread::sleep(Duration::from_millis(500));
    }
}

pub fn check_systems(t: Telemetry, motion: &mut MotionDetector) {
    // Looks at telemetry and reacts as needed
    if motion.update(&t) {
        println!("Jet has started moving forward from a standstill");
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Motion {
    Stationary,
    Moving,
}

/// Detects a confirmed standstill -> moving-forward transition.
/// Uses ground speed (not airspeed), hysteresis and a 1 s hold to ignore jitter.
pub struct MotionDetector {
    state: Motion,
    since: Instant,
}

impl MotionDetector {
    pub fn new() -> Self {
        Self { state: Motion::Stationary, since: Instant::now() }
    }

    /// Returns true on the tick where Stationary -> Moving forward is confirmed.
    pub fn update(&mut self, t: &Telemetry) -> bool {
        let on_ground = t.alt_agl_m < 5.0; // tune for the F-16's gear height
        let want = match self.state {
            Motion::Stationary if on_ground && t.fwd_ms > 2.0 => Motion::Moving,
            Motion::Moving if t.gs_ms < 0.5 => Motion::Stationary,
            s => s,
        };
        if want == self.state {
            self.since = Instant::now();
            return false;
        }
        // The candidate change must persist for 1 s.
        if self.since.elapsed() >= Duration::from_secs(1) {
            self.state = want;
            self.since = Instant::now();
            return want == Motion::Moving;
        }
        false
    }
}
