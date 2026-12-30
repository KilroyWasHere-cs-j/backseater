//! Landing, speed, attitude, engine and fuel-time callouts.
//!
//! These build on the basic checks in `checks.rs`. Limits come from the DCS F-16C
//! manual: VNE 800 kt / Mach 2.05, gear limit 300 kt, on-speed landing AoA 13 deg
//! (indexer: green donut 11-14 deg).

use std::collections::VecDeque;
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use crate::utils::units::KT_TO_MS;
use crate::dcs::checks::{Callout, Check, Repeater, agl_ft, airborne_agl_ft, bingo_kg};
use crate::utils::config::{get as cfg, secs};
use crate::dcs::telemetry::Telemetry;


fn gear_down(t: &Telemetry) -> bool {
    t.gear > cfg().landing.gear_down
}

/// Gear down and descending: on approach to land.
fn on_final(t: &Telemetry) -> bool {
    gear_down(t) && t.vvi_ms < cfg().landing.descent_fpm * crate::utils::units::FPM_TO_MS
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


/// "Slow" or "fast" on approach, judged by angle of attack against the on-speed range.
pub struct ApproachSpeed {
    slow: Repeater,
    fast: Repeater,
}

impl ApproachSpeed {
    pub fn new() -> Self {
        Self {
            slow: Repeater::new(|| secs(cfg().landing.approach_repeat_s)),
            fast: Repeater::new(|| secs(cfg().landing.approach_repeat_s)),
        }
    }
}

impl Check for ApproachSpeed {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let agl = agl_ft(t);
        let final_ = on_final(t)
            && (cfg().landing.final_min_agl_ft..cfg().landing.final_max_agl_ft).contains(&agl)
            && t.ias_ms < (cfg().landing.final_max_ias_kt * KT_TO_MS);
        let mut out = Vec::new();
        if self.slow.tick(final_ && t.aoa_deg > cfg().landing.slow_aoa_deg, now) {
            out.push(Callout::normal("approach_slow"));
        }
        if self.fast.tick(final_ && t.aoa_deg < cfg().landing.fast_aoa_deg, now) {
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
        Self(Repeater::new(|| secs(cfg().landing.speedbrake_repeat_s)))
    }
}

impl Check for SpeedbrakeOnFinal {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let agl = agl_ft(t);
        let active = on_final(t) && t.speedbrake > cfg().landing.speedbrake_min
            && (cfg().landing.speedbrake_min_agl_ft..cfg().landing.speedbrake_max_agl_ft).contains(&agl);
        if self.0.tick(active, now) {
            vec![Callout::normal("speedbrake")]
        } else {
            vec![]
        }
    }
}

// ---- Overspeed ---------------------------------------------------------------


/// Airframe overspeed, and gear out (or moving) above the 300 kt gear limit.
pub struct Overspeed {
    vne: Repeater,
    gear: Repeater,
}

impl Overspeed {
    pub fn new() -> Self {
        Self {
            vne: Repeater::new(|| secs(cfg().flight.overspeed_repeat_s)),
            gear: Repeater::new(|| secs(cfg().flight.overspeed_repeat_s)),
        }
    }
}

impl Check for Overspeed {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let mut out = Vec::new();
        if self.vne.tick(t.ias_ms > (cfg().flight.overspeed_kt * KT_TO_MS) || t.mach > cfg().flight.overspeed_mach, now) {
            out.push(Callout::urgent("overspeed"));
        }
        if self.gear.tick(t.gear > 0.05 && t.ias_ms > (cfg().flight.gear_limit_kt * KT_TO_MS), now) {
            out.push(Callout::urgent("gear_speed"));
        }
        out
    }
}

// ---- Bank angle --------------------------------------------------------------


/// Steeply banked and sinking close to the ground.
pub struct BankAngle(Repeater);

impl BankAngle {
    pub fn new() -> Self {
        Self(Repeater::new(|| secs(cfg().flight.bank_repeat_s)))
    }
}

impl Check for BankAngle {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let agl = agl_ft(t);
        let active = t.bank_deg.abs() > cfg().flight.bank_limit_deg && t.vvi_ms < 0.0 && (cfg().flight.bank_min_agl_ft..cfg().flight.bank_max_agl_ft).contains(&agl);
        if self.0.tick(active, now) {
            vec![Callout::urgent("bank_angle")]
        } else {
            vec![]
        }
    }
}

// ---- Flameout ----------------------------------------------------------------


/// Engine RPM collapsing in flight. It only arms after the engine has been seen
/// running, so missing or differently-scaled RPM data can never trigger it.
pub struct Flameout {
    seen_running: bool,
    repeat: Repeater,
}

impl Flameout {
    pub fn new() -> Self {
        Self { seen_running: false, repeat: Repeater::new(|| secs(cfg().flight.flameout_repeat_s)) }
    }
}

impl Check for Flameout {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        if t.rpm_left > cfg().flight.running_rpm {
            self.seen_running = true;
        }
        let active = self.seen_running && agl_ft(t) > airborne_agl_ft() && t.rpm_left < cfg().flight.flameout_rpm;
        if self.repeat.tick(active, now) {
            vec![Callout::urgent("flameout")]
        } else {
            vec![]
        }
    }
}

// ---- Time to bingo -----------------------------------------------------------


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
        if fuel <= 1.0 || agl_ft(t) <= airborne_agl_ft() {
            self.reset();
            return vec![];
        }
        if self.samples.back().is_some_and(|&(_, last)| fuel > last + cfg().fuel.refuel_jump_lb / crate::utils::units::LB_PER_KG) {
            self.reset(); // refuelled
        }
        self.samples.push_back((now, fuel));
        while self.samples.front().is_some_and(|&(at, _)| now.duration_since(at) > secs(cfg().fuel.window_s)) {
            self.samples.pop_front();
        }

        let &(oldest_at, oldest_fuel) = self.samples.front().expect("just pushed");
        let span = now.duration_since(oldest_at);
        if span < secs(cfg().fuel.min_span_s) || fuel <= bingo_kg() {
            return vec![]; // too little data, or already at bingo (BingoFuel handles that)
        }
        let rate = (oldest_fuel - fuel) / span.as_secs_f64();
        if rate < cfg().fuel.min_rate_lb_min / 60.0 / crate::utils::units::LB_PER_KG {
            return vec![];
        }
        let minutes = (fuel - bingo_kg()) / rate / 60.0;

        if minutes > cfg().fuel.reset_minutes {
            self.called_10 = false;
            self.called_5 = false;
        }
        if minutes <= cfg().fuel.second_call_minutes && !self.called_5 {
            self.called_5 = true;
            self.called_10 = true;
            vec![Callout::normal("bingo_5min")]
        } else if minutes <= cfg().fuel.first_call_minutes && !self.called_10 {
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
