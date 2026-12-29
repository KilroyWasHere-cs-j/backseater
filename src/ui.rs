//! The backseater's window: connection status, live readouts, warning lights, a log of
//! what was said, a mute switch and an on/off switch for every callout.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{self, Color32, RichText};

use crate::dcs::shared::{LogEntry, Shared, VoiceState};
use crate::dcs::telemetry::Telemetry;

const M_TO_FT: f64 = 3.28084;
const MS_TO_KT: f64 = 1.943_844;
const MS_TO_FPM: f64 = 196.85;
/// A lamp above this value is lit.
const LAMP_LIT: f64 = 0.5;

const GREEN: Color32 = Color32::from_rgb(80, 200, 120);
const RED: Color32 = Color32::from_rgb(235, 90, 80);
const AMBER: Color32 = Color32::from_rgb(240, 180, 60);
const GREY: Color32 = Color32::from_gray(140);

/// Show the window until it is closed.
pub fn run(shared: Arc<Shared>) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Backseater")
            .with_inner_size([900.0, 600.0])
            .with_min_inner_size([640.0, 380.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Backseater",
        options,
        Box::new(|_cc| Ok(Box::new(App::new(shared)))),
    )
}

struct App {
    shared: Arc<Shared>,
    /// Every callout id, sorted. Fixed once the window opens.
    ids: Vec<String>,
    filter: String,
}

impl App {
    fn new(shared: Arc<Shared>) -> Self {
        let ids = shared.lines().ids();
        Self { shared, ids, filter: String::new() }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // The monitor thread updates the data twice a second.
        ui.ctx().request_repaint_after(Duration::from_millis(250));

        // Copy what we need so the lock is not held while drawing.
        let (connected, error, t, log, voice, voice_note) = {
            let s = self.shared.status();
            (
                s.connected,
                s.error.clone(),
                s.telemetry.clone(),
                s.log.iter().rev().map(snapshot).collect::<Vec<_>>(),
                s.voice,
                s.voice_note.clone(),
            )
        };

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("Backseater");
                ui.separator();
                let (colour, text) = if connected { (GREEN, "DCS connected") } else { (GREY, "Waiting for DCS") };
                ui.label(RichText::new("●").color(colour));
                ui.label(text);
                if connected {
                    ui.label(RichText::new(t.aircraft.as_deref().unwrap_or("unknown aircraft")).weak());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut muted = self.shared.muted.load(Ordering::Relaxed);
                    if ui.checkbox(&mut muted, "Mute").changed() {
                        self.shared.muted.store(muted, Ordering::Relaxed);
                    }
                });
            });
            if let Some(e) = &error {
                ui.label(RichText::new(e).color(RED));
            }
            ui.add_space(4.0);
        });

        egui::Panel::right("callouts").default_size(280.0).show(ui, |ui| {
            self.callout_list(ui);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            readouts(ui, &t, connected);
            ui.add_space(8.0);
            ui.separator();
            self.voice_row(ui, voice, &voice_note);
            ui.separator();
            ui.label(RichText::new("What the backseater said").strong());
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if log.is_empty() {
                    ui.label(RichText::new("Nothing yet. Go fly something.").weak());
                }
                for e in &log {
                    log_row(ui, e);
                }
            });
        });
    }
}

impl App {
    /// Ask-the-manual controls: a hold-to-talk button and what the feature is doing.
    fn voice_row(&self, ui: &mut egui::Ui, voice: VoiceState, note: &Option<String>) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Ask the manual").strong());
            let busy = voice != VoiceState::Idle && voice != VoiceState::Listening;
            let label = if voice == VoiceState::Listening { "Listening…" } else { "Hold to talk" };
            let button = ui.add_enabled(!busy, egui::Button::new(label));
            self.shared.ptt_button.store(button.is_pointer_button_down_on(), Ordering::Relaxed);
            let (colour, status) = match voice {
                VoiceState::Idle => (GREY, "or hold Scroll Lock"),
                VoiceState::Indexing => (AMBER, "reading the manual…"),
                VoiceState::Listening => (RED, "go ahead"),
                VoiceState::Transcribing => (AMBER, "transcribing…"),
                VoiceState::Thinking => (AMBER, "looking it up…"),
            };
            ui.label(RichText::new(status).color(colour));
        });
        if let Some(n) = note {
            ui.label(RichText::new(n).weak().small());
        }
    }

    fn callout_list(&mut self, ui: &mut egui::Ui) {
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
        ui.label(RichText::new("Changes last until you close the app. Edit lines.json to keep them.").weak().small());
        ui.separator();

        let filter = self.filter.trim().to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut lines = self.shared.lines();
            for id in self.ids.iter().filter(|id| filter.is_empty() || id.contains(&filter)) {
                let mut on = lines.is_enabled(id);
                if ui.checkbox(&mut on, id.replace('_', " ")).changed() {
                    lines.set_enabled(id, on);
                }
            }
        });
    }
}

/// A plain copy of a log entry, so drawing does not need the lock.
struct Row {
    id: String,
    ago: String,
    text: String,
    urgent: bool,
    muted: bool,
}

fn snapshot(e: &LogEntry) -> Row {
    Row { id: e.id.clone(), ago: ago(e.at.elapsed()), text: e.text.clone(), urgent: e.urgent, muted: e.muted }
}

fn log_row(ui: &mut egui::Ui, r: &Row) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&r.ago).weak().monospace());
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

fn readouts(ui: &mut egui::Ui, t: &Telemetry, connected: bool) {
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
        stat(ui, "Fuel", format!("{:.0} kg", t.fuel_internal));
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

/// "12s", "3m 05s" or "1h 02m".
fn ago(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, (s % 3600) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn ages_are_short_and_readable() {
        assert_eq!(ago(Duration::from_secs(7)), "7s");
        assert_eq!(ago(Duration::from_secs(185)), "3m 05s");
        assert_eq!(ago(Duration::from_secs(3725)), "1h 02m");
    }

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
