//! The backseater's spoken lines.
//!
//! `supporting_files/lines/f16/lines.json` maps each callout id to a list of
//! alternative lines, and one is picked at random each time so the backseater
//! doesn't repeat itself. The same line is never picked twice in a row for an id.
//! If the file is missing or broken, or an id has no lines, a built-in default is used.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where the shipped lines live.
pub fn default_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("supporting_files")
        .join("lines")
        .join("f16")
        .join("lines.json")
}

/// Every callout id, with the line used when `lines.json` has nothing for it.
pub const DEFAULTS: [(&str, &str); 15] = [
    ("motion_start", "Let's do this... try not to get us killed."),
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
];

#[cfg(test)]
pub fn is_known_id(id: &str) -> bool {
    DEFAULTS.iter().any(|(k, _)| *k == id)
}

pub struct Lines {
    table: HashMap<String, Vec<String>>,
    /// Index of the line last used for each id.
    last: HashMap<String, usize>,
    rng: u64,
}

impl Lines {
    /// Load lines from `path`. Never fails: problems are reported on stderr and the
    /// built-in defaults are used instead.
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

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let table: HashMap<String, Vec<String>> = serde_json::from_str(json)?;
        Ok(Self { table, ..Self::empty() })
    }

    fn empty() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64);
        Self { table: HashMap::new(), last: HashMap::new(), rng: seed | 1 }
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
    fn shipped_file_covers_every_callout_and_has_no_typos() {
        let table: HashMap<String, Vec<String>> =
            serde_json::from_str(include_str!("../../supporting_files/lines/f16/lines.json")).unwrap();
        for (id, _) in DEFAULTS {
            let lines = table.get(id).unwrap_or_else(|| panic!("lines.json has no entry for {id}"));
            assert!(lines.len() >= 3, "{id} should have a few alternatives");
            assert!(lines.iter().all(|l| !l.trim().is_empty()), "{id} has an empty line");
        }
        for id in table.keys() {
            assert!(is_known_id(id), "lines.json has unknown id {id}");
        }
    }
}
