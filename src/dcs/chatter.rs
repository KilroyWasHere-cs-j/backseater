//! Occasional unprompted comments from the backseater.
//!
//! Every few minutes, when nothing is going on, the backseater says something just to
//! be company. It never talks while things are busy: only when cruising calmly in the
//! air, or sitting on the ramp with the engine running. The wait is random, restarts
//! whenever things get busy, and a comment is held back until it has been quiet for a
//! while, so it cannot pile on top of a real callout.
//!
//! The comments themselves are the `chatter_air` and `chatter_ground` entries in
//! `lines.json`, so they can be edited or switched off there.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::dcs::checks::{Callout, agl_ft};
use crate::dcs::telemetry::Telemetry;

/// Random wait between comments while cruising.
const AIR_WAIT: (Duration, Duration) = (Duration::from_secs(180), Duration::from_secs(480));
/// Random wait between comments while parked with the engine running.
const GROUND_WAIT: (Duration, Duration) = (Duration::from_secs(120), Duration::from_secs(300));
/// A comment waits until this long has passed since anything was last said.
const QUIET_AFTER: Duration = Duration::from_secs(30);

/// Cruising: well above the ground, wings roughly level, light on the controls.
const CALM_MIN_AGL_FT: f64 = 1500.0;
const CALM_MAX_BANK_DEG: f64 = 45.0;
const CALM_MAX_G: f64 = 2.5;
/// A lamp above this value is lit (same threshold as the lamp check).
const LAMP_LIT: f64 = 0.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Air,
    Ground,
}

impl Phase {
    fn wait(self) -> (Duration, Duration) {
        match self {
            Phase::Air => AIR_WAIT,
            Phase::Ground => GROUND_WAIT,
        }
    }

    fn callout(self) -> Callout {
        Callout::normal(match self {
            Phase::Air => "chatter_air",
            Phase::Ground => "chatter_ground",
        })
    }
}

/// Calm enough to chat in the air? No lamps lit, no radar threat, gear up, level, high.
fn calm_in_air(t: &Telemetry) -> bool {
    let rwr = t.rwr.unwrap_or_default();
    let lamp_lit = t.lamps.as_ref().is_some_and(|l| l.values().any(|&v| v > LAMP_LIT));
    agl_ft(t) > CALM_MIN_AGL_FT
        && t.gear < 0.1
        && t.bank_deg.abs() < CALM_MAX_BANK_DEG
        && t.g < CALM_MAX_G
        && rwr.lock <= 0.0
        && rwr.missile <= 0.0
        && !lamp_lit
}

/// Parked with the engine running.
fn parked_with_engine(t: &Telemetry) -> bool {
    agl_ft(t) < 5.0 && t.gs_ms < 1.0 && t.rpm_left > 50.0
}

fn phase(t: &Telemetry) -> Option<Phase> {
    if calm_in_air(t) {
        Some(Phase::Air)
    } else if parked_with_engine(t) {
        Some(Phase::Ground)
    } else {
        None
    }
}

pub struct Chatter {
    rng: u64,
    /// The phase we are waiting in, and when the next comment is due.
    due: Option<(Phase, Instant)>,
    /// When anything (a callout or a comment) was last said.
    last_activity: Option<Instant>,
}

impl Chatter {
    pub fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x2545_F491_4F6C_DD1D, |d| d.as_nanos() as u64);
        Self::with_seed(seed)
    }

    pub fn with_seed(seed: u64) -> Self {
        Self { rng: seed | 1, due: None, last_activity: None }
    }

    fn next_random(&mut self) -> u64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn random_wait(&mut self, (min, max): (Duration, Duration)) -> Duration {
        let span = (max - min).as_secs() + 1;
        min + Duration::from_secs(self.next_random() % span)
    }

    /// Call once per tick. `spoke` says whether any callout was spoken this tick.
    /// Returns a comment to make now, if it is time and things are quiet.
    pub fn update(&mut self, t: &Telemetry, now: Instant, spoke: bool) -> Option<Callout> {
        if spoke {
            self.last_activity = Some(now);
        }
        let Some(phase) = phase(t) else {
            self.due = None; // busy: the wait starts over once things calm down
            return None;
        };

        let due_at = match self.due {
            Some((p, at)) if p == phase => at,
            _ => {
                let at = now + self.random_wait(phase.wait());
                self.due = Some((phase, at));
                return None;
            }
        };
        let hushed = self.last_activity.is_some_and(|a| now.duration_since(a) < QUIET_AFTER);
        if now < due_at || hushed {
            return None;
        }
        self.due = None; // schedule the next one on the following tick
        self.last_activity = Some(now);
        Some(phase.callout())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dcs::telemetry::Rwr;
    use std::collections::HashMap;

    const M_TO_FT: f64 = 3.28084;

    fn cruising() -> Telemetry {
        Telemetry { alt_agl_m: 8000.0 / M_TO_FT, g: 1.0, rpm_left: 85.0, ..Default::default() }
    }

    fn parked() -> Telemetry {
        Telemetry { alt_agl_m: 0.0, gs_ms: 0.0, rpm_left: 70.0, ..Default::default() }
    }

    /// Run once a second for `secs`, returning (second, callout id) for every comment.
    fn run(c: &mut Chatter, t: &Telemetry, start: Instant, from: u64, to: u64) -> Vec<(u64, &'static str)> {
        (from..to)
            .filter_map(|s| c.update(t, start + Duration::from_secs(s), false).map(|call| (s, call.id)))
            .collect()
    }

    #[test]
    fn comments_in_the_air_only_after_the_minimum_wait_and_by_the_maximum() {
        for seed in 1..=20 {
            let mut c = Chatter::with_seed(seed);
            let start = Instant::now();
            let said = run(&mut c, &cruising(), start, 0, 600);
            assert!(!said.is_empty(), "seed {seed}: nothing said in the first 10 minutes");
            let (at, id) = said[0];
            assert_eq!(id, "chatter_air");
            // Scheduled on the first tick (second 0), so the wait is 180..=480 s from there.
            assert!((180..=480).contains(&at), "seed {seed}: spoke at {at}s");
        }
    }

    #[test]
    fn waits_are_random_not_fixed() {
        let times: std::collections::HashSet<u64> = (1..=20)
            .map(|seed| {
                let mut c = Chatter::with_seed(seed);
                run(&mut c, &cruising(), Instant::now(), 0, 600)[0].0
            })
            .collect();
        assert!(times.len() > 5, "wait times should vary, got {times:?}");
    }

    #[test]
    fn keeps_chatting_every_few_minutes() {
        let mut c = Chatter::with_seed(7);
        let said = run(&mut c, &cruising(), Instant::now(), 0, 3600);
        assert!(said.len() >= 5, "an hour of cruising should have several comments: {said:?}");
        // Never closer together than the minimum wait.
        assert!(said.windows(2).all(|w| w[1].0 - w[0].0 >= 180), "{said:?}");
    }

    #[test]
    fn silent_when_things_are_busy() {
        let busy: Vec<Telemetry> = vec![
            Telemetry { alt_agl_m: 800.0 / M_TO_FT, ..cruising() }, // low
            Telemetry { gear: 1.0, ..cruising() },                  // gear down
            Telemetry { bank_deg: 70.0, ..cruising() },             // banking hard
            Telemetry { g: 5.0, ..cruising() },                     // pulling
            Telemetry {
                rwr: Some(Rwr { lock: 1.0, ..Default::default() }),
                ..cruising()
            },
            Telemetry {
                lamps: Some(HashMap::from([("stores_config".to_owned(), 1.0)])),
                ..cruising()
            },
            Telemetry { rpm_left: 20.0, ..parked() },              // engine off on the ramp
            Telemetry { gs_ms: 8.0, ..parked() },                  // taxiing
        ];
        for (i, t) in busy.iter().enumerate() {
            let mut c = Chatter::with_seed(3);
            assert!(run(&mut c, t, Instant::now(), 0, 1200).is_empty(), "case {i} spoke");
        }
    }

    #[test]
    fn getting_busy_restarts_the_wait() {
        let mut c = Chatter::with_seed(5);
        let start = Instant::now();
        // Calm for 170 s (below the 180 s minimum), then a busy moment, then calm again.
        assert!(run(&mut c, &cruising(), start, 0, 170).is_empty());
        let busy = Telemetry { g: 6.0, ..cruising() };
        assert!(c.update(&busy, start + Duration::from_secs(170), false).is_none());
        // The earlier calm time does not count: nothing before another full minimum wait.
        let said = run(&mut c, &cruising(), start, 171, 171 + 179);
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn waits_for_quiet_after_a_real_callout() {
        let mut c = Chatter::with_seed(9);
        let start = Instant::now();
        let mut first = None;
        for s in 0..600u64 {
            if let Some(call) = c.update(&cruising(), start + Duration::from_secs(s), false) {
                first = Some(s);
                assert_eq!(call.id, "chatter_air");
                break;
            }
        }
        // Rewind: same seed, but another callout is spoken every second until well past due.
        let due = first.unwrap();
        let mut c = Chatter::with_seed(9);
        for s in 0..due + 20 {
            assert!(c.update(&cruising(), start + Duration::from_secs(s), true).is_none());
        }
        // Once the callouts stop, it waits the quiet period, then speaks.
        let last = due + 19;
        let said = run(&mut c, &cruising(), start, last + 1, last + 1 + 60);
        assert_eq!(said.len(), 1);
        assert!(said[0].0 >= last + QUIET_AFTER.as_secs(), "spoke too soon: {said:?}");
    }

    #[test]
    fn chats_on_the_ground_with_the_engine_running() {
        let mut c = Chatter::with_seed(11);
        let said = run(&mut c, &parked(), Instant::now(), 0, 400);
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].1, "chatter_ground");
        assert!((120..=300).contains(&said[0].0), "{said:?}");
    }
}
