//! Telemetry checks that produce spoken callouts.
//!
//! Every check implements [`Check`]: it is fed each telemetry snapshot and returns
//! the callouts (if any) to speak. To add a check, implement the trait and add it
//! to [`default_checks`].

use std::time::{Duration, Instant};

use crate::dcs::armament::{Countermeasures, Guns, Ordnance, RwrCheck};
use crate::dcs::flight::{
    AltitudeCallouts, ApproachSpeed, BankAngle, Flameout, FuelTime, Overspeed, SpeedbrakeOnFinal,
};
use crate::dcs::telemetry::Telemetry;
use crate::dcs::traffic::TrafficCheck;

pub(super) const M_TO_FT: f64 = 3.28084;
const MS_TO_FPM: f64 = 196.850; // m/s -> ft/min
pub(super) const KT_TO_MS: f64 = 0.514444;

/// Below this height above ground the aircraft is on the runway or in the flare.
const MIN_AGL_FT: f64 = 15.0;
/// Above this height above ground a high descent rate is normal.
const MAX_SINK_AGL_FT: f64 = 2500.0;
/// Only treat the aircraft as flying above this height, so taxiing never trips checks.
pub(super) const AIRBORNE_AGL_FT: f64 = 50.0;

// ---- Common interface --------------------------------------------------------

/// Which callout to make, and whether it should cut off current speech.
/// The wording is looked up by `id` in `lines.json` (see `ai::lines`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Callout {
    pub id: &'static str,
    pub urgent: bool,
    /// Wording built at run time (e.g. traffic calls). When set it is spoken instead of
    /// a line from `lines.json`; `id` still decides whether the callout is switched on.
    pub text: Option<String>,
}

impl Callout {
    /// A normal callout, queued behind whatever is being said.
    pub const fn normal(id: &'static str) -> Self {
        Self { id, urgent: false, text: None }
    }

    /// An urgent callout that interrupts current speech.
    pub const fn urgent(id: &'static str) -> Self {
        Self { id, urgent: true, text: None }
    }

    /// Speak exactly `text` instead of a random line for this id.
    pub fn with_text(mut self, text: String) -> Self {
        self.text = Some(text);
        self
    }
}

pub trait Check {
    /// Look at the latest telemetry and return any callouts to speak now.
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout>;
}

/// Every check the backseater runs.
pub fn default_checks() -> Vec<Box<dyn Check>> {
    vec![
        Box::new(MotionDetector::new()),
        Box::new(SinkRateMonitor::new()),
        Box::new(GearCheck::new()),
        Box::new(OverG::new()),
        Box::new(HighAoa::new()),
        Box::new(BingoFuel::new()),
        Box::new(LampCheck::new()),
        // Landing, speed and attitude.
        Box::new(AltitudeCallouts::new()),
        Box::new(ApproachSpeed::new()),
        Box::new(SpeedbrakeOnFinal::new()),
        Box::new(Overspeed::new()),
        Box::new(BankAngle::new()),
        Box::new(Flameout::new()),
        Box::new(FuelTime::new()),
        // Weapons, countermeasures and threats.
        Box::new(Guns::new()),
        Box::new(Ordnance::new()),
        Box::new(RwrCheck::new()),
        Box::new(Countermeasures::new()),
        // Other aircraft nearby.
        Box::new(TrafficCheck::new()),
    ]
}

/// Speaks while a condition holds, at most once per `interval`; resets when it clears.
pub(super) struct Repeater {
    interval: Duration,
    last: Option<Instant>,
}

impl Repeater {
    pub(super) fn new(interval: Duration) -> Self {
        Self { interval, last: None }
    }

    pub(super) fn tick(&mut self, active: bool, now: Instant) -> bool {
        if !active {
            self.last = None;
            return false;
        }
        let due = self.last.is_none_or(|at| now.duration_since(at) >= self.interval);
        if due {
            self.last = Some(now);
        }
        due
    }
}

pub(super) fn agl_ft(t: &Telemetry) -> f64 {
    t.alt_agl_m * M_TO_FT
}

// ---- Motion ------------------------------------------------------------------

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
    const HOLD: Duration = Duration::from_secs(1);

    pub fn new() -> Self {
        Self { state: Motion::Stationary, since: Instant::now() }
    }

    /// Returns true on the tick where Stationary -> Moving forward is confirmed.
    fn moved_off(&mut self, t: &Telemetry, now: Instant) -> bool {
        let on_ground = t.alt_agl_m < 5.0; // tune for the F-16's gear height
        let want = match self.state {
            Motion::Stationary if on_ground && t.fwd_ms > 2.0 => Motion::Moving,
            Motion::Moving if t.gs_ms < 0.5 => Motion::Stationary,
            s => s,
        };
        if want == self.state {
            self.since = now;
            return false;
        }
        // The candidate change must persist before it is believed.
        if now.duration_since(self.since) >= Self::HOLD {
            self.state = want;
            self.since = now;
            return want == Motion::Moving;
        }
        false
    }
}

impl Check for MotionDetector {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        if self.moved_off(t, now) {
            vec![Callout::normal("motion_start")]
        } else {
            vec![]
        }
    }
}

// ---- Sink rate ---------------------------------------------------------------

/// Pull up once the descent rate is this many times the "sink rate" limit.
const PULL_UP_FACTOR: f64 = 1.5;
const SINK_REPEAT: Duration = Duration::from_secs(3);
const PULL_UP_REPEAT: Duration = Duration::from_millis(1500);

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SinkLevel {
    Ok,
    Sink,
    PullUp,
}

/// Descent rate (ft/min) that triggers "sink rate" at a given height above ground.
/// Loosely follows a GPWS mode-1 envelope: tight near the ground, relaxed higher up.
pub fn sink_limit_fpm(agl_ft: f64) -> f64 {
    1500.0 + 1.4 * agl_ft.clamp(0.0, MAX_SINK_AGL_FT)
}

/// Classify the current descent. `vvi_ms` is vertical speed, positive up.
pub fn classify_sink(vvi_ms: f64, agl_m: f64) -> SinkLevel {
    let agl_ft = agl_m * M_TO_FT;
    if !(MIN_AGL_FT..=MAX_SINK_AGL_FT).contains(&agl_ft) {
        return SinkLevel::Ok;
    }
    let descent_fpm = -vvi_ms * MS_TO_FPM;
    let limit = sink_limit_fpm(agl_ft);
    if descent_fpm > limit * PULL_UP_FACTOR {
        SinkLevel::PullUp
    } else if descent_fpm > limit {
        SinkLevel::Sink
    } else {
        SinkLevel::Ok
    }
}

/// Repeats while the condition persists and speaks immediately when it gets worse.
pub struct SinkRateMonitor {
    last: Option<(SinkLevel, Instant)>,
}

impl SinkRateMonitor {
    pub fn new() -> Self {
        Self { last: None }
    }
}

impl Check for SinkRateMonitor {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let level = classify_sink(t.vvi_ms, t.alt_agl_m);
        if level == SinkLevel::Ok {
            self.last = None;
            return vec![];
        }
        let repeat = if level == SinkLevel::PullUp { PULL_UP_REPEAT } else { SINK_REPEAT };
        let due = match self.last {
            None => true,
            Some((prev, at)) => {
                let escalated = level == SinkLevel::PullUp && prev != SinkLevel::PullUp;
                escalated || now.duration_since(at) >= repeat
            }
        };
        if !due {
            return vec![];
        }
        self.last = Some((level, now));
        vec![match level {
            SinkLevel::PullUp => Callout::urgent("pull_up"),
            _ => Callout::normal("sink_rate"),
        }]
    }
}

// ---- Gear --------------------------------------------------------------------

/// Gear warning: gear not down, below this height, slower than this, and descending.
const GEAR_MAX_AGL_FT: f64 = 800.0;
const GEAR_MAX_IAS_MS: f64 = 200.0 * KT_TO_MS;

pub struct GearCheck(Repeater);

impl GearCheck {
    pub fn new() -> Self {
        Self(Repeater::new(Duration::from_secs(4)))
    }
}

impl Check for GearCheck {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let gear_up_low = t.gear < 0.9
            && (MIN_AGL_FT..GEAR_MAX_AGL_FT).contains(&agl_ft(t))
            && t.ias_ms < GEAR_MAX_IAS_MS
            && t.vvi_ms < 0.0;
        if self.0.tick(gear_up_low, now) {
            vec![Callout::urgent("gear")]
        } else {
            vec![]
        }
    }
}

// ---- Over-G ------------------------------------------------------------------

/// F-16 structural limit is 9 G; call it out just before.
const OVER_G: f64 = 8.5;

pub struct OverG(Repeater);

impl OverG {
    pub fn new() -> Self {
        Self(Repeater::new(Duration::from_secs(5)))
    }
}

impl Check for OverG {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        if self.0.tick(t.g > OVER_G, now) {
            vec![Callout::normal("over_g")]
        } else {
            vec![]
        }
    }
}

// ---- High angle of attack ----------------------------------------------------

/// Airborne angle of attack above which we speak up (F-16 limiter is ~25 deg).
const HIGH_AOA_DEG: f64 = 20.0;

pub struct HighAoa(Repeater);

impl HighAoa {
    pub fn new() -> Self {
        Self(Repeater::new(Duration::from_secs(4)))
    }
}

impl Check for HighAoa {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let active = agl_ft(t) > AIRBORNE_AGL_FT && t.aoa_deg > HIGH_AOA_DEG;
        if self.0.tick(active, now) {
            vec![Callout::urgent("high_aoa")]
        } else {
            vec![]
        }
    }
}

// ---- Bingo fuel --------------------------------------------------------------

/// Bingo fuel in kg (about 2000 lb). Re-arms once fuel is this much above bingo.
pub(super) const BINGO_KG: f64 = 900.0;
const BINGO_REARM_KG: f64 = 150.0;

pub struct BingoFuel {
    called: bool,
}

impl BingoFuel {
    pub fn new() -> Self {
        Self { called: false }
    }
}

impl Check for BingoFuel {
    fn update(&mut self, t: &Telemetry, _now: Instant) -> Vec<Callout> {
        // A reading of 0 means no data, so ignore it.
        let fuel_known = t.fuel_internal > 1.0;
        if fuel_known && agl_ft(t) > AIRBORNE_AGL_FT && t.fuel_internal < BINGO_KG && !self.called {
            self.called = true;
            return vec![Callout::normal("bingo_fuel")];
        }
        if t.fuel_internal > BINGO_KG + BINGO_REARM_KG {
            self.called = false;
        }
        vec![]
    }
}

// ---- Warning lamps (telelight and caution panels) ----------------------------

/// A lamp counts as lit above this cockpit argument value.
const LAMP_ON: f64 = 0.5;
/// This many lamps lit at once is a lamp test or power-up, not real failures.
const LAMP_TEST_COUNT: usize = 6;
/// A lamp must stay lit this long before we call it, to ignore flicker.
const LAMP_DEBOUNCE: Duration = Duration::from_secs(1);
/// A lit lamp is called out when it comes on, then again at this interval until it clears.
const LAMP_REMIND: Duration = Duration::from_secs(45);

/// One lamp: its name in the exported `lamps` map, what to say (just the light's name,
/// looked up as `lamp_<name>` in lines.json), and when it matters.
struct Lamp {
    name: &'static str,
    callout: Callout,
    /// Some lamps are normally lit during start-up, so only call them in flight.
    airborne_only: bool,
}

macro_rules! lamps {
    ($($name:literal => $urgency:ident, $airborne_only:literal;)*) => {
        &[$(Lamp {
            name: $name,
            callout: Callout::$urgency(concat!("lamp_", $name)),
            airborne_only: $airborne_only,
        }),*]
    };
}

const LAMPS: &[Lamp] = lamps! {
    // Telelight panel (eyebrow warning lights).
    "eng_fire"        => urgent, false;
    "engine"          => urgent, true;
    "hyd_oil_press"   => urgent, true;
    "flcs"            => urgent, true;
    "dbu_on"          => normal, true;
    "to_ldg_config"   => normal, true;
    "canopy"          => urgent, true;
    "oxy_low"         => urgent, true;
    // Caution panel: called whenever lit, including on the ground (e.g. stores config).
    "flcs_fault"      => normal, false;
    "engine_fault"    => normal, false;
    "avionics_fault"  => normal, false;
    "seat_not_armed"  => normal, false;
    "elec_sys"        => normal, false;
    "sec"             => normal, false;
    "equip_hot"       => normal, false;
    "nws_fail"        => normal, false;
    "probe_heat"      => normal, false;
    "fuel_oil_hot"    => normal, false;
    "radar_alt"       => normal, false;
    "anti_skid"       => normal, false;
    "cadc"            => normal, false;
    "inlet_icing"     => normal, false;
    "iff"             => normal, false;
    "hook"            => normal, false;
    "stores_config"   => normal, false;
    "overheat"        => normal, false;
    "nuclear"         => normal, false;
    "obogs"           => normal, false;
    "atf_not_engaged" => normal, false;
    "cabin_press"     => normal, false;
    "fwd_fuel_low"    => normal, false;
    "aft_fuel_low"    => normal, false;
};

struct LampState {
    lit_since: Option<Instant>,
    repeater: Repeater,
}

/// Calls out any lit F-16 warning lamp by name.
pub struct LampCheck {
    states: Vec<LampState>,
}

impl LampCheck {
    pub fn new() -> Self {
        let states = LAMPS
            .iter()
            .map(|_| LampState { lit_since: None, repeater: Repeater::new(LAMP_REMIND) })
            .collect();
        Self { states }
    }
}

impl Check for LampCheck {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        let lit: Vec<bool> = LAMPS.iter().map(|l| t.lamp(l.name) > LAMP_ON).collect();
        let lamp_test = lit.iter().filter(|&&on| on).count() >= LAMP_TEST_COUNT;
        let airborne = agl_ft(t) > AIRBORNE_AGL_FT;

        let mut out = Vec::new();
        for ((lamp, state), on) in LAMPS.iter().zip(&mut self.states).zip(lit) {
            state.lit_since = (on && !lamp_test).then(|| state.lit_since.unwrap_or(now));
            let steady = state.lit_since.is_some_and(|s| now.duration_since(s) >= LAMP_DEBOUNCE);
            let active = steady && (airborne || !lamp.airborne_only);
            if state.repeater.tick(active, now) {
                out.push(lamp.callout.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn tele(vvi_fpm: f64, agl_ft: f64) -> Telemetry {
        Telemetry {
            vvi_ms: vvi_fpm / MS_TO_FPM,
            alt_agl_m: agl_ft / M_TO_FT,
            ..Default::default()
        }
    }

    fn flying() -> Telemetry {
        Telemetry {
            alt_agl_m: 3000.0 / M_TO_FT,
            ias_ms: 250.0 * KT_TO_MS,
            gear: 0.0,
            g: 1.0,
            aoa_deg: 5.0,
            fuel_internal: 2500.0,
            ..Default::default()
        }
    }

    fn texts(v: &[Callout]) -> Vec<&'static str> {
        v.iter().map(|c| c.id).collect()
    }

    // sink rate

    #[test]
    fn normal_approach_is_quiet() {
        // 700 fpm at 500 ft is a stable approach.
        assert_eq!(classify_sink(-700.0 / MS_TO_FPM, 500.0 / M_TO_FT), SinkLevel::Ok);
    }

    #[test]
    fn fast_descent_low_down_warns() {
        // limit at 500 ft is 2200 fpm
        assert_eq!(classify_sink(-2600.0 / MS_TO_FPM, 500.0 / M_TO_FT), SinkLevel::Sink);
        assert_eq!(classify_sink(-3600.0 / MS_TO_FPM, 500.0 / M_TO_FT), SinkLevel::PullUp);
    }

    #[test]
    fn climbing_never_warns() {
        assert_eq!(classify_sink(10.0, 100.0), SinkLevel::Ok);
    }

    #[test]
    fn quiet_on_the_ground_and_high_up() {
        assert_eq!(classify_sink(-5.0, 3.0), SinkLevel::Ok); // flare / touchdown
        assert_eq!(classify_sink(-30.0, 5000.0 / M_TO_FT), SinkLevel::Ok); // high dive
    }

    #[test]
    fn sink_repeats_on_a_timer_and_resets() {
        let mut m = SinkRateMonitor::new();
        let t0 = Instant::now();
        let bad = tele(-2600.0, 500.0);
        assert_eq!(texts(&m.update(&bad, t0)), ["sink_rate"]);
        assert!(m.update(&bad, t0 + SECOND).is_empty());
        assert!(!m.update(&bad, t0 + 3 * SECOND).is_empty());
        // Recovering resets, so the next excursion warns immediately.
        assert!(m.update(&tele(-300.0, 500.0), t0 + 4 * SECOND).is_empty());
        assert!(!m.update(&bad, t0 + 5 * SECOND).is_empty());
    }

    #[test]
    fn escalation_to_pull_up_is_immediate_and_urgent() {
        let mut m = SinkRateMonitor::new();
        let t0 = Instant::now();
        assert!(!m.update(&tele(-2600.0, 500.0), t0).is_empty());
        let out = m.update(&tele(-3600.0, 500.0), t0 + SECOND / 2);
        assert_eq!(out, [Callout::urgent("pull_up")]);
    }

    // gear

    #[test]
    fn gear_up_low_slow_and_descending_warns_but_not_when_down_or_fast() {
        let mut c = GearCheck::new();
        let now = Instant::now();
        let mut t = Telemetry {
            alt_agl_m: 400.0 / M_TO_FT,
            ias_ms: 160.0 * KT_TO_MS,
            vvi_ms: -2.0,
            ..flying()
        };
        assert_eq!(c.update(&t, now), [Callout::urgent("gear")]);
        assert!(c.update(&t, now + SECOND).is_empty()); // repeat timer
        assert!(!c.update(&t, now + 4 * SECOND).is_empty());
        t.gear = 1.0;
        assert!(c.update(&t, now + 9 * SECOND).is_empty());
        t.gear = 0.0;
        t.ias_ms = 350.0 * KT_TO_MS; // low pass at speed, not landing
        assert!(c.update(&t, now + 10 * SECOND).is_empty());
    }

    // over-G and AoA

    #[test]
    fn over_g_warns() {
        let t = Telemetry { g: 9.0, ..flying() };
        assert_eq!(OverG::new().update(&t, Instant::now()), [Callout::normal("over_g")]);
    }

    #[test]
    fn high_aoa_warns_in_the_air() {
        let t = Telemetry { aoa_deg: 24.0, ..flying() };
        assert_eq!(HighAoa::new().update(&t, Instant::now()), [Callout::urgent("high_aoa")]);
    }

    #[test]
    fn high_aoa_on_the_ground_is_ignored() {
        let t = Telemetry { aoa_deg: 24.0, alt_agl_m: 1.0, ..flying() };
        assert!(HighAoa::new().update(&t, Instant::now()).is_empty());
    }

    // bingo

    #[test]
    fn bingo_calls_once_then_rearms_after_refuel() {
        let mut c = BingoFuel::new();
        let now = Instant::now();
        let low = Telemetry { fuel_internal: 850.0, ..flying() };
        assert_eq!(texts(&c.update(&low, now)), ["bingo_fuel"]);
        assert!(c.update(&low, now + 60 * SECOND).is_empty()); // not repeated
        let full = Telemetry { fuel_internal: 3000.0, ..flying() };
        assert!(c.update(&full, now + 61 * SECOND).is_empty());
        assert_eq!(texts(&c.update(&low, now + 62 * SECOND)), ["bingo_fuel"]);
    }

    #[test]
    fn bingo_is_called_once_even_if_fuel_wobbles_around_the_line() {
        let mut c = BingoFuel::new();
        let now = Instant::now();
        let fuel = |kg| Telemetry { fuel_internal: kg, ..flying() };
        assert_eq!(texts(&c.update(&fuel(905.0), now)), Vec::<&str>::new()); // still above
        assert_eq!(texts(&c.update(&fuel(899.0), now + SECOND)), ["bingo_fuel"]);
        // Gauge noise and sloshing across the line (but nowhere near a refuel).
        for (i, kg) in [903.0, 897.0, 912.0, 895.0, 930.0, 890.0].into_iter().enumerate() {
            let at = now + Duration::from_secs(2 + i as u64);
            assert!(c.update(&fuel(kg), at).is_empty(), "repeated at {kg}");
        }
    }

    #[test]
    fn missing_fuel_data_does_not_trigger_bingo() {
        let t = Telemetry { fuel_internal: 0.0, ..flying() };
        assert!(BingoFuel::new().update(&t, Instant::now()).is_empty());
    }

    // motion

    #[test]
    fn motion_needs_a_sustained_move_before_speaking() {
        let mut m = MotionDetector::new();
        let t0 = Instant::now();
        let rolling = Telemetry { alt_agl_m: 1.0, fwd_ms: 3.0, gs_ms: 3.0, ..Default::default() };
        assert!(m.update(&rolling, t0).is_empty()); // just started: not believed yet
        assert_eq!(m.update(&rolling, t0 + SECOND * 3 / 2).len(), 1);
        assert!(m.update(&rolling, t0 + 3 * SECOND).is_empty()); // only once
    }

    #[test]
    fn motion_ignores_a_brief_jolt() {
        let mut m = MotionDetector::new();
        let t0 = Instant::now();
        let jolt = Telemetry { alt_agl_m: 1.0, fwd_ms: 3.0, ..Default::default() };
        let still = Telemetry { alt_agl_m: 1.0, ..Default::default() };
        assert!(m.update(&jolt, t0).is_empty());
        assert!(m.update(&still, t0 + SECOND / 2).is_empty()); // back to rest resets the timer
        assert!(m.update(&jolt, t0 + SECOND * 6 / 10).is_empty()); // new candidate, not yet held
    }

    // lamps

    fn with_lamps(base: Telemetry, lit: &[&str]) -> Telemetry {
        let mut t = base;
        t.lamps = Some(lit.iter().map(|n| ((*n).to_owned(), 1.0)).collect());
        t
    }

    fn ids(v: &[Callout]) -> Vec<&'static str> {
        v.iter().map(|c| c.id).collect()
    }

    fn ground() -> Telemetry {
        Telemetry { alt_agl_m: 0.0, ..flying() }
    }

    #[test]
    fn lamps_quiet_when_all_off_or_no_data() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        assert!(c.update(&flying(), now).is_empty()); // no lamp data at all
        assert!(c.update(&with_lamps(flying(), &[]), now + 5 * SECOND).is_empty());
    }

    #[test]
    fn lamp_must_stay_lit_before_it_is_called_then_reminds_every_45_seconds() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        let on = with_lamps(flying(), &["hyd_oil_press"]);
        assert!(c.update(&on, now).is_empty()); // just lit
        assert_eq!(c.update(&on, now + SECOND), [Callout::urgent("lamp_hyd_oil_press")]);
        assert!(c.update(&on, now + 30 * SECOND).is_empty()); // not yet time to remind
        assert_eq!(c.update(&on, now + 46 * SECOND).len(), 1); // 45 s after the call
        assert!(c.update(&on, now + 60 * SECOND).is_empty());
        assert_eq!(c.update(&on, now + 91 * SECOND).len(), 1);
        // Clearing re-arms it, so it is called again as soon as it has held for a second.
        assert!(c.update(&flying(), now + 92 * SECOND).is_empty());
        assert!(c.update(&on, now + 93 * SECOND).is_empty());
        assert_eq!(c.update(&on, now + 94 * SECOND).len(), 1);
    }

    #[test]
    fn flickering_lamp_is_ignored() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        let on = with_lamps(flying(), &["flcs"]);
        assert!(c.update(&on, now).is_empty());
        assert!(c.update(&flying(), now + SECOND / 2).is_empty()); // off again
        assert!(c.update(&on, now + SECOND).is_empty()); // timer restarted
    }

    #[test]
    fn stores_config_caution_is_called_on_the_ground() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        let t = with_lamps(ground(), &["stores_config"]);
        assert!(c.update(&t, now).is_empty());
        assert_eq!(c.update(&t, now + SECOND), [Callout::normal("lamp_stores_config")]);
    }

    #[test]
    fn engine_fire_is_called_on_the_ground_too() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        let fire = with_lamps(ground(), &["eng_fire"]);
        assert!(c.update(&fire, now).is_empty());
        assert_eq!(c.update(&fire, now + SECOND), [Callout::urgent("lamp_eng_fire")]);
        assert!(c.update(&fire, now + 6 * SECOND).is_empty());
        assert_eq!(c.update(&fire, now + 46 * SECOND).len(), 1);
    }

    #[test]
    fn telelights_other_than_fire_wait_until_airborne() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        let on_ground = with_lamps(ground(), &["canopy"]);
        assert!(c.update(&on_ground, now).is_empty());
        assert!(c.update(&on_ground, now + 5 * SECOND).is_empty());
        // Takes off with the canopy still unlocked.
        let airborne = with_lamps(flying(), &["canopy"]);
        assert_eq!(c.update(&airborne, now + 6 * SECOND), [Callout::urgent("lamp_canopy")]);
    }

    #[test]
    fn several_lit_lamps_are_each_named() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        let t = with_lamps(flying(), &["engine", "stores_config", "canopy"]);
        c.update(&t, now);
        assert_eq!(ids(&c.update(&t, now + SECOND)), ["lamp_engine", "lamp_canopy", "lamp_stores_config"]);
    }

    #[test]
    fn many_lamps_at_once_is_a_lamp_test() {
        let mut c = LampCheck::new();
        let now = Instant::now();
        let all = ["eng_fire", "engine", "flcs", "canopy", "stores_config", "hook", "iff"];
        let test = with_lamps(flying(), &all);
        assert!(c.update(&test, now).is_empty());
        assert!(c.update(&test, now + 5 * SECOND).is_empty());
        // Once the test ends, a single real lamp is called normally.
        let one = with_lamps(flying(), &["hook"]);
        assert!(c.update(&one, now + 6 * SECOND).is_empty());
        assert_eq!(ids(&c.update(&one, now + 7 * SECOND)), ["lamp_hook"]);
    }

    #[test]
    fn every_lamp_has_a_unique_name_and_lamp_prefixed_callout() {
        let mut seen = std::collections::HashSet::new();
        for l in LAMPS {
            assert!(seen.insert(l.name), "duplicate lamp {}", l.name);
            assert_eq!(l.callout.id, format!("lamp_{}", l.name));
        }
        assert_eq!(LAMPS.len(), 32);
    }

    // wiring

    #[test]
    fn every_callout_id_has_lines() {
        use crate::ai::lines::is_known_id;
        let fixed = [
            "motion_start", "sink_rate", "pull_up", "gear", "over_g", "high_aoa", "bingo_fuel",
            // flight.rs
            "alt_500", "alt_250", "alt_100", "alt_50", "alt_30", "alt_10", "approach_fast", "approach_slow",
            "speedbrake", "overspeed", "gear_speed", "bank_angle", "flameout", "bingo_10min",
            "bingo_5min",
            // armament.rs
            "guns", "guns_empty", "weapon_released", "stores_released", "winchester", "rwr_lock",
            "rwr_missile", "chaff_low", "chaff_out", "flare_low", "flare_out",
            // chatter.rs
            "chatter_air", "chatter_ground",
        ];
        for id in fixed.into_iter().chain(LAMPS.iter().map(|l| l.callout.id)) {
            assert!(is_known_id(id), "callout id {id} has no lines");
        }
    }

    #[test]
    fn cruising_is_quiet_for_every_default_check() {
        let now = Instant::now();
        for mut c in default_checks() {
            assert!(c.update(&flying(), now).is_empty());
        }
    }
}
