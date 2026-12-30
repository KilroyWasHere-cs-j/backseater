//! The backseater's window: connection status, a mute switch and the pages. Each page lives
//! in its own module:
//! - `dashboard` live readouts, warning lights and the log of what was said
//! - `voice` the push-to-talk and manual controls
//! - `callouts` the on/off switch for every callout
//! - `settings` and `help` the other two tabs

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{self, RichText};

use crate::dcs::shared::Shared;

mod callouts;
mod dashboard;
mod help;
mod settings;
mod theme;
mod voice;

use help::HelpPage;
use settings::SettingsPage;
use dashboard::{log_row, readouts, snapshot};
use theme::{GREEN, GREY, RED};

/// Show the window until it is closed.
pub fn run(shared: Arc<Shared>) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Backseater")
            .with_icon(egui::IconData { rgba: include_bytes!("../../supporting_files/icon64.rgba").to_vec(), width: 64, height: 64 })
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

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Dashboard,
    Settings,
    Help,
}

struct App {
    page: Page,
    settings: SettingsPage,
    help: HelpPage,
    shared: Arc<Shared>,
    /// Every callout id, sorted. Fixed once the window opens.
    ids: Vec<String>,
    filter: String,
    /// The aircraft the ids were read for; they are read again when it changes.
    ids_for: Option<String>,
    /// Result of the last callout save or load.
    callout_note: Option<(String, bool)>,
}

impl App {
    fn new(shared: Arc<Shared>) -> Self {
        let ids = shared.lines().ids();
        let ids_for = shared.status().profile.clone();
        Self {
            page: Page::Dashboard,
            settings: SettingsPage::new(),
            help: HelpPage::new(),
            shared,
            ids,
            filter: String::new(),
            ids_for,
            callout_note: None,
        }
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
                ui.selectable_value(&mut self.page, Page::Dashboard, "Dashboard");
                ui.selectable_value(&mut self.page, Page::Settings, "Settings");
                ui.selectable_value(&mut self.page, Page::Help, "Help");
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

        if self.page == Page::Help {
            egui::CentralPanel::default().show(ui, |ui| self.help.show(ui));
            return;
        }

        if self.page == Page::Settings {
            egui::CentralPanel::default().show(ui, |ui| {
                let shared = Arc::clone(&self.shared);
                self.settings.show(ui, &shared);
            });
            return;
        }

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


