//! The callout panel: an on/off switch for every callout, grouped, with Save and Load for
//! the current aircraft's `lines.json`.

use eframe::egui::{self, RichText};

use super::App;
use super::theme::{GREEN, RED};

impl App {
    /// Save the callouts to the current aircraft's file, or load them back from it. The file
    /// is loaded by itself whenever DCS reports that aircraft.
    fn callout_file_row(&mut self, ui: &mut egui::Ui) {
        let profile = self.shared.status().profile.clone();
        let Some(dir) = profile else {
            ui.label(RichText::new("Each aircraft has its own callout file, loaded when you get in it.").weak().small());
            return;
        };
        let path = crate::ai::lines::path_for(&dir);
        ui.horizontal(|ui| {
            if ui.small_button("Save").on_hover_text(format!("Save to {}", path.display())).clicked() {
                self.callout_note = Some(match self.shared.lines().save(&path) {
                    Ok(()) => ("Saved".to_owned(), true),
                    Err(e) => (format!("Could not save: {e}"), false),
                });
            }
            if ui.small_button("Load").on_hover_text(format!("Load from {}", path.display())).clicked() {
                self.callout_note = Some(match crate::ai::lines::Lines::load_strict(&path) {
                    Ok(l) => {
                        self.shared.lines().replace_with(l);
                        self.ids = self.shared.lines().ids();
                        ("Loaded".to_owned(), true)
                    }
                    Err(e) => (format!("Could not load: {e}"), false),
                });
            }
            if let Some((m, ok)) = &self.callout_note {
                ui.label(RichText::new(m).color(if *ok { GREEN } else { RED }).small());
            }
        });
        ui.label(RichText::new(format!("File: lines/{dir}/lines.json. Unsaved changes are lost when the aircraft changes.")).weak().small());
    }

    pub(super) fn callout_list(&mut self, ui: &mut egui::Ui) {
        // A newly loaded aircraft file can bring its own callout ids.
        let profile = self.shared.status().profile.clone();
        if profile != self.ids_for {
            self.ids = self.shared.lines().ids();
            self.ids_for = profile;
            self.callout_note = None;
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Callouts").strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("filter").desired_width(120.0));
            let mut lines = self.shared.lines();
            if ui.small_button("All on").clicked() {
                for id in &self.ids {
                    lines.set_enabled(id, true);
                }
            }
            if ui.small_button("All off").clicked() {
                for id in &self.ids {
                    lines.set_enabled(id, false);
                }
            }
        });
        self.callout_file_row(ui);
        ui.separator();

        let filter = self.filter.trim().to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut lines = self.shared.lines();
            for group in GROUPS {
                let ids: Vec<&String> = self
                    .ids
                    .iter()
                    .filter(|id| group_of(id) == *group)
                    .filter(|id| filter.is_empty() || id.contains(&filter))
                    .collect();
                if ids.is_empty() {
                    continue;
                }
                let on_count = ids.iter().filter(|id| lines.is_enabled(id)).count();
                let header = format!("{group} ({on_count}/{})", ids.len());
                egui::CollapsingHeader::new(RichText::new(header).strong())
                    .id_salt(group)
                    .open(if filter.is_empty() { None } else { Some(true) })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button("All on").clicked() {
                                ids.iter().for_each(|id| lines.set_enabled(id, true));
                            }
                            if ui.small_button("All off").clicked() {
                                ids.iter().for_each(|id| lines.set_enabled(id, false));
                            }
                        });
                        for id in &ids {
                            let mut on = lines.is_enabled(id);
                            if ui.checkbox(&mut on, id.replace('_', " ")).changed() {
                                lines.set_enabled(id, on);
                            }
                        }
                    });
            }
        });
    }
}

/// Callout groups, in the order they are listed.
const GROUPS: &[&str] = &[
    "Landing",
    "Flight",
    "Fuel",
    "Warning lights",
    "Weapons",
    "Threats",
    "Countermeasures",
    "Traffic",
    "Chatter",
    "Other",
];

/// Which group a callout belongs to.
fn group_of(id: &str) -> &'static str {
    match id {
        "gear" | "speedbrake" => "Landing",
        "motion_start" | "sink_rate" | "pull_up" | "over_g" | "high_aoa" | "overspeed" | "gear_speed" | "bank_angle"
        | "flameout" => "Flight",
        "guns" | "guns_empty" | "weapon_released" | "stores_released" | "winchester" => "Weapons",
        _ if id.starts_with("alt_") || id.starts_with("approach_") => "Landing",
        _ if id.starts_with("bingo") => "Fuel",
        _ if id.starts_with("lamp_") => "Warning lights",
        _ if id.starts_with("rwr_") => "Threats",
        _ if id.starts_with("chaff") || id.starts_with("flare") => "Countermeasures",
        _ if id.starts_with("traffic") => "Traffic",
        _ if id.starts_with("chatter") => "Chatter",
        _ => "Other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_callout_has_a_group_and_lamps_are_grouped() {
        assert_eq!(group_of("lamp_canopy"), "Warning lights");
        assert_eq!(group_of("alt_500"), "Landing");
        assert_eq!(group_of("gear_speed"), "Flight");
        assert_eq!(group_of("mystery"), "Other");
        assert!(GROUPS.contains(&group_of("traffic_hostile")));
    }
}
