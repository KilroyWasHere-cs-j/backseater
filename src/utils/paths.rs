//! Where the app's files live. `supporting_files/` (voices, models, manuals, lines, settings)
//! is looked for next to the program first, then in the folders above it (so
//! `target/release/backseater.exe` finds the repo's copy), and finally where it was built.
//! Set `BACKSEATER_HOME` to point somewhere else.

use std::path::PathBuf;
use std::sync::OnceLock;

/// The `supporting_files` folder.
pub fn supporting_files() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(find).clone()
}

fn find() -> PathBuf {
    if let Ok(home) = std::env::var("BACKSEATER_HOME") {
        let p = PathBuf::from(home);
        return if p.ends_with("supporting_files") { p } else { p.join("supporting_files") };
    }
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1).take(4) {
            let candidate = dir.join("supporting_files");
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("supporting_files")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_supporting_files_folder() {
        assert!(supporting_files().ends_with("supporting_files"));
    }
}
