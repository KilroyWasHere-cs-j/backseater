//! The Settings page: every value in `settings.json`, editable, with help text. The page
//! is built from the settings themselves, so a new setting shows up here automatically.

use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;

use eframe::egui::{self, Color32, RichText};
use serde_json::{Value, json};

use crate::utils::config::{self, HELP, SECTIONS, Settings};
use crate::dcs::ptt::{self, Binding};
use crate::dcs::shared::{Shared, VoiceState};

const RED: Color32 = Color32::from_rgb(235, 90, 80);
const GREEN: Color32 = Color32::from_rgb(80, 200, 120);

pub struct SettingsPage {
    /// What is shown in the fields; becomes the settings when applied.
    draft: Value,
    /// What was last applied or loaded, to tell whether there are unsaved edits.
    applied: Value,
    message: Option<(String, bool)>,
    /// The aircraft whose settings are shown; they are read again when it changes.
    shown_profile: Option<String>,
    /// Result of the last shortcut or pin request, filled in by a background thread.
    launcher: Arc<Mutex<Option<crate::utils::shortcut::Outcome>>>,
    launcher_message: Option<(String, bool)>,
    launcher_busy: bool,
}

impl SettingsPage {
    pub fn new() -> Self {
        let v = to_value(&config::get());
        Self {
            draft: v.clone(),
            applied: v,
            message: None,
            shown_profile: config::profile(),
            launcher: Arc::new(Mutex::new(None)),
            launcher_message: None,
            launcher_busy: false,
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, shared: &Arc<Shared>) {
        // An aircraft's file is loaded by itself when DCS reports it; show what was loaded.
        let profile = config::profile();
        if profile != self.shown_profile {
            self.shown_profile = profile.clone();
            self.refresh();
        }
        let dirty = self.draft != self.applied;
        ui.horizontal(|ui| {
            if ui.add_enabled(dirty, egui::Button::new("Apply and save")).clicked() {
                self.apply();
            }
            if ui.button("Load from file").on_hover_text("Discard edits and read the file again").clicked() {
                config::reload();
                self.refresh();
                self.message = Some(("Loaded".into(), true));
            }
            if ui
                .button("Save as default")
                .on_hover_text("Also save these as the shared settings, used by aircraft with no file of their own")
                .clicked()
            {
                self.save_default();
            }
            if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                self.draft = self.applied.clone();
                self.message = None;
            }
            if ui.button("Reset all to defaults").clicked() {
                self.draft = to_value(&Settings::default());
                self.message = None;
            }
            if dirty {
                ui.label(RichText::new("unsaved changes").color(RED));
            }
            if let Some((m, ok)) = &self.message {
                ui.label(RichText::new(m).color(if *ok { GREEN } else { RED }));
            }
        });
        let file = config::active_path();
        let whose = match &profile {
            Some(dir) if file.exists() => format!("Settings for {dir}"),
            Some(dir) => format!("Settings for {dir} (no file yet, using the shared settings until you save)"),
            None => "Shared settings".to_owned(),
        };
        ui.label(
            RichText::new(format!("{whose}. Saved in {}. Changes apply immediately unless the help says restart.", file.display()))
                .weak()
                .small(),
        );
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            push_to_talk(ui, shared);
            self.launcher_row(ui);
            for (sec, title) in SECTIONS {
                egui::CollapsingHeader::new(RichText::new(*title).strong()).id_salt(sec).show(ui, |ui| {
                    egui::Grid::new(*sec).num_columns(3).spacing([16.0, 6.0]).show(ui, |ui| {
                        let prefix = format!("{sec}.");
                        for (path, help) in HELP.iter().filter(|(p, _)| p.starts_with(&prefix)) {
                            let key = &path[prefix.len()..];
                            if let Some(value) = self.draft.get_mut(*sec).and_then(|s| s.get_mut(key)) {
                                field(ui, key, value, help);
                            }
                        }
                    });
                });
            }
        });
    }

    /// Desktop shortcut and taskbar pin buttons. The work runs on a thread so the window stays responsive.
    fn launcher_row(&mut self, ui: &mut egui::Ui) {
        if let Some(done) = self.launcher.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.launcher_message = Some((done.message, done.ok));
            self.launcher_busy = false;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Launcher").strong());
            let idle = !self.launcher_busy;
            let shortcut = ui.add_enabled(idle, egui::Button::new("Create desktop shortcut").small()).clicked();
            if shortcut {
                self.launcher_busy = true;
                self.launcher_message = None;
                let slot = Arc::clone(&self.launcher);
                std::thread::spawn(move || {
                    let outcome = crate::utils::shortcut::create_desktop_shortcut();
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
                });
            }
            if self.launcher_busy {
                ui.label(RichText::new("working…").weak());
            }
        });
        if let Some((m, ok)) = &self.launcher_message {
            ui.label(RichText::new(m).color(if *ok { GREEN } else { RED }).small());
        }
        ui.add_space(4.0);
    }

    /// Show the settings now in force, dropping any unsaved edits.
    fn refresh(&mut self) {
        let v = to_value(&config::get());
        self.draft = v.clone();
        self.applied = v;
    }

    fn save_default(&mut self) {
        self.apply();
        if matches!(self.message, Some((_, false))) {
            return;
        }
        self.message = Some(match config::save_default(&config::get()) {
            Ok(()) => ("Saved, and as the default".into(), true),
            Err(e) => (format!("Could not save: {e}"), false),
        });
    }

    fn apply(&mut self) {
        match serde_json::from_value::<Settings>(self.draft.clone()) {
            Ok(s) => match config::set(s) {
                Ok(()) => {
                    self.applied = self.draft.clone();
                    self.message = Some(("Saved".into(), true));
                }
                Err(e) => self.message = Some((format!("Could not save: {e}"), false)),
            },
            Err(e) => self.message = Some((format!("Not valid: {e}"), false)),
        }
    }
}

fn to_value(s: &Settings) -> Value {
    serde_json::to_value(s).unwrap_or(Value::Null)
}

/// The push-to-talk binding lives in its own file, so it has its own row.
fn push_to_talk(ui: &mut egui::Ui, shared: &Arc<Shared>) {
    let (binding, voice) = {
        let s = shared.status();
        (s.ptt, s.voice)
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Push-to-talk").strong());
        ui.label(if voice == VoiceState::Binding {
            "press a key or HOTAS button… (Esc cancels)".to_owned()
        } else {
            binding.to_string()
        });
        let idle = voice == VoiceState::Idle;
        if ui.add_enabled(idle, egui::Button::new("Change…").small()).clicked() {
            shared.bind_requested.store(true, Ordering::Relaxed);
        }
        if ui.add_enabled(idle, egui::Button::new("Reset").small()).clicked() {
            shared.status().ptt = Binding::default();
            ptt::save(Binding::default());
        }
    });
    ui.add_space(4.0);
}

/// One row: name, an editor for the value (with its unit), and the help text.
fn field(ui: &mut egui::Ui, key: &str, value: &mut Value, help: &str) {
    let (label, unit) = split_unit(key);
    ui.label(label);
    ui.horizontal(|ui| {
        match value {
            Value::Bool(b) => {
                ui.checkbox(b, "");
            }
            Value::String(s) => {
                ui.add(egui::TextEdit::singleline(s).desired_width(150.0));
            }
            Value::Number(n) if n.is_f64() => {
                let mut x = n.as_f64().unwrap_or(0.0);
                let speed = (x.abs() * 0.005).max(0.01);
                if ui.add(egui::DragValue::new(&mut x).speed(speed).max_decimals(3)).changed() {
                    *value = json!(x);
                }
            }
            Value::Number(n) => {
                let mut x = n.as_i64().unwrap_or(0);
                if ui.add(egui::DragValue::new(&mut x).speed(1.0)).changed() {
                    *value = json!(x);
                }
            }
            _ => {
                ui.label("(not editable here)");
            }
        }
        if !unit.is_empty() {
            ui.label(RichText::new(unit).weak());
        }
    });
    ui.label(RichText::new(help).weak().small());
    ui.end_row();
}

/// "bingo_lb" -> ("bingo", "lb"); "descent_fpm" -> ("descent", "fpm"). Underscores become spaces.
fn split_unit(key: &str) -> (String, &'static str) {
    const UNITS: &[(&str, &str)] = &[
        ("_fpm_per_ft", "fpm/ft"),
        ("_lb_min", "lb/min"),
        ("_lb", "lb"),
        ("_fpm", "fpm"),
        ("_minutes", "min"),
        ("_chars", "chars"),
        ("_deg", "°"),
        ("_ft", "ft"),
        ("_kt", "kt"),
        ("_nm", "nm"),
        ("_ms", "ms"),
        ("_s", "s"),
    ];
    for (suffix, unit) in UNITS {
        if let Some(stem) = key.strip_suffix(suffix) {
            return (stem.replace('_', " "), unit);
        }
    }
    (key.replace('_', " "), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_split_from_names() {
        assert_eq!(split_unit("bingo_lb"), ("bingo".to_owned(), "lb"));
        assert_eq!(split_unit("min_rate_lb_min"), ("min rate".to_owned(), "lb/min"));
        assert_eq!(split_unit("descent_fpm"), ("descent".to_owned(), "fpm"));
        assert_eq!(split_unit("poll_ms"), ("poll".to_owned(), "ms"));
        assert_eq!(split_unit("radio"), ("radio".to_owned(), ""));
    }

    #[test]
    fn every_setting_appears_on_the_page() {
        let v = to_value(&Settings::default());
        for (sec, _) in SECTIONS {
            for key in v[sec].as_object().unwrap().keys() {
                let path = format!("{sec}.{key}");
                assert!(HELP.iter().any(|(p, _)| *p == path), "{path} would not be shown");
            }
        }
    }

    #[test]
    fn a_bad_edit_is_rejected_not_applied() {
        let mut page = SettingsPage::new();
        page.draft["fuel"]["bingo_lb"] = json!("lots");
        page.apply();
        assert!(matches!(page.message, Some((_, false))));
    }
}
