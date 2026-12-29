//! Landing, speed, attitude, engine and fuel-time callouts.
//!
//! These build on the basic checks in `checks.rs`. Limits come from the DCS F-16C
//! manual: VNE 800 kt / Mach 2.05, gear limit 300 kt, on-speed landing AoA 13 deg
//! (indexer: green donut 11-14 deg).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::dcs::checks::{AIRBORNE_AGL_FT, BINGO_KG, Callout, Check, KT_TO_MS, Repeater, agl_ft};
use crate::dcs::telemetry::Telemetry;

/// Gear is treated as down above this position (0 = up, 1 = down).
const GEAR_DOWN: f64 = 0.9;
/// Descending faster than this (m/s) counts as being on final rather than levelling off.
const DESCENT_MS: f64 = -0.3;

fn gear_down(t: &Telemetry) -> bool {
    t.gear > GEAR_DOWN
}

/// Gear down and descending: on approach to land.
fn on_final(t: &Telemetry) -> bool {
    gear_down(t) && t.vvi_ms < DESCENT_MS
}

// ---- Radio altitude calls ----------------------------------------------------

/// Height (ft) and callout, highest first.
const CALL_HEIGHTS: [(f64, &str); 6] = [
    (500.0, "alt_500"),
    (250.0, "alt_250"),
    (100.0, "alt_100"),
    (50.0, "alt_50"),
    (30.0, "alt_30"),
    (10.0, "alt_10"),
];

/// "Five hundred", "two fifty", "one hundred", "fifty", "thirty", "ten" on final, called once each
/// as the height above ground passes through.
pub struct AltitudeCallouts {
    prev_agl_ft: Option<f64>,
}

impl AltitudeCallouts {
    pub fn new() -> Self {
        Self { prev_agl_ft: None }
    }
}

impl Check for AltitudeCallouts {
    fn update(&mut self, t: &Telemetry, _now: Instant) -> Vec<Callout> {
        if !on_final(t) {
            self.prev_agl_ft = None;
            return vec![];
        }
        let agl = agl_ft(t);
        let crossed = self.prev_agl_ft.and_then(|prev| {
            // If a fast sink crosses two heights in one tick, only the lowest is called.
            CALL_HEIGHTS.iter().rev().find(|(h, _)| prev > *h && agl <= *h).map(|(_, id)| *id)
        });
        self.prev_agl_ft = Some(agl);
        crossed.map(Callout::normal).into_iter().collect()
    }
}

// ---- Approach speed ----------------------------------------------------------

/// Indexer red above 14 deg, yellow below 11 deg; margins keep it from nagging.
const SLOW_AOA_DEG: f64 = 15.0;
const FAST_AOA_DEG: f64 = 9.0;
/// Only judge speed on a short-ish final, between the flare and the pattern.
const FINAL_MIN_AGL_FT: f64 = 50.0;
const FINAL_MAX_AGL_FT: f64 = 1500.0;
const FINAL_MAX_IAS_MS: f64 = 250.0 * KT_TO_MS;

/// "Slow" or "fast" on approach, judged by angle of attack against the on-speed range.
pub struct ApproachSpeed {
    slow: Repeater,
    fast: Repeater,
}

impl ApproachSpeed {
    pub fn new() -> Self {
        Self {
            slow: Repeater::new(Duration::from_secs(6)),
            fast: Repeater::new(Duration::from_secs(6)),
        }
    }
}

impl Check for ApproachSpeed {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let agl = agl_ft(t);
        let final_ = on_final(t)
            && (FINAL_MIN_AGL_FT..FINAL_MAX_AGL_FT).contains(&agl)
            && t.ias_ms < FINAL_MAX_IAS_MS;
        let mut out = Vec::new();
        if self.slow.tick(final_ && t.aoa_deg > SLOW_AOA_DEG, now) {
            out.push(Callout::normal("approach_slow"));
        }
        if self.fast.tick(final_ && t.aoa_deg < FAST_AOA_DEG, now) {
            out.push(Callout::normal("approach_fast"));
        }
        out
    }
}

// ---- Speed brake on final ----------------------------------------------------

/// Speed brake still out while on final below 500 ft.
pub struct SpeedbrakeOnFinal(Repeater);

impl SpeedbrakeOnFinal {
    pub fn new() -> Self {
        Self(Repeater::new(Duration::from_secs(8)))
    }
}

impl Check for SpeedbrakeOnFinal {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let agl = agl_ft(t);
        let active = on_final(t) && t.speedbrake > 0.1 && (20.0..500.0).contains(&agl);
        if self.0.tick(active, now) {
            vec![Callout::normal("speedbrake")]
        } else {
            vec![]
        }
    }
}

// ---- Overspeed ---------------------------------------------------------------

/// A little under the 800 kt VNE and Mach 2.05, so there is time to react.
const OVERSPEED_IAS_MS: f64 = 750.0 * KT_TO_MS;
const OVERSPEED_MACH: f64 = 2.0;
/// Landing gear limit, whether extended or in transit.
const GEAR_LIMIT_IAS_MS: f64 = 300.0 * KT_TO_MS;

/// Airframe overspeed, and gear out (or moving) above the 300 kt gear limit.
pub struct Overspeed {
    vne: Repeater,
    gear: Repeater,
}

impl Overspeed {
    pub fn new() -> Self {
        Self {
            vne: Repeater::new(Duration::from_secs(5)),
            gear: Repeater::new(Duration::from_secs(5)),
        }
    }
}

impl Check for Overspeed {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let mut out = Vec::new();
        if self.vne.tick(t.ias_ms > OVERSPEED_IAS_MS || t.mach > OVERSPEED_MACH, now) {
            out.push(Callout::urgent("overspeed"));
        }
        if self.gear.tick(t.gear > 0.05 && t.ias_ms > GEAR_LIMIT_IAS_MS, now) {
            out.push(Callout::urgent("gear_speed"));
        }
        out
    }
}

// ---- Bank angle --------------------------------------------------------------

const BANK_LIMIT_DEG: f64 = 65.0;

/// Steeply banked and sinking close to the ground.
pub struct BankAngle(Repeater);

impl BankAngle {
    pub fn new() -> Self {
        Self(Repeater::new(Duration::from_secs(3)))
    }
}

impl Check for BankAngle {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let agl = agl_ft(t);
        let active = t.bank_deg.abs() > BANK_LIMIT_DEG && t.vvi_ms < 0.0 && (50.0..1000.0).contains(&agl);
        if self.0.tick(active, now) {
            vec![Callout::urgent("bank_angle")]
        } else {
            vec![]
        }
    }
}

// ---- Flameout ----------------------------------------------------------------

/// RPM (percent) above which the engine is known to have been running.
const RUNNING_RPM: f64 = 50.0;
/// RPM (percent) below which a running engine has quit.
const FLAMEOUT_RPM: f64 = 30.0;

/// Engine RPM collapsing in flight. It only arms after the engine has been seen
/// running, so missing or differently-scaled RPM data can never trigger it.
pub struct Flameout {
    seen_running: bool,
    repeat: Repeater,
}

impl Flameout {
    pub fn new() -> Self {
        Self { seen_running: false, repeat: Repeater::new(Duration::from_secs(10)) }
    }
}

impl Check for Flameout {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        if t.rpm_left > RUNNING_RPM {
            self.seen_running = true;
        }
        let active = self.seen_running && agl_ft(t) > AIRBORNE_AGL_FT && t.rpm_left < FLAMEOUT_RPM;
        if self.repeat.tick(active, now) {
            vec![Callout::urgent("flameout")]
        } else {
            vec![]
        }
    }
}

// ---- Time to bingo -----------------------------------------------------------

/// Burn rate is measured over this window.
const FUEL_WINDOW: Duration = Duration::from_secs(120);
/// Don't trust a burn rate measured over less than this.
const FUEL_MIN_SPAN: Duration = Duration::from_secs(30);
/// Below this burn rate (kg/s) the estimate is meaningless noise.
const FUEL_MIN_RATE: f64 = 0.05;
/// A jump up of this many kg between samples is a refuel, not noise.
const REFUEL_JUMP_KG: f64 = 5.0;

/// "Ten minutes to bingo" and "five minutes to bingo", from the measured burn rate.
/// The rate comes from the fuel gauge itself, so it works whatever the fuel units are.
pub struct FuelTime {
    samples: VecDeque<(Instant, f64)>,
    called_10: bool,
    called_5: bool,
}

impl FuelTime {
    pub fn new() -> Self {
        Self { samples: VecDeque::new(), called_10: false, called_5: false }
    }

    fn reset(&mut self) {
        self.samples.clear();
        self.called_10 = false;
        self.called_5 = false;
    }
}

impl Check for FuelTime {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let fuel = t.fuel_internal;
        // No data, or on the ground: nothing to estimate.
        if fuel <= 1.0 || agl_ft(t) <= AIRBORNE_AGL_FT {
            self.reset();
            return vec![];
        }
        if self.samples.back().is_some_and(|&(_, last)| fuel > last + REFUEL_JUMP_KG) {
            self.reset(); // refuelled
        }
        self.samples.push_back((now, fuel));
        while self.samples.front().is_some_and(|&(at, _)| now.duration_since(at) > FUEL_WINDOW) {
            self.samples.pop_front();
        }

        let &(oldest_at, oldest_fuel) = self.samples.front().expect("just pushed");
        let span = now.duration_since(oldest_at);
        if span < FUEL_MIN_SPAN || fuel <= BINGO_KG {
            return vec![]; // too little data, or already at bingo (BingoFuel handles that)
        }
        let rate = (oldest_fuel - fuel) / span.as_secs_f64();
        if rate < FUEL_MIN_RATE {
            return vec![];
        }
        let minutes = (fuel - BINGO_KG) / rate / 60.0;

        if minutes > 12.0 {
            self.called_10 = false;
            self.called_5 = false;
        }
        if minutes <= 5.0 && !self.called_5 {
            self.called_5 = true;
            self.called_10 = true;
            vec![Callout::normal("bingo_5min")]
        } else if minutes <= 10.0 && !self.called_10 {
            self.called_10 = true;
            vec![Callout::normal("bingo_10min")]
        } else {
            vec![]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const M_TO_FT: f64 = 3.28084;

    fn final_approach(agl_ft: f64) -> Telemetry {
        Telemetry {
            alt_agl_m: agl_ft / M_TO_FT,
            gear: 1.0,
            vvi_ms: -3.0,
            ias_ms: 150.0 * KT_TO_MS,
            aoa_deg: 12.0,
            ..Default::default()
        }
    }

    fn cruise() -> Telemetry {
        Telemetry {
            alt_agl_m: 10_000.0 / M_TO_FT,
            ias_ms: 300.0 * KT_TO_MS,
            aoa_deg: 4.0,
            rpm_left: 85.0,
            fuel_internal: 2500.0,
            ..Default::default()
        }
    }

    fn ids(v: &[Callout]) -> Vec<&'static str> {
        v.iter().map(|c| c.id).collect()
    }

    #[test]
    fn altitude_calls_each_height_once_on_the_way_down() {
        let mut c = AltitudeCallouts::new();
        let now = Instant::now();
        let mut said = Vec::new();
        for agl in [800.0, 600.0, 480.0, 300.0, 120.0, 95.0, 60.0, 45.0, 28.0, 14.0, 8.0, 3.0] {
            said.extend(ids(&c.update(&final_approach(agl), now)));
        }
        assert_eq!(said, ["alt_500", "alt_250", "alt_100", "alt_50", "alt_30", "alt_10"]);
    }

    #[test]
    fn altitude_calls_need_gear_down_and_descent() {
        let mut c = AltitudeCallouts::new();
        let now = Instant::now();
        let mut level = final_approach(600.0);
        c.update(&level, now);
        level = Telemetry { gear: 0.0, ..final_approach(400.0) }; // gear up: ignored
        assert!(c.update(&level, now).is_empty());
        let climbing = Telemetry { vvi_ms: 3.0, ..final_approach(200.0) };
        assert!(c.update(&climbing, now).is_empty());
    }

    #[test]
    fn altitude_calls_do_not_fire_if_gear_comes_down_below_a_height() {
        let mut c = AltitudeCallouts::new();
        // First sample already below 500, so there is no crossing to call.
        assert!(c.update(&final_approach(450.0), Instant::now()).is_empty());
    }

    #[test]
    fn slow_and_fast_on_final() {
        let mut c = ApproachSpeed::new();
        let now = Instant::now();
        let slow = Telemetry { aoa_deg: 17.0, ..final_approach(300.0) };
        assert_eq!(ids(&c.update(&slow, now)), ["approach_slow"]);
        assert!(c.update(&slow, now + 2 * SECOND).is_empty()); // repeat timer
        assert_eq!(c.update(&slow, now + 7 * SECOND).len(), 1);
        let fast = Telemetry { aoa_deg: 6.0, ..final_approach(300.0) };
        assert_eq!(ids(&c.update(&fast, now + 8 * SECOND)), ["approach_fast"]);
    }

    #[test]
    fn on_speed_final_and_the_flare_are_quiet() {
        let mut c = ApproachSpeed::new();
        let now = Instant::now();
        assert!(c.update(&final_approach(300.0), now).is_empty()); // 12 deg is on speed
        let flare = Telemetry { aoa_deg: 17.0, ..final_approach(20.0) }; // below 50 ft
        assert!(c.update(&flare, now).is_empty());
        assert!(c.update(&Telemetry { aoa_deg: 2.0, ..cruise() }, now).is_empty()); // gear up
    }

    #[test]
    fn speedbrake_out_on_final_is_called() {
        let mut c = SpeedbrakeOnFinal::new();
        let now = Instant::now();
        let out = Telemetry { speedbrake: 0.6, ..final_approach(300.0) };
        assert_eq!(ids(&c.update(&out, now)), ["speedbrake"]);
        assert!(c.update(&final_approach(300.0), now + SECOND).is_empty()); // retracted
        let high = Telemetry { speedbrake: 0.6, ..final_approach(2000.0) };
        assert!(c.update(&high, now + 2 * SECOND).is_empty()); // too high to matter
    }

    #[test]
    fn overspeed_and_gear_speed() {
        let mut c = Overspeed::new();
        let now = Instant::now();
        let fast = Telemetry { ias_ms: 780.0 * KT_TO_MS, ..cruise() };
        assert_eq!(ids(&c.update(&fast, now)), ["overspeed"]);
        let gear = Telemetry { gear: 1.0, ias_ms: 330.0 * KT_TO_MS, ..cruise() };
        assert_eq!(ids(&c.update(&gear, now + 10 * SECOND)), ["gear_speed"]);
        let mach = Telemetry { mach: 2.1, ..cruise() };
        assert_eq!(ids(&c.update(&mach, now + 20 * SECOND)), ["overspeed"]);
        assert!(c.update(&cruise(), now + 30 * SECOND).is_empty());
    }

    #[test]
    fn steep_bank_only_matters_low_and_sinking() {
        let mut c = BankAngle::new();
        let now = Instant::now();
        let low = Telemetry { bank_deg: -75.0, vvi_ms: -5.0, alt_agl_m: 400.0 / M_TO_FT, ..cruise() };
        assert_eq!(ids(&c.update(&low, now)), ["bank_angle"]);
        let high = Telemetry { bank_deg: -75.0, vvi_ms: -5.0, ..cruise() };
        assert!(c.update(&high, now + 5 * SECOND).is_empty());
        let level = Telemetry { bank_deg: 20.0, vvi_ms: -5.0, alt_agl_m: 400.0 / M_TO_FT, ..cruise() };
        assert!(c.update(&level, now + 6 * SECOND).is_empty());
    }

    #[test]
    fn flameout_needs_the_engine_to_have_run_first() {
        let now = Instant::now();
        // Odd or missing RPM data from the start never triggers.
        let mut c = Flameout::new();
        let dead = Telemetry { rpm_left: 0.0, ..cruise() };
        assert!(c.update(&dead, now).is_empty());
        // Running, then quits in flight.
        c.update(&cruise(), now + SECOND);
        assert_eq!(ids(&c.update(&dead, now + 2 * SECOND)), ["flameout"]);
        assert!(c.update(&dead, now + 5 * SECOND).is_empty()); // repeat timer
        // Engine off on the ground is not a flameout.
        let parked = Telemetry { alt_agl_m: 0.0, rpm_left: 0.0, ..cruise() };
        assert!(Flameout::new().update(&parked, now).is_empty());
    }

    #[test]
    fn time_to_bingo_calls_ten_then_five_minutes_and_re_arms() {
        let mut c = FuelTime::new();
        let start = Instant::now();
        // Burn 2 kg/s from 2400 kg. Bingo is 900 kg, so 1500 kg of margin = 750 s = 12.5 min.
        let mut said = Vec::new();
        for s in 0..=700u64 {
            let fuel = 2400.0 - 2.0 * s as f64;
            let t = Telemetry { fuel_internal: fuel, ..cruise() };
            said.extend(ids(&c.update(&t, start + Duration::from_secs(s))));
        }
        assert_eq!(said, ["bingo_10min", "bingo_5min"]);
    }

    #[test]
    fn time_to_bingo_is_quiet_when_not_burning_or_on_the_ground() {
        let mut c = FuelTime::new();
        let start = Instant::now();
        for s in 0..200u64 {
            let t = Telemetry { fuel_internal: 1000.0, ..cruise() };
            assert!(c.update(&t, start + Duration::from_secs(s)).is_empty());
        }
        let parked = Telemetry { alt_agl_m: 0.0, fuel_internal: 950.0, ..cruise() };
        assert!(c.update(&parked, start + 300 * SECOND).is_empty());
    }
}
