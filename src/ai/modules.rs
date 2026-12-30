//! The modules (aircraft and others) whose manuals can be asked about. Each is a folder in
//! `supporting_files/module_docs/`; drop in a new folder of PDFs or HTML and it appears in the
//! selector. A module needs no telemetry or callouts of its own: it only needs manuals.
//!
//! Optional: a one-line `name.txt` in the folder sets the name shown in the selector.

use super::manual::docs_root;
use crate::dcs::aircraft::AircraftType;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    /// The folder name, e.g. `f16`.
    pub id: String,
    /// What the selector shows and the prompt calls it, e.g. `F-16C Viper`.
    pub name: String,
}

/// Every folder under `module_docs` that holds at least one PDF or HTML file.
pub fn list() -> Vec<Module> {
    let mut found: Vec<Module> = std::fs::read_dir(docs_root())
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir() && super::manual::has_documents(p))
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .filter(|id| !id.starts_with('.'))
        .map(|id| Module { name: display_name(&id), id })
        .collect();
    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    found
}

/// [`list`], re-read at most every two seconds, for code that asks often.
pub fn cached() -> Vec<Module> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, Vec<Module>)>> = Mutex::new(None);
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match &*guard {
        Some((at, mods)) if at.elapsed() < Duration::from_secs(2) => mods.clone(),
        _ => {
            let mods = list();
            *guard = Some((Instant::now(), mods.clone()));
            mods
        }
    }
}

/// The name for a folder: `name.txt` if present, a known name, or the folder name tidied up.
pub fn display_name(id: &str) -> String {
    if let Ok(text) = std::fs::read_to_string(docs_root().join(id).join("name.txt")) {
        if let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
            return line.to_owned();
        }
    }
    match id {
        "f16" => "F-16C Viper".into(),
        "c130j" => "C-130J Hercules".into(),
        "a10c" => "A-10C Thunderbolt II".into(),
        "ah64d" => "AH-64D Apache".into(),
        "f104" => "F-104 Starfighter".into(),
        "f100d" => "F-100D Super Sabre".into(),
        "ch47f" => "CH-47F Chinook".into(),
        "p47d" => "P-47D Thunderbolt".into(),
        "f4u1d" => "F4U-1D Corsair".into(),
        "spitfire" => "Spitfire LF Mk IX".into(),
        "f5e" => "F-5E Tiger II".into(),
        "mig29" => "MiG-29A Fulcrum".into(),
        "mi24p" => "Mi-24P Hind".into(),
        "uh1h" => "UH-1H Huey".into(),
        _ => tidy(id),
    }
}

/// `fa18c_hornet` -> `FA18C Hornet`: short words and words with digits are names, others are capitalised.
fn tidy(id: &str) -> String {
    id.split(|c: char| c == '_' || c == '-' || c == ' ')
        .filter(|w| !w.is_empty())
        .map(|w| {
            if w.len() <= 3 || w.chars().any(|c| c.is_ascii_digit()) {
                w.to_uppercase()
            } else {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Which module goes with the aircraft DCS reports (`F-16C_50`, `FA-18C_hornet`...), if any.
/// The aircraft with callouts are known; any other folder matches when its name is the start of
/// the DCS name once punctuation is ignored (`fa18c` for `FA-18C_hornet`).
pub fn detect(dcs_name: &str, modules: &[Module]) -> Option<String> {
    if let Some(dir) = AircraftType::from_dcs_name(dcs_name).docs_dir() {
        return Some(dir.to_owned());
    }
    let squash = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    let dcs = squash(dcs_name);
    modules
        .iter()
        .filter(|m| squash(&m.id).len() >= 3 && dcs.starts_with(&squash(&m.id)))
        .max_by_key(|m| m.id.len())
        .map(|m| m.id.clone())
}

fn choice_path() -> std::path::PathBuf {
    crate::utils::paths::supporting_files().join("module.json")
}

/// The module the user picked in the selector, or `None` for "follow DCS".
pub fn load_choice() -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(choice_path()).ok()?).ok()?;
    v["module"].as_str().map(str::to_owned)
}

pub fn save_choice(choice: Option<&str>) {
    let json = serde_json::json!({ "module": choice });
    if let Ok(text) = serde_json::to_string_pretty(&json) {
        let _ = std::fs::write(choice_path(), text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str) -> Module {
        Module { id: id.into(), name: tidy(id) }
    }

    #[test]
    fn folder_names_are_tidied() {
        assert_eq!(tidy("fa18c_hornet"), "FA18C Hornet");
        assert_eq!(tidy("ah-64d"), "AH 64D");
        assert_eq!(tidy("spitfire"), "Spitfire");
    }

    #[test]
    fn dcs_names_find_their_module() {
        let mods = [m("f16"), m("c130j"), m("fa18c"), m("a10c_ii")];
        assert_eq!(detect("F-16C_50", &mods).as_deref(), Some("f16"));
        assert_eq!(detect("C-130J-30", &mods).as_deref(), Some("c130j"));
        assert_eq!(detect("FA-18C_hornet", &mods).as_deref(), Some("fa18c"));
        assert_eq!(detect("A-10C_2", &mods).as_deref(), None);
        assert_eq!(detect("Su-25T", &mods), None);
        let more = [m("ch47f"), m("p47d"), m("f4u1d"), m("spitfire"), m("f5e"), m("mig29"), m("mi24p"), m("uh1h"), m("f104")];
        for (dcs, id) in [("CH-47Fbl1", "ch47f"), ("P-47D-30", "p47d"), ("F4U-1D", "f4u1d"), ("SpitfireLFMkIX", "spitfire"), ("F-5E-3", "f5e"), ("MiG-29A", "mig29"), ("MiG-29S", "mig29"), ("Mi-24P", "mi24p"), ("UH-1H", "uh1h"), ("F-104C", "f104")] {
            assert_eq!(detect(dcs, &more).as_deref(), Some(id), "{dcs}");
        }
    }

    #[test]
    fn the_real_folders_are_listed() {
        // The repo's own manuals, when present on this machine.
        for module in list() {
            assert!(!module.name.is_empty());
        }
    }
}
