//! The backseater's spoken lines.
//!
//! `supporting_files/lines/f16/lines.json` maps each callout id to its lines. An entry
//! is either a plain list of alternative lines, or an object with a switch:
//!
//! ```json
//! "guns": { "enabled": true, "lines": ["Guns.", "Guns, guns."] }
//! ```
//!
//! Set `"enabled": false` to silence that callout without touching the code. One of
//! the lines is picked at random each time so the backseater doesn't repeat itself,
//! and the same line is never picked twice in a row for an id. If the file is missing
//! or broken, or an id has no lines, a built-in default is used.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

/// One callout's entry in `lines.json`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Plain(Vec<String>),
    Full {
        #[serde(default = "enabled_by_default")]
        enabled: bool,
        #[serde(default)]
        lines: Vec<String>,
    },
}

fn enabled_by_default() -> bool {
    true
}

impl Entry {
    fn enabled(&self) -> bool {
        match self {
            Entry::Plain(_) => true,
            Entry::Full { enabled, .. } => *enabled,
        }
    }

    fn into_lines(self) -> Vec<String> {
        match self {
            Entry::Plain(lines) | Entry::Full { lines, .. } => lines,
        }
    }
}

/// Where the shipped lines live.
pub fn default_path() -> PathBuf {
    crate::paths::supporting_files()
        .join("lines")
        .join("f16")
        .join("lines.json")
}

/// One aircraft's callout file: `lines/<dir>/lines.json`.
pub fn path_for(dir: &str) -> PathBuf {
    crate::paths::supporting_files().join("lines").join(dir).join("lines.json")
}

/// Every callout id, with the line used when `lines.json` has nothing for it.
pub const DEFAULTS: &[(&str, &str)] = &[
    ("motion_start", "Let's do this. Try not to get us killed."),
    ("sink_rate", "Sink rate."),
    ("pull_up", "Pull up! Pull up!"),
    ("gear", "Gear! Check gear."),
    ("over_g", "Easy on the G."),
    ("high_aoa", "Angle of attack."),
    ("bingo_fuel", "Bingo fuel."),
    ("lamp_eng_fire", "Engine fire light."),
    ("lamp_engine", "Engine light."),
    ("lamp_hyd_oil_press", "Hydraulic oil pressure light."),
    ("lamp_flcs", "F L C S light."),
    ("lamp_dbu_on", "D B U on light."),
    ("lamp_to_ldg_config", "Takeoff landing config light."),
    ("lamp_canopy", "Canopy light."),
    ("lamp_oxy_low", "Oxygen low light."),
    ("lamp_flcs_fault", "F L C S fault light."),
    ("lamp_engine_fault", "Engine fault light."),
    ("lamp_avionics_fault", "Avionics fault light."),
    ("lamp_seat_not_armed", "Seat not armed light."),
    ("lamp_elec_sys", "Electrical system light."),
    ("lamp_sec", "S E C light."),
    ("lamp_equip_hot", "Equipment hot light."),
    ("lamp_nws_fail", "N W S fail light."),
    ("lamp_probe_heat", "Probe heat light."),
    ("lamp_fuel_oil_hot", "Fuel oil hot light."),
    ("lamp_radar_alt", "Radar altimeter light."),
    ("lamp_anti_skid", "Anti skid light."),
    ("lamp_cadc", "C A D C light."),
    ("lamp_inlet_icing", "Inlet icing light."),
    ("lamp_iff", "I F F light."),
    ("lamp_hook", "Hook light."),
    ("lamp_stores_config", "Stores config light."),
    ("lamp_overheat", "Overheat light."),
    ("lamp_nuclear", "Nuclear light."),
    ("lamp_obogs", "Obogs light."),
    ("lamp_atf_not_engaged", "A T F not engaged light."),
    ("lamp_cabin_press", "Cabin pressure light."),
    ("lamp_fwd_fuel_low", "Forward fuel low light."),
    ("lamp_aft_fuel_low", "Aft fuel low light."),
    ("alt_500", "Five hundred."),
    ("alt_250", "Two fifty."),
    ("alt_100", "One hundred."),
    ("alt_50", "Fifty."),
    ("alt_30", "Thirty."),
    ("alt_10", "Ten."),
    ("approach_fast", "Fast."),
    ("approach_slow", "Slow."),
    ("speedbrake", "Speed brake."),
    ("overspeed", "Overspeed."),
    ("gear_speed", "Gear speed."),
    ("bank_angle", "Bank angle."),
    ("flameout", "Flameout."),
    ("bingo_10min", "Ten minutes to bingo."),
    ("bingo_5min", "Five minutes to bingo."),
    ("guns", "Guns."),
    ("guns_empty", "Guns empty."),
    ("weapon_released", "Weapon away."),
    ("stores_released", "Stores jettisoned."),
    ("winchester", "Winchester."),
    ("rwr_lock", "Spike."),
    ("rwr_missile", "Missile launch."),
    ("chaff_low", "Low chaff."),
    ("chaff_out", "Out of chaff."),
    ("flare_low", "Low flares."),
    ("flare_out", "Out of flares."),
    // Traffic callouts are built from the contact (type, BRA, side); these ids are the
    // on/off switches and the fallback wording.
    ("traffic", "Traffic."),
    ("traffic_hostile", "Hostile traffic."),
    ("chatter_air", "Nice and quiet up here."),
    ("chatter_ground", "Engine is running. Ready when you are."),
];

#[cfg(test)]
pub fn is_known_id(id: &str) -> bool {
    DEFAULTS.iter().any(|(k, _)| *k == id)
}

pub struct Lines {
    table: HashMap<String, Vec<String>>,
    /// Callouts switched off with `"enabled": false`.
    disabled: HashSet<String>,
    /// Index of the line last used for each id.
    last: HashMap<String, usize>,
    rng: u64,
}

impl Lines {
    /// Load lines from `path`. Never fails: problems are reported on stderr and the
    /// built-in defaults are used instead.
    #[cfg(test)]
    pub fn load(path: &Path) -> Self {
        let parsed = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|s| Self::from_json(&s).map_err(|e| e.to_string()));
        match parsed {
            Ok(lines) => lines,
            Err(e) => {
                eprintln!("could not load lines from {}: {e}; using built-in lines", path.display());
                Self::empty()
            }
        }
    }

    /// Like `load`, but a missing or broken file is an error rather than a fallback.
    pub fn load_strict(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Only the built-in lines, every callout on.
    pub fn defaults() -> Self {
        Self::empty()
    }

    /// Take another set's lines and switches, keeping this one's random state.
    pub fn replace_with(&mut self, other: Lines) {
        self.table = other.table;
        self.disabled = other.disabled;
        self.last.clear();
    }

    /// Every callout with its switch and lines, in the form `lines.json` uses.
    pub fn to_json(&self) -> String {
        let map: std::collections::BTreeMap<String, serde_json::Value> = self
            .ids()
            .into_iter()
            .map(|id| {
                let lines = self
                    .table
                    .get(&id)
                    .filter(|v| !v.is_empty())
                    .cloned()
                    .unwrap_or_else(|| vec![default_line(&id)]);
                let entry = serde_json::json!({ "enabled": self.is_enabled(&id), "lines": lines });
                (id, entry)
            })
            .collect();
        serde_json::to_string_pretty(&map).unwrap_or_default()
    }

    /// Write every callout's switch and lines to `path`.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_json())
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let entries: HashMap<String, Entry> = serde_json::from_str(json)?;
        let disabled = entries.iter().filter(|(_, e)| !e.enabled()).map(|(id, _)| id.clone()).collect();
        let table = entries.into_iter().map(|(id, e)| (id, e.into_lines())).collect();
        Ok(Self { table, disabled, ..Self::empty() })
    }

    fn empty() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64);
        Self { table: HashMap::new(), disabled: HashSet::new(), last: HashMap::new(), rng: seed | 1 }
    }

    #[cfg(test)]
    fn with_seed(mut self, seed: u64) -> Self {
        self.rng = seed | 1;
        self
    }

    fn next_random(&mut self) -> u64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// False if this callout is switched off in `lines.json`.
    pub fn is_enabled(&self, id: &str) -> bool {
        !self.disabled.contains(id)
    }

    /// Switch a callout on or off while running (not saved back to the file).
    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        if enabled {
            self.disabled.remove(id);
        } else {
            self.disabled.insert(id.to_owned());
        }
    }

    /// Every callout id, from the file and the built-in defaults, sorted.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = DEFAULTS.iter().map(|(id, _)| (*id).to_owned()).collect();
        for id in self.table.keys() {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids.sort();
        ids
    }

    /// Pick a random line for `id`, never the one used last time (if there is a choice).
    pub fn pick(&mut self, id: &str) -> String {
        let count = self.table.get(id).map_or(0, |v| v.len());
        let index = match count {
            0 => return default_line(id),
            1 => 0,
            n => match self.last.get(id).copied() {
                // Choose among the other n-1 lines.
                Some(last) => {
                    let i = (self.next_random() % (n as u64 - 1)) as usize;
                    if i >= last { i + 1 } else { i }
                }
                None => (self.next_random() % n as u64) as usize,
            },
        };
        self.last.insert(id.to_owned(), index);
        self.table[id][index].clone()
    }
}

fn default_line(id: &str) -> String {
    DEFAULTS
        .iter()
        .find(|(k, _)| *k == id)
        .map_or_else(|| id.replace('_', " "), |(_, line)| (*line).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callouts_can_be_toggled_at_runtime_and_ids_are_listed() {
        let mut l = Lines::from_json(r#"{"x":{"enabled":false,"lines":["a"]},"gear":["g"]}"#).unwrap();
        assert!(!l.is_enabled("x"));
        l.set_enabled("x", true);
        assert!(l.is_enabled("x"));
        l.set_enabled("gear", false);
        assert!(!l.is_enabled("gear"));
        let ids = l.ids();
        assert!(ids.contains(&"x".to_owned()) && ids.contains(&"sink_rate".to_owned()));
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "sorted and without duplicates");
    }

    #[test]
    fn saved_lines_load_back_the_same() {
        let mut l = Lines::from_json(r#"{"x":{"enabled":false,"lines":["a","b"]},"gear":["g"]}"#).unwrap();
        l.set_enabled("guns", false);
        let mut back = Lines::from_json(&l.to_json()).unwrap();
        assert!(!back.is_enabled("x") && !back.is_enabled("guns") && back.is_enabled("gear"));
        assert_eq!(back.pick("gear"), "g");
        assert_eq!(back.pick("sink_rate"), "Sink rate.");
        assert!(["a", "b"].contains(&back.pick("x").as_str()));
    }

    #[test]
    fn picks_only_from_the_list_and_never_repeats_back_to_back() {
        let mut l = Lines::from_json(r#"{"x":["a","b","c"]}"#).unwrap().with_seed(42);
        let mut prev = String::new();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let line = l.pick("x");
            assert!(["a", "b", "c"].contains(&line.as_str()));
            assert_ne!(line, prev);
            seen.insert(line.clone());
            prev = line;
        }
        assert_eq!(seen.len(), 3, "all lines get used");
    }

    #[test]
    fn single_line_is_always_that_line() {
        let mut l = Lines::from_json(r#"{"x":["only"]}"#).unwrap();
        assert_eq!(l.pick("x"), "only");
        assert_eq!(l.pick("x"), "only");
    }

    #[test]
    fn falls_back_to_the_default_for_missing_or_empty_ids() {
        let mut l = Lines::from_json(r#"{"sink_rate":[]}"#).unwrap();
        assert_eq!(l.pick("sink_rate"), "Sink rate.");
        assert_eq!(l.pick("gear"), "Gear! Check gear.");
        assert_eq!(l.pick("some_new_thing"), "some new thing");
    }

    #[test]
    fn missing_or_broken_file_uses_defaults() {
        let mut l = Lines::load(Path::new("definitely/not/here.json"));
        assert_eq!(l.pick("over_g"), "Easy on the G.");
        assert!(Lines::from_json("{ not json").is_err());
    }

    #[test]
    fn callouts_can_be_switched_off_in_the_json() {
        let mut l = Lines::from_json(
            r#"{
                "guns": { "enabled": false, "lines": ["Guns."] },
                "sink_rate": { "enabled": true, "lines": ["Sink!"] },
                "over_g": { "lines": ["Easy."] },
                "gear": ["Gear!"]
            }"#,
        )
        .unwrap();
        assert!(!l.is_enabled("guns"));
        assert!(l.is_enabled("sink_rate"));
        assert!(l.is_enabled("over_g")); // "enabled" defaults to on
        assert!(l.is_enabled("gear")); // a plain list is always on
        assert!(l.is_enabled("not_mentioned"));
        assert_eq!(l.pick("sink_rate"), "Sink!");
        assert_eq!(l.pick("over_g"), "Easy.");
        assert_eq!(l.pick("gear"), "Gear!");
    }

    #[test]
    fn disabled_entry_without_lines_is_still_just_disabled() {
        let l = Lines::from_json(r#"{"guns": {"enabled": false}}"#).unwrap();
        assert!(!l.is_enabled("guns"));
    }

    #[test]
    fn shipped_file_covers_every_callout_and_has_no_typos() {
        let entries: HashMap<String, Entry> =
            serde_json::from_str(include_str!("../../supporting_files/lines/f16/lines.json")).unwrap();
        for (id, _) in DEFAULTS {
            let entry = entries.get(*id).unwrap_or_else(|| panic!("lines.json has no entry for {id}"));
            let Entry::Full { lines, .. } = entry else {
                panic!("{id} should use the object form so it has a switch");
            };
            assert!(lines.len() >= 3, "{id} should have a few alternatives");
            assert!(lines.iter().all(|l| !l.trim().is_empty()), "{id} has an empty line");
        }
        for id in entries.keys() {
            assert!(is_known_id(id), "lines.json has unknown id {id}");
        }
    }
}
