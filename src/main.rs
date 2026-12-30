// In release builds on Windows, run as a plain window with no console behind it.
#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

use std::sync::Arc;
use std::thread;

use crate::dcs::shared::Shared;
use crate::dcs::trunk_wizard::monitor;

mod ai;
mod config;
mod help_ui;
mod paths;
mod settings_ui;
mod shortcut;
mod dcs;
mod ui;

fn main() -> eframe::Result {
    let shared = Arc::new(Shared::new());

    // Watching DCS and speaking runs in the background; the window shows what it does.
    let worker = Arc::clone(&shared);
    thread::spawn(move || {
        if let Err(e) = monitor(Arc::clone(&worker)) {
            eprintln!("monitor stopped: {e}");
            worker.status().error.get_or_insert(format!("Monitor stopped: {e}"));
        }
    });

    ui::run(shared)
}
