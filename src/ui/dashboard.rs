//! The dashboard's live data: readouts, warning lights, RWR and the log of what was said.

use eframe::egui::{self, RichText};

use super::theme::{AMBER, GREEN, RED};
use crate::dcs::shared::LogEntry;
use crate::dcs::telemetry::Telemetry;
use crate::utils::format::ago;
use crate::utils::units::{LB_PER_KG, M_TO_FT, MS_TO_FPM, MS_TO_KT};

/// A lamp above this value is lit.
const LAMP_LIT: f64 = 0.5;

/// A plain copy of a log entry, so drawing does not need the lock.
pub(super) struct Row {
    id: String,
    ago: String,
    text: String,
    urgent: bool,
    muted: bool,
}

pub(super) fn snapshot(e: &LogEntry) -> Row {
    Row { id: e.id.clone(), ago: ago(e.at.elapsed()), text: e.text.clone(), urgent: e.urgent, muted: e.muted }
}

/// Voice questions and answers are conversation, not events, so they get no age stamp.
fn is_voice(id: &str) -> bool {
    matches!(id, "you_asked" | "manual_answer")
}

pub(super) fn log_row(ui: &mut egui::Ui, r: &Row) {
    ui.horizontal_wrapped(|ui| {
        if !is_voice(&r.id) {
            ui.label(RichText::new(&r.ago).weak().monospace());
        }
        let mut text = RichText::new(&r.text);
        if r.urgent {
            text = text.color(RED);
        } else if r.muted {
            text = text.weak();
        }
        ui.label(text).on_hover_text(r.id.replace('_', " "));
        if r.muted {
            ui.label(RichText::new("(muted)").weak().small());
        }
    });
}

pub(super) fn readouts(ui: &mut egui::Ui, t: &Telemetry, connected: bool) {
    if !connected {
        ui.label(RichText::new("Start DCS and load into an F-16 to see live data.").weak());
        return;
    }
    egui::Grid::new("readouts").num_columns(6).spacing([24.0, 6.0]).show(ui, |ui| {
        stat(ui, "Altitude AGL", format!("{:.0} ft", t.alt_agl_m * M_TO_FT));
        stat(ui, "Airspeed", format!("{:.0} kt", t.ias_ms * MS_TO_KT));
        stat(ui, "Mach", format!("{:.2}", t.mach));
        ui.end_row();
        stat(ui, "AoA", format!("{:.1}°", t.aoa_deg));
        stat(ui, "G", format!("{:.1}", t.g));
        stat(ui, "Vertical speed", format!("{:.0} fpm", t.vvi_ms * MS_TO_FPM));
        ui.end_row();
        stat(ui, "Fuel", format!("{:.0} lb", t.fuel_internal * LB_PER_KG));
        stat(ui, "Gear", if t.gear > 0.5 { "down".into() } else { "up".into() });
        stat(ui, "Speed brake", format!("{:.0}%", t.speedbrake * 100.0));
        ui.end_row();
        stat(ui, "Gun", count(t.gun_rounds));
        stat(ui, "Weapons", count(t.weapons));
        stat(ui, "Chaff / flares", format!("{} / {}", count(t.chaff), count(t.flare)));
        ui.end_row();
    });

    ui.add_space(6.0);
    let lit = lit_lamps(t);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Warning lights").strong());
        if t.lamps.is_none() {
            ui.label(RichText::new("no data").weak());
        } else if lit.is_empty() {
            ui.label(RichText::new("all off").color(GREEN));
        }
        for name in lit {
            ui.label(RichText::new(name).color(AMBER).strong());
        }
    });
    if let Some(rwr) = t.rwr {
        if rwr.missile > 0.0 {
            ui.label(RichText::new("RWR: MISSILE LAUNCH").color(RED).strong());
        } else if rwr.lock > 0.0 {
            ui.label(RichText::new("RWR: locked").color(RED));
        } else if rwr.scan > 0.0 {
            ui.label(RichText::new(format!("RWR: {} scanning", rwr.scan)).color(AMBER));
        }
    }
}

fn stat(ui: &mut egui::Ui, label: &str, value: String) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).weak().small());
        ui.label(RichText::new(value).monospace().size(16.0));
    });
}

fn count(v: Option<f64>) -> String {
    v.map_or_else(|| "?".to_owned(), |n| format!("{n:.0}"))
}

/// The names of the lamps that are lit, sorted, spelled out ("stores config").
fn lit_lamps(t: &Telemetry) -> Vec<String> {
    let mut lit: Vec<String> = t
        .lamps
        .iter()
        .flatten()
        .filter(|(_, v)| **v > LAMP_LIT)
        .map(|(name, _)| name.replace('_', " "))
        .collect();
    lit.sort();
    lit
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn only_lit_lamps_are_listed_by_name() {
        let t = Telemetry {
            lamps: Some(HashMap::from([
                ("stores_config".to_owned(), 1.0),
                ("hook".to_owned(), 0.0),
                ("canopy".to_owned(), 0.9),
            ])),
            ..Default::default()
        };
        assert_eq!(lit_lamps(&t), ["canopy", "stores config"]);
        assert!(lit_lamps(&Telemetry::default()).is_empty());
    }

    #[test]
    fn missing_counts_show_a_question_mark() {
        assert_eq!(count(None), "?");
        assert_eq!(count(Some(510.0)), "510");
    }
}
