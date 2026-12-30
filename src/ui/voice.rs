//! The "Ask the manual" controls on the dashboard: push-to-talk, the manual picker and the
//! state of the voice feature.

use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText};

use super::App;
use super::theme::{AMBER, GREY, RED};
use crate::dcs::ptt::{self, Binding};
use crate::dcs::shared::VoiceState;

impl App {
    /// Ask-the-manual controls: the push-to-talk binding and what the feature is doing.
    pub(super) fn voice_row(&self, ui: &mut egui::Ui, voice: VoiceState, note: &Option<String>) {
        let binding = self.shared.status().ptt;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Ask the manual").strong());
            let idle = voice == VoiceState::Idle;
            let (colour, status) = match voice {
                VoiceState::Idle => (GREY, format!("hold {binding} to talk")),
                VoiceState::Indexing => (AMBER, "reading the manual…".into()),
                VoiceState::Listening => (RED, "listening… release when done".into()),
                VoiceState::Transcribing => (AMBER, "transcribing…".into()),
                VoiceState::Thinking => (AMBER, "looking it up…".into()),
                VoiceState::Binding => (AMBER, "press a key or HOTAS button… (Esc cancels)".into()),
            };
            ui.label(RichText::new(status).color(colour));
            if ui.add_enabled(idle, egui::Button::new("Change…").small()).clicked() {
                self.shared.bind_requested.store(true, Ordering::Relaxed);
            }
            if ui.add_enabled(idle, egui::Button::new("Reset").small()).clicked() {
                let default = Binding::default();
                self.shared.status().ptt = default;
                ptt::save(default);
            }
        });
        self.module_row(ui);
        if let Some(n) = note {
            ui.label(RichText::new(n).weak().small());
        }
    }

    /// Which manual to ask about: follow DCS, or pick any module that has manuals.
    fn module_row(&self, ui: &mut egui::Ui) {
        let (choice, active) = {
            let s = self.shared.status();
            (s.module_choice.clone(), s.module_active.clone())
        };
        let modules = crate::ai::modules::cached();
        let name_of = |id: &str| modules.iter().find(|m| m.id == id).map(|m| m.name.clone()).unwrap_or_else(|| id.to_owned());
        let shown = match (&choice, &active) {
            (Some(id), _) => name_of(id),
            (None, Some(id)) => format!("Auto: {}", name_of(id)),
            (None, None) => "Auto (follows DCS)".to_owned(),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label("Manual");
            let mut picked = None;
            egui::ComboBox::from_id_salt("module").selected_text(shown).width(220.0).show_ui(ui, |ui| {
                if ui.selectable_label(choice.is_none(), "Auto (follows DCS)").clicked() {
                    picked = Some(None);
                }
                for m in &modules {
                    if ui.selectable_label(choice.as_deref() == Some(m.id.as_str()), &m.name).clicked() {
                        picked = Some(Some(m.id.clone()));
                    }
                }
            });
            if let Some(new) = picked {
                crate::ai::modules::save_choice(new.as_deref());
                self.shared.status().module_choice = new;
            }
            if ui.small_button("New conversation").on_hover_text("Forget the earlier questions. You can also say \"start over\".").clicked() {
                self.shared.reset_conversation.store(true, Ordering::Relaxed);
            }
            if modules.is_empty() {
                ui.label(RichText::new("no manuals found in supporting_files/module_docs").weak().small());
            }
        });
    }
}
