//! Traffic callouts: "Traffic F-16C, at two seven zero for 5, 12 thousand, is friendly."
//!
//! The exporter sends nearby aircraft from the sim's ground truth. Friendly and neutral
//! aircraft are called every [`FRIEND_EVERY`]. Hostiles are only called while within
//! [`HOSTILE_MAX_NM`] (about visual range, since he has no radar picture to justify
//! knowing about anything further out), and then every [`HOSTILE_EVERY`].
//! Parked and taxiing aircraft are ignored, and nothing is said while we are on the ground.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::dcs::checks::{AIRBORNE_AGL_FT, Callout, Check, M_TO_FT, agl_ft};
use crate::dcs::telemetry::{Contact, Side, Telemetry};

const FRIEND_EVERY: Duration = Duration::from_secs(45);
const HOSTILE_EVERY: Duration = Duration::from_secs(20);
/// Hostiles are only reported inside this range.
const HOSTILE_MAX_NM: f64 = 10.0;
/// Friendly and neutral aircraft are only reported inside this range.
const FRIEND_MAX_NM: f64 = 20.0;
/// Slower contacts are parked or taxiing, not traffic.
const MIN_GS_MS: f64 = 10.0;
/// Only aircraft at least this high above the ground are called; anything lower is
/// ground traffic or hugging the deck.
const MIN_CONTACT_AGL_FT: f64 = 500.0;
/// Minimum gap between any two traffic calls, so a flight of four isn't read out at once.
const MIN_GAP: Duration = Duration::from_secs(4);

const EARTH_RADIUS_M: f64 = 6_371_000.0;
const M_PER_NM: f64 = 1852.0;

pub struct TrafficCheck {
    /// When each contact was last called.
    last: HashMap<String, Instant>,
    last_any: Option<Instant>,
}

impl TrafficCheck {
    pub fn new() -> Self {
        Self { last: HashMap::new(), last_any: None }
    }
}

impl Check for TrafficCheck {
    fn update(&mut self, t: &Telemetry, now: Instant) -> Vec<Callout> {
        // Forget contacts that are gone, so they are called afresh if they come back.
        self.last.retain(|id, _| t.contacts.iter().any(|c| &c.id == id));

        if agl_ft(t) < AIRBORNE_AGL_FT {
            return Vec::new();
        }
        if self.last_any.is_some_and(|at| now.duration_since(at) < MIN_GAP) {
            return Vec::new();
        }

        // Of the contacts that are due, hostiles go first, then the nearest.
        let due = t
            .contacts
            .iter()
            .filter(|c| c.gs >= MIN_GS_MS)
            .filter(|c| contact_agl_ft(t, c) >= MIN_CONTACT_AGL_FT)
            .map(|c| (c, range_nm(t, c)))
            .filter(|(c, nm)| *nm <= max_nm(c.side))
            .filter(|(c, _)| {
                self.last.get(&c.id).is_none_or(|at| now.duration_since(*at) >= every(c.side))
            })
            .min_by(|(a, an), (b, bn)| {
                (b.side == Side::Hostile)
                    .cmp(&(a.side == Side::Hostile))
                    .then(an.total_cmp(bn))
            });
        let Some((c, nm)) = due else {
            return Vec::new();
        };

        self.last.insert(c.id.clone(), now);
        self.last_any = Some(now);
        let id = if c.side == Side::Hostile { "traffic_hostile" } else { "traffic" };
        vec![Callout::normal(id).with_text(describe(t, c, nm))]
    }
}

fn every(side: Side) -> Duration {
    if side == Side::Hostile { HOSTILE_EVERY } else { FRIEND_EVERY }
}

fn max_nm(side: Side) -> f64 {
    if side == Side::Hostile { HOSTILE_MAX_NM } else { FRIEND_MAX_NM }
}

/// Height of a contact above the ground, feet. Uses the exporter's terrain lookup; if
/// that is missing, assumes the ground under it is as high as the ground under us.
fn contact_agl_ft(t: &Telemetry, c: &Contact) -> f64 {
    let agl_m = c.agl_m.unwrap_or_else(|| c.alt_m - (t.alt_msl_m - t.alt_agl_m));
    agl_m * M_TO_FT
}

fn range_nm(t: &Telemetry, c: &Contact) -> f64 {
    let (lat1, lon1, lat2, lon2) =
        (t.lat.to_radians(), t.lon.to_radians(), c.lat.to_radians(), c.lon.to_radians());
    let a = ((lat2 - lat1) / 2.0).sin().powi(2)
        + lat1.cos() * lat2.cos() * ((lon2 - lon1) / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * a.sqrt().asin() / M_PER_NM
}

/// True bearing from us to the contact, 0..360 degrees.
fn bearing_deg(t: &Telemetry, c: &Contact) -> f64 {
    let (lat1, lat2) = (t.lat.to_radians(), c.lat.to_radians());
    let dlon = (c.lon - t.lon).to_radians();
    let y = dlon.sin() * lat2.cos();
    let x = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlon.cos();
    y.atan2(x).to_degrees().rem_euclid(360.0)
}

/// "Traffic F-16C, at two seven zero for 5, 12 thousand, is friendly."
fn describe(t: &Telemetry, c: &Contact, nm: f64) -> String {
    let side = match c.side {
        Side::Friend => "friendly",
        Side::Hostile => "hostile",
        Side::Neutral => "neutral",
    };
    format!(
        "Traffic {}, at {} for {}, {}, is {side}.",
        spoken_type(&c.kind),
        spoken_bearing(bearing_deg(t, c)),
        (nm.round() as u32).max(1),
        spoken_altitude(c.alt_m * M_TO_FT),
    )
}

/// "F-16C_50" -> "F-16C": the variant suffix after '_' is noise when spoken.
fn spoken_type(name: &str) -> &str {
    let base = name.split('_').next().unwrap_or(name);
    if base.is_empty() { "aircraft" } else { base }
}

/// 270.4 -> "two seven zero".
fn spoken_bearing(deg: f64) -> String {
    const WORDS: [&str; 10] =
        ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    let d = (deg.round() as u32) % 360;
    format!("{:03}", d)
        .chars()
        .map(|ch| WORDS[ch.to_digit(10).unwrap_or(0) as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

/// 12_340 ft -> "12 thousand"; 800 ft -> "800 feet".
fn spoken_altitude(ft: f64) -> String {
    if ft >= 1000.0 {
        format!("{} thousand", (ft / 1000.0).round() as u32)
    } else {
        format!("{} feet", ((ft.max(0.0) / 100.0).round() as u32) * 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 nm of latitude in degrees.
    const NM_LAT: f64 = 1852.0 / 111_195.0;

    fn me() -> Telemetry {
        Telemetry { alt_agl_m: 3000.0, lat: 40.0, lon: 30.0, ..Default::default() }
    }

    /// A moving contact `north_nm` north of us.
    fn contact(id: &str, side: Side, north_nm: f64) -> Contact {
        Contact {
            id: id.into(),
            kind: "F-16C_50".into(),
            side,
            lat: 40.0 + north_nm * NM_LAT,
            lon: 30.0,
            alt_m: 3700.0,
            agl_m: Some(3000.0),
            gs: 200.0,
        }
    }

    fn with(contacts: Vec<Contact>) -> Telemetry {
        Telemetry { contacts, ..me() }
    }

    fn at(base: Instant, secs: u64) -> Instant {
        base + Duration::from_secs(secs)
    }

    #[test]
    fn geometry_and_wording() {
        let t = with(vec![contact("1", Side::Friend, 5.0)]);
        let c = &t.contacts[0];
        assert!((range_nm(&t, c) - 5.0).abs() < 0.05);
        assert!(bearing_deg(&t, c) < 0.5 || bearing_deg(&t, c) > 359.5);
        assert_eq!(spoken_bearing(270.4), "two seven zero");
        assert_eq!(spoken_bearing(5.0), "zero zero five");
        assert_eq!(spoken_bearing(359.7), "zero zero zero");
        assert_eq!(spoken_altitude(12_340.0), "12 thousand");
        assert_eq!(spoken_altitude(840.0), "800 feet");
        assert_eq!(spoken_type("F-16C_50"), "F-16C");
        assert_eq!(
            describe(&t, c, 5.0),
            "Traffic F-16C, at zero zero zero for 5, 12 thousand, is friendly."
        );
    }

    #[test]
    fn bearing_points_the_right_way() {
        let mut c = contact("1", Side::Friend, 0.0);
        c.lon = 30.0 + 5.0 * NM_LAT; // east
        assert!((bearing_deg(&me(), &c) - 90.0).abs() < 1.0);
        c.lon = 30.0 - 5.0 * NM_LAT; // west
        assert!((bearing_deg(&me(), &c) - 270.0).abs() < 1.0);
    }

    #[test]
    fn friend_is_called_every_45_seconds() {
        let base = Instant::now();
        let mut c = TrafficCheck::new();
        let t = with(vec![contact("1", Side::Friend, 8.0)]);
        let said: Vec<u64> = (0..140)
            .filter(|s| !c.update(&t, at(base, *s)).is_empty())
            .collect();
        assert_eq!(said, vec![0, 45, 90, 135]);
    }

    #[test]
    fn hostile_is_called_every_20_seconds_with_its_own_id() {
        let base = Instant::now();
        let mut c = TrafficCheck::new();
        let t = with(vec![contact("1", Side::Hostile, 6.0)]);
        let mut said = Vec::new();
        for s in 0..70 {
            for call in c.update(&t, at(base, s)) {
                assert_eq!(call.id, "traffic_hostile");
                assert!(call.text.as_deref().unwrap().ends_with("is hostile."));
                said.push(s);
            }
        }
        assert_eq!(said, vec![0, 20, 40, 60]);
    }

    #[test]
    fn hostile_beyond_ten_miles_is_not_reported_but_a_friend_is() {
        let base = Instant::now();
        let mut c = TrafficCheck::new();
        let far_hostile = with(vec![contact("h", Side::Hostile, 14.0)]);
        assert!(c.update(&far_hostile, base).is_empty());
        let far_friend = with(vec![contact("f", Side::Friend, 14.0)]);
        assert_eq!(c.update(&far_friend, at(base, 1)).len(), 1);
        let very_far_friend = with(vec![contact("f2", Side::Friend, 30.0)]);
        assert!(c.update(&very_far_friend, at(base, 100)).is_empty());
    }

    #[test]
    fn hostile_goes_first_and_calls_are_spaced() {
        let base = Instant::now();
        let mut c = TrafficCheck::new();
        let t = with(vec![
            contact("f", Side::Friend, 2.0),
            contact("h", Side::Hostile, 9.0),
            contact("f2", Side::Friend, 3.0),
        ]);
        let first = c.update(&t, base);
        assert_eq!(first[0].id, "traffic_hostile");
        // Inside the minimum gap nothing more is said, then the friends follow one at a time.
        assert!(c.update(&t, at(base, 1)).is_empty());
        assert_eq!(c.update(&t, at(base, 5))[0].id, "traffic");
        assert_eq!(c.update(&t, at(base, 10))[0].id, "traffic");
    }

    #[test]
    fn ignores_parked_contacts_unknown_speed_and_ground_phase() {
        let base = Instant::now();
        let mut c = TrafficCheck::new();
        let mut parked = contact("p", Side::Friend, 1.0);
        parked.gs = 0.0;
        let mut fresh = contact("n", Side::Friend, 1.0);
        fresh.gs = -1.0;
        assert!(c.update(&with(vec![parked, fresh]), base).is_empty());

        let mut on_ground = with(vec![contact("1", Side::Friend, 3.0)]);
        on_ground.alt_agl_m = 0.0;
        assert!(c.update(&on_ground, at(base, 100)).is_empty());
    }

    #[test]
    fn only_contacts_at_least_500_ft_agl_are_called() {
        let base = Instant::now();
        let mut c = TrafficCheck::new();
        let mut low = contact("low", Side::Friend, 3.0);
        low.agl_m = Some(100.0); // ~330 ft
        assert!(c.update(&with(vec![low]), base).is_empty());

        let mut just_high_enough = contact("ok", Side::Friend, 3.0);
        just_high_enough.agl_m = Some(153.0); // ~502 ft
        assert_eq!(c.update(&with(vec![just_high_enough]), at(base, 10)).len(), 1);

        // No terrain lookup from the exporter: fall back to our own ground level.
        // We are at 3000 m MSL with 3000 m AGL (sea level), so a contact at 100 m is low.
        let mut unknown = contact("u", Side::Hostile, 3.0);
        unknown.agl_m = None;
        unknown.alt_m = 100.0;
        let mut t = with(vec![unknown.clone()]);
        t.alt_msl_m = 3000.0;
        assert!(c.update(&t, at(base, 20)).is_empty());
        unknown.alt_m = 1000.0;
        t.contacts = vec![unknown];
        assert_eq!(c.update(&t, at(base, 30)).len(), 1);
    }

    #[test]
    fn a_contact_that_leaves_and_returns_is_called_again_at_once() {
        let base = Instant::now();
        let mut c = TrafficCheck::new();
        let t = with(vec![contact("1", Side::Friend, 3.0)]);
        assert_eq!(c.update(&t, base).len(), 1);
        assert!(c.update(&with(vec![]), at(base, 5)).is_empty());
        assert_eq!(c.update(&t, at(base, 10)).len(), 1);
    }

    #[test]
    fn contacts_parse_from_the_exporter_json() {
        let t: Telemetry = serde_json::from_str(
            r#"{"contacts":[{"id":"16778240","type":"Su-27","side":"hostile","lat":40.1,"lon":30.2,"alt_m":5000,"gs":250}]}"#,
        )
        .unwrap();
        assert_eq!(t.contacts[0].kind, "Su-27");
        assert_eq!(t.contacts[0].side, Side::Hostile);
        let none: Telemetry = serde_json::from_str(r#"{"mach":0.5}"#).unwrap();
        assert!(none.contacts.is_empty());
    }
}
