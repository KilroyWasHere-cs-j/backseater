//! Weapons, countermeasures and threat callouts.
//!
//! Gun fire and weapon releases are detected from the ordnance counts dropping:
//! rounds going down means the gun is firing, the weapon count going down means
//! something was released. Counts going up (rearm) just reset the baseline.

use std::time::{Duration, Instant};

use crate::dcs::checks::{Callout, Check, Repeater, agl_ft};
use crate::dcs::telemetry::Telemetry;

/// Ordnance only counts as used above this height, so spawning or rearming on the
/// ramp (when counts jump around) never sounds like a release.
const IN_FLIGHT_AGL_FT: f64 = 20.0;

// ---- Gun ---------------------------------------------------------------------

/// The gun counts as firing until rounds stop dropping for this long.
const GUN_BURST_GAP: Duration = Duration::from_secs(2);

/// "Guns" when the gun starts firing, and "guns empty" when the last round goes.
pub struct Guns {
    last_rounds: Option<f64>,
    last_fired: Option<Instant>,
    firing: bool,
}

impl Guns {
    pub fn new() -> Self {
        Self { last_rounds: None, last_fired: None, firing: false }
    }
}

impl Check for Guns {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let Some(rounds) = t.gun_rounds else {
            return vec![];
        };
        let mut out = Vec::new();
        if let Some(prev) = self.last_rounds {
            if rounds < prev && agl_ft(t) > IN_FLIGHT_AGL_FT {
                self.last_fired = Some(now);
                if !self.firing {
                    self.firing = true;
                    out.push(Callout::normal("guns"));
                }
                if rounds <= 0.0 {
                    out.push(Callout::normal("guns_empty"));
                }
            }
        }
        if self.firing && self.last_fired.is_some_and(|at| now.duration_since(at) > GUN_BURST_GAP) {
            self.firing = false;
        }
        self.last_rounds = Some(rounds);
        out
    }
}

// ---- Missiles, bombs and stores ----------------------------------------------

/// A salvo or ripple is one callout, not one per weapon.
const RELEASE_GAP: Duration = Duration::from_secs(3);

/// "Weapon away" when a missile or bomb leaves, "stores jettisoned" for tanks and pods,
/// and "winchester" when the last weapon is gone.
///
/// "Winchester" is called once. After that the aircraft counts as empty, and a count
/// that flickers between 0 and 1 is ignored. It only arms again after a real rearm:
/// two or more weapons, or any weapon loaded while on the ground.
pub struct Ordnance {
    weapons: Option<f64>,
    stores: Option<f64>,
    last_weapon_call: Option<Instant>,
    last_store_call: Option<Instant>,
    /// "Winchester" has been called and we have not been rearmed since.
    empty: bool,
}

impl Ordnance {
    pub fn new() -> Self {
        Self {
            weapons: None,
            stores: None,
            last_weapon_call: None,
            last_store_call: None,
            empty: false,
        }
    }
}

fn rate_limited(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_some_and(|at| now.duration_since(at) < RELEASE_GAP) {
        return false;
    }
    *last = Some(now);
    true
}

impl Check for Ordnance {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let in_flight = agl_ft(t) > IN_FLIGHT_AGL_FT;
        let mut out = Vec::new();

        if let Some(weapons) = t.weapons {
            if self.empty && (weapons >= 2.0 || (!in_flight && weapons > 0.0)) {
                self.empty = false; // really rearmed
            }
            if let Some(prev) = self.weapons {
                if !self.empty && weapons < prev && in_flight {
                    if rate_limited(&mut self.last_weapon_call, now) {
                        out.push(Callout::normal("weapon_released"));
                    }
                    if weapons <= 0.0 {
                        self.empty = true;
                        out.push(Callout::normal("winchester"));
                    }
                }
            }
            self.weapons = Some(weapons);
        }

        if let Some(stores) = t.stores {
            if let Some(prev) = self.stores {
                if stores < prev && in_flight && rate_limited(&mut self.last_store_call, now) {
                    out.push(Callout::normal("stores_released"));
                }
            }
            self.stores = Some(stores);
        }
        out
    }
}

// ---- Radar warning receiver --------------------------------------------------

/// Radar warning: "spike" while something is tracking or locked on us, and a
/// "missile launch" warning while a radar is guiding a missile at us.
pub struct RwrCheck {
    lock: Repeater,
    missile: Repeater,
}

impl RwrCheck {
    pub fn new() -> Self {
        Self {
            lock: Repeater::new(Duration::from_secs(10)),
            missile: Repeater::new(Duration::from_secs(4)),
        }
    }
}

impl Check for RwrCheck {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let rwr = t.rwr.unwrap_or_default();
        let mut out = Vec::new();
        if self.missile.tick(rwr.missile > 0.0, now) {
            out.push(Callout::urgent("rwr_missile"));
        }
        if self.lock.tick(rwr.lock > 0.0, now) {
            out.push(Callout::urgent("rwr_lock"));
        }
        out
    }
}

// ---- Chaff and flares --------------------------------------------------------

/// Called "low" at or below this fraction of the most seen, if that was a decent load.
const LOW_FRACTION: f64 = 0.25;
const MIN_LOAD_FOR_LOW: f64 = 8.0;

/// A count that goes up by at least this much is a rearm even if it is still a small load.
const REARM_JUMP: f64 = 5.0;

/// Tracks one countermeasure dispenser. The "most seen" count stands in for the full
/// load. "Low" and "out" are each called once as the stock runs down; only a real
/// rearm (the count climbing back above the "low" line, or jumping up) arms them again,
/// so a count that flickers around zero cannot repeat the callout.
#[derive(Default)]
struct Stock {
    most: f64,
    last: Option<f64>,
    low_called: bool,
    out_called: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Level {
    Low,
    Out,
}

impl Stock {
    fn update(&mut self, count: f64) -> Option<Level> {
        let rearmed = self.last.is_some_and(|prev| {
            count > prev && (count > self.most * LOW_FRACTION || count - prev >= REARM_JUMP)
        });
        if rearmed {
            *self = Self::default();
        }
        self.last = Some(count);
        self.most = self.most.max(count);

        if count <= 0.0 && self.most > 0.0 {
            let first = !self.out_called;
            self.out_called = true;
            self.low_called = true;
            first.then_some(Level::Out)
        } else if count > 0.0
            && self.most >= MIN_LOAD_FOR_LOW
            && count <= self.most * LOW_FRACTION
            && !self.low_called
        {
            self.low_called = true;
            Some(Level::Low)
        } else {
            None
        }
    }
}

/// "Low chaff", "out of chaff", "low flares", "out of flares".
#[derive(Default)]
pub struct Countermeasures {
    chaff: Stock,
    flare: Stock,
}

impl Countermeasures {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Check for Countermeasures {
    fn update(&mut self, t: &Telemetry, _now: Instant) -> Vec<Callout> {
        let mut out = Vec::new();
        if let Some(level) = t.chaff.and_then(|c| self.chaff.update(c)) {
            out.push(match level {
                Level::Low => Callout::normal("chaff_low"),
                Level::Out => Callout::normal("chaff_out"),
            });
        }
        if let Some(level) = t.flare.and_then(|f| self.flare.update(f)) {
            out.push(match level {
                Level::Low => Callout::normal("flare_low"),
                Level::Out => Callout::normal("flare_out"),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dcs::telemetry::Rwr;

    const SECOND: Duration = Duration::from_secs(1);

    fn flying() -> Telemetry {
        Telemetry { alt_agl_m: 3000.0, ..Default::default() }
    }

    fn ids(v: &[Callout]) -> Vec<&'static str> {
        v.iter().map(|c| c.id).collect()
    }

    // guns

    fn rounds(n: f64) -> Telemetry {
        Telemetry { gun_rounds: Some(n), ..flying() }
    }

    #[test]
    fn gun_burst_is_one_callout_and_a_new_burst_is_another() {
        let mut g = Guns::new();
        let now = Instant::now();
        assert!(g.update(&rounds(500.0), now).is_empty()); // baseline
        assert_eq!(ids(&g.update(&rounds(450.0), now + SECOND / 2)), ["guns"]);
        assert!(g.update(&rounds(400.0), now + SECOND).is_empty()); // same burst
        assert!(g.update(&rounds(400.0), now + 4 * SECOND).is_empty()); // burst over
        assert_eq!(ids(&g.update(&rounds(350.0), now + 5 * SECOND)), ["guns"]);
    }

    #[test]
    fn gun_running_dry_is_called() {
        let mut g = Guns::new();
        let now = Instant::now();
        g.update(&rounds(40.0), now);
        assert_eq!(ids(&g.update(&rounds(0.0), now + SECOND)), ["guns", "guns_empty"]);
    }

    #[test]
    fn gun_ignores_rearm_ground_and_missing_data() {
        let mut g = Guns::new();
        let now = Instant::now();
        assert!(g.update(&flying(), now).is_empty()); // no ordnance data
        g.update(&rounds(100.0), now);
        assert!(g.update(&rounds(500.0), now + SECOND).is_empty()); // rearmed
        let ground = Telemetry { gun_rounds: Some(450.0), alt_agl_m: 0.0, ..flying() };
        assert!(g.update(&ground, now + 2 * SECOND).is_empty());
    }

    // weapons

    fn loadout(weapons: f64, stores: f64) -> Telemetry {
        Telemetry { weapons: Some(weapons), stores: Some(stores), ..flying() }
    }

    #[test]
    fn weapon_release_is_called_once_per_salvo() {
        let mut o = Ordnance::new();
        let now = Instant::now();
        assert!(o.update(&loadout(6.0, 1.0), now).is_empty());
        assert_eq!(ids(&o.update(&loadout(5.0, 1.0), now + SECOND)), ["weapon_released"]);
        assert!(o.update(&loadout(4.0, 1.0), now + 2 * SECOND).is_empty()); // same salvo
        assert_eq!(ids(&o.update(&loadout(3.0, 1.0), now + 6 * SECOND)), ["weapon_released"]);
    }

    #[test]
    fn last_weapon_is_winchester() {
        let mut o = Ordnance::new();
        let now = Instant::now();
        o.update(&loadout(1.0, 0.0), now);
        assert_eq!(ids(&o.update(&loadout(0.0, 0.0), now + SECOND)), ["weapon_released", "winchester"]);
    }

    #[test]
    fn winchester_is_called_once_even_if_the_count_flickers() {
        let mut o = Ordnance::new();
        let now = Instant::now();
        o.update(&loadout(2.0, 0.0), now);
        assert_eq!(ids(&o.update(&loadout(0.0, 0.0), now + SECOND)), ["weapon_released", "winchester"]);
        // The count blips 0 -> 1 -> 0 -> 1 -> 0 afterwards: silence.
        for (i, w) in [1.0, 0.0, 1.0, 0.0, 0.0].into_iter().enumerate() {
            let at = now + Duration::from_secs(10 + 5 * i as u64);
            assert!(o.update(&loadout(w, 0.0), at).is_empty(), "repeated at {w}");
        }
    }

    #[test]
    fn winchester_arms_again_after_a_real_rearm() {
        let now = Instant::now();
        // Rearmed in the air (a full load shows up).
        let mut o = Ordnance::new();
        o.update(&loadout(1.0, 0.0), now);
        assert_eq!(ids(&o.update(&loadout(0.0, 0.0), now + SECOND)).len(), 2);
        o.update(&loadout(4.0, 0.0), now + 10 * SECOND);
        let again = o.update(&loadout(0.0, 0.0), now + 20 * SECOND);
        assert_eq!(ids(&again), ["weapon_released", "winchester"]);
        // ... and after landing and loading a single weapon.
        let mut o = Ordnance::new();
        o.update(&loadout(1.0, 0.0), now);
        o.update(&loadout(0.0, 0.0), now + SECOND);
        let ground = |w| Telemetry { alt_agl_m: 0.0, ..loadout(w, 0.0) };
        o.update(&ground(1.0), now + 30 * SECOND);
        let out = o.update(&loadout(0.0, 0.0), now + 60 * SECOND);
        assert_eq!(ids(&out), ["weapon_released", "winchester"]);
    }

    #[test]
    fn dropped_tank_is_stores_not_a_weapon() {
        let mut o = Ordnance::new();
        let now = Instant::now();
        o.update(&loadout(4.0, 2.0), now);
        assert_eq!(ids(&o.update(&loadout(4.0, 1.0), now + SECOND)), ["stores_released"]);
    }

    #[test]
    fn ordnance_changes_on_the_ground_are_ignored() {
        let mut o = Ordnance::new();
        let now = Instant::now();
        let ground = |w| Telemetry { alt_agl_m: 0.0, ..loadout(w, 0.0) };
        o.update(&ground(6.0), now);
        assert!(o.update(&ground(2.0), now + SECOND).is_empty()); // respawn with less
        assert!(o.update(&ground(6.0), now + 2 * SECOND).is_empty()); // rearm
    }

    // RWR

    #[test]
    fn rwr_lock_and_missile() {
        let mut r = RwrCheck::new();
        let now = Instant::now();
        let scan = Telemetry { rwr: Some(Rwr { scan: 2.0, ..Default::default() }), ..flying() };
        assert!(r.update(&scan, now).is_empty()); // just being scanned is not a call
        let lock = Telemetry { rwr: Some(Rwr { lock: 1.0, ..Default::default() }), ..flying() };
        assert_eq!(r.update(&lock, now + SECOND), [Callout::urgent("rwr_lock")]);
        assert!(r.update(&lock, now + 5 * SECOND).is_empty());
        assert_eq!(r.update(&lock, now + 12 * SECOND).len(), 1); // reminder
        let missile = Telemetry { rwr: Some(Rwr { lock: 1.0, missile: 1.0, ..Default::default() }), ..flying() };
        assert_eq!(ids(&r.update(&missile, now + 13 * SECOND)), ["rwr_missile"]);
        assert!(r.update(&flying(), now + 14 * SECOND).is_empty()); // no RWR data
    }

    // countermeasures

    fn cm(chaff: f64, flare: f64) -> Telemetry {
        Telemetry { chaff: Some(chaff), flare: Some(flare), ..flying() }
    }

    #[test]
    fn chaff_and_flares_go_low_then_out_once() {
        let mut c = Countermeasures::new();
        let now = Instant::now();
        assert!(c.update(&cm(60.0, 30.0), now).is_empty());
        assert!(c.update(&cm(30.0, 20.0), now).is_empty());
        assert_eq!(ids(&c.update(&cm(14.0, 20.0), now)), ["chaff_low"]);
        assert!(c.update(&cm(10.0, 20.0), now).is_empty()); // low only once
        assert_eq!(ids(&c.update(&cm(0.0, 7.0), now)), ["chaff_out", "flare_low"]);
        assert!(c.update(&cm(0.0, 7.0), now).is_empty());
        assert_eq!(ids(&c.update(&cm(0.0, 0.0), now)), ["flare_out"]);
    }

    #[test]
    fn rearming_resets_the_countermeasure_calls() {
        let mut c = Countermeasures::new();
        let now = Instant::now();
        c.update(&cm(60.0, 30.0), now);
        assert_eq!(ids(&c.update(&cm(0.0, 30.0), now)), ["chaff_out"]);
        assert!(c.update(&cm(60.0, 30.0), now).is_empty()); // rearmed
        assert_eq!(ids(&c.update(&cm(0.0, 30.0), now)), ["chaff_out"]);
    }

    #[test]
    fn out_is_called_once_even_if_the_count_flickers_at_zero() {
        let mut c = Countermeasures::new();
        let now = Instant::now();
        c.update(&cm(60.0, 30.0), now);
        assert_eq!(ids(&c.update(&cm(0.0, 30.0), now)), ["chaff_out"]);
        // Jitter between 0 and 1, then 0 and 2, must not repeat the callout.
        for count in [1.0, 0.0, 1.0, 0.0, 2.0, 0.0, 0.0] {
            assert!(c.update(&cm(count, 30.0), now).is_empty(), "repeated at {count}");
        }
    }

    #[test]
    fn flares_out_is_also_once_and_a_small_rearm_still_counts() {
        let mut c = Countermeasures::new();
        let now = Instant::now();
        c.update(&cm(60.0, 30.0), now);
        assert_eq!(ids(&c.update(&cm(60.0, 0.0), now)), ["flare_out"]);
        for _ in 0..10 {
            assert!(c.update(&cm(60.0, 0.0), now).is_empty());
        }
        // Rearmed with only 10 flares (below the old "low" line, but a real jump up).
        assert!(c.update(&cm(60.0, 10.0), now).is_empty());
        assert_eq!(ids(&c.update(&cm(60.0, 0.0), now)), ["flare_out"]);
    }

    #[test]
    fn small_loads_are_never_called_low_and_missing_data_is_ignored() {
        let mut c = Countermeasures::new();
        let now = Instant::now();
        c.update(&cm(6.0, 6.0), now);
        assert!(c.update(&cm(1.0, 1.0), now).is_empty()); // load below the "low" minimum
        assert!(Countermeasures::new().update(&flying(), now).is_empty());
    }
}
