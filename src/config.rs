//! Every tunable number and name, in one place. They live in `supporting_files/settings.json`,
//! can be edited in the window's Settings page, and take effect straight away unless the
//! help text says a restart is needed. Anything missing from the file keeps its default.
//!
//! Distances are in feet, speeds in knots, fuel in kg and times in seconds unless the name
//! says otherwise; the unit is part of the field name (`_ft`, `_kt`, `_kg`, `_s`, `_deg`).

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

macro_rules! settings {
    ($( $sec:ident : $Type:ident, $title:literal {
        $( $f:ident : $t:ty = $d:expr, $help:literal; )*
    } )*) => {
        $(
            #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
            #[serde(default)]
            pub struct $Type { $( pub $f: $t, )* }
            impl Default for $Type {
                fn default() -> Self { Self { $( $f: $d, )* } }
            }
        )*

        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Settings { $( pub $sec: $Type, )* }

        /// Sections in display order: key and title.
        pub const SECTIONS: &[(&str, &str)] = &[ $( (stringify!($sec), $title), )* ];
        /// Help text for every setting, by `section.field`.
        pub const HELP: &[(&str, &str)] = &[
            $( $( (concat!(stringify!($sec), ".", stringify!($f)), $help), )* )*
        ];
    };
}

settings! {
    sink: Sink, "Sink rate and pull up" {
        min_agl_ft: f64 = 15.0, "Below this height above ground you are on the runway or flaring, so no sink calls.";
        max_sink_agl_ft: f64 = 2500.0, "Above this height a high descent rate is normal, so no sink calls.";
        base_fpm: f64 = 1500.0, "Descent rate that triggers 'sink rate' right at the ground.";
        slope_fpm_per_ft: f64 = 1.4, "How much more descent rate is allowed per foot of height.";
        pull_up_factor: f64 = 1.5, "'Pull up' once the descent rate is this many times the 'sink rate' limit.";
        sink_repeat_s: f64 = 3.0, "Seconds between repeated 'sink rate' calls.";
        pull_up_repeat_s: f64 = 1.5, "Seconds between repeated 'pull up' calls.";
    }
    flight: Flight, "Flight limits" {
        airborne_agl_ft: f64 = 50.0, "Only count the aircraft as flying above this height, so taxiing never trips checks.";
        over_g: f64 = 8.5, "G above which you get an over-G call.";
        over_g_repeat_s: f64 = 5.0, "Seconds between repeated over-G calls.";
        high_aoa_deg: f64 = 20.0, "Angle of attack above which you get a high AoA call.";
        high_aoa_repeat_s: f64 = 4.0, "Seconds between repeated high AoA calls.";
        overspeed_kt: f64 = 750.0, "Indicated airspeed above which you get an overspeed call.";
        overspeed_mach: f64 = 2.0, "Mach above which you get an overspeed call.";
        overspeed_repeat_s: f64 = 5.0, "Seconds between repeated overspeed and gear-speed calls.";
        gear_limit_kt: f64 = 300.0, "Gear extended (or moving) faster than this gets a gear-speed call.";
        bank_limit_deg: f64 = 65.0, "Bank angle beyond which, low and sinking, you get a bank angle call.";
        bank_min_agl_ft: f64 = 50.0, "Bank angle calls only above this height.";
        bank_max_agl_ft: f64 = 1000.0, "Bank angle calls only below this height.";
        bank_repeat_s: f64 = 3.0, "Seconds between repeated bank angle calls.";
        running_rpm: f64 = 50.0, "Engine RPM (percent) above which the engine counts as running.";
        flameout_rpm: f64 = 30.0, "RPM (percent) below which a running engine counts as flamed out.";
        flameout_repeat_s: f64 = 10.0, "Seconds between repeated flameout calls.";
    }
    landing: Landing, "Landing" {
        gear_down: f64 = 0.9, "Gear position (0 up, 1 down) above which the gear counts as down.";
        descent_fpm: f64 = -60.0, "Vertical speed (feet per minute) below which you count as descending on final.";
        gear_warn_max_agl_ft: f64 = 800.0, "Gear-not-down warning only below this height.";
        gear_warn_max_ias_kt: f64 = 200.0, "Gear-not-down warning only below this airspeed.";
        gear_warn_repeat_s: f64 = 4.0, "Seconds between repeated gear warnings.";
        slow_aoa_deg: f64 = 15.0, "On final, AoA above this is 'slow'.";
        fast_aoa_deg: f64 = 9.0, "On final, AoA below this is 'fast'.";
        final_min_agl_ft: f64 = 50.0, "Slow and fast calls start above this height.";
        final_max_agl_ft: f64 = 1500.0, "Slow and fast calls stop above this height.";
        final_max_ias_kt: f64 = 250.0, "Slow and fast calls only below this airspeed.";
        approach_repeat_s: f64 = 6.0, "Seconds between repeated slow and fast calls.";
        speedbrake_min: f64 = 0.1, "Speed brake position (0 to 1) above which it counts as out.";
        speedbrake_min_agl_ft: f64 = 20.0, "Speed brake on final is only called above this height.";
        speedbrake_max_agl_ft: f64 = 500.0, "Speed brake on final is only called below this height.";
        speedbrake_repeat_s: f64 = 8.0, "Seconds between repeated speed brake calls.";
    }
    fuel: Fuel, "Fuel" {
        bingo_lb: f64 = 2000.0, "Bingo fuel in pounds.";
        bingo_rearm_lb: f64 = 330.0, "The bingo call re-arms once fuel is this much above bingo.";
        window_s: f64 = 120.0, "Burn rate is measured over this many seconds.";
        min_span_s: f64 = 30.0, "Don't trust a burn rate measured over less than this.";
        min_rate_lb_min: f64 = 6.6, "Below this burn rate (pounds per minute) the time-to-bingo estimate is noise.";
        refuel_jump_lb: f64 = 11.0, "A jump up of this many pounds between samples is a refuel, not noise.";
        reset_minutes: f64 = 12.0, "Time-to-bingo calls re-arm when you are above this many minutes.";
        first_call_minutes: f64 = 10.0, "First time-to-bingo call.";
        second_call_minutes: f64 = 5.0, "Second time-to-bingo call.";
    }
    lamps: Lamps, "Warning lights" {
        lit_above: f64 = 0.5, "A lamp counts as lit above this cockpit value.";
        test_count: u32 = 6, "This many lamps lit at once is a lamp test or power-up, not failures.";
        debounce_s: f64 = 1.0, "A lamp must stay lit this long before it is called, to ignore flicker.";
        remind_s: f64 = 45.0, "Seconds between reminders while a lamp stays lit.";
    }
    motion: Motion, "Taxi and motion" {
        ground_agl_ft: f64 = 16.0, "Below this height you count as on the ground.";
        moving_fwd_kt: f64 = 4.0, "Forward speed above which you count as moving off.";
        stopped_gs_kt: f64 = 1.0, "Ground speed below which you count as stopped.";
        hold_s: f64 = 1.0, "A change must last this long before it is believed.";
    }
    weapons: Weapons, "Weapons and threats" {
        in_flight_agl_ft: f64 = 20.0, "Above this height a weapon leaving counts as released in flight.";
        gun_burst_gap_s: f64 = 2.0, "Gun fire separated by more than this is a new burst.";
        release_gap_s: f64 = 3.0, "Weapon releases closer than this are one release.";
        rwr_lock_repeat_s: f64 = 10.0, "Seconds between repeated RWR lock calls.";
        rwr_missile_repeat_s: f64 = 4.0, "Seconds between repeated missile launch calls.";
        cm_low_fraction: f64 = 0.25, "Chaff or flares 'low' at this fraction of the starting load.";
        cm_min_load_for_low: f64 = 8.0, "Only call 'low' if you started with at least this many.";
        cm_rearm_jump: f64 = 5.0, "A jump up of this many is a rearm.";
    }
    traffic: Traffic, "Traffic calls" {
        friend_every_s: f64 = 45.0, "Seconds between calls about the same friendly aircraft.";
        hostile_every_s: f64 = 20.0, "Seconds between calls about the same hostile aircraft.";
        hostile_max_nm: f64 = 10.0, "Hostiles are called out within this range.";
        friend_max_nm: f64 = 20.0, "Friendlies are called out within this range.";
        min_gs_kt: f64 = 20.0, "Ignore contacts slower than this; they are parked or on the ground.";
        min_contact_agl_ft: f64 = 500.0, "Ignore contacts lower than this.";
        min_gap_s: f64 = 4.0, "Minimum seconds between any two traffic calls.";
    }
    chatter: Chatter, "Random chatter" {
        air_wait_min_s: f64 = 180.0, "Shortest wait between unprompted comments in the air.";
        air_wait_max_s: f64 = 480.0, "Longest wait between unprompted comments in the air.";
        ground_wait_min_s: f64 = 120.0, "Shortest wait between unprompted comments on the ground.";
        ground_wait_max_s: f64 = 300.0, "Longest wait between unprompted comments on the ground.";
        quiet_after_s: f64 = 30.0, "Stay quiet this long after any callout.";
        calm_min_agl_ft: f64 = 1500.0, "Only chat in the air above this height.";
        calm_max_bank_deg: f64 = 45.0, "Only chat when banked less than this.";
        calm_max_g: f64 = 2.5, "Only chat when pulling less than this many G.";
    }
    voice: Voice, "Voice questions" {
        min_secs: f64 = 0.4, "Recordings shorter than this are taps, not questions.";
        passages: u32 = 8, "How many manual passages are sent to Claude with each question.";
        min_per_document: u32 = 2, "Each manual or guide that matches gets at least this many of those passages, so a big manual cannot crowd out a small one.";
        max_context_chars: u32 = 16000, "Most manual text (characters) sent with a question.";
        history_turns: u32 = 6, "How many earlier questions and answers Claude is shown, so follow-ups like next or repeat work. 1 turns memory almost off.";
        history_minutes: f64 = 15.0, "The conversation is forgotten after this long without a question. Saying new topic or start over also forgets it.";
        followup_words: u32 = 6, "A question this short or shorter counts as a follow-up and is searched together with the earlier topic.";
        followup_extra_passages: u32 = 4, "Extra manual passages sent for a follow-up, so the rest of a long procedure is in view.";
        steps_per_reply: u32 = 5, "A long procedure is read out this many steps at a time; say next for more.";
        model: String = "sonnet".to_owned(), "Claude model for answers (an alias like sonnet, opus or haiku, or a full name). The BACKSEATER_MODEL environment variable overrides it.";
        whisper_model: String = "ggml-base.en.bin".to_owned(), "Speech recognition model file in supporting_files/stt. Restart required.";
        whisper_language: String = "en".to_owned(), "Language spoken, as a whisper code (en, de, fr...). Needs a multilingual model for anything but en.";
        max_record_s: u32 = 30, "A recording is cut off after this many seconds. Restart required.";
    }
    speech: Speech, "Backseater voice" {
        voice: String = "en_US-ryan-high".to_owned(), "Piper voice name (files in supporting_files/tts). Restart required.";
        length_scale: f32 = 0.95, "Speaking pace: below 1 is faster, above is slower. Restart required.";
        volume: f32 = 0.8, "Output volume, 0 to 1. Restart required.";
        radio: bool = true, "Run speech through the military radio effect. Restart required.";
    }
    app: App, "Application" {
        poll_ms: u32 = 500, "How often (ms) the backseater checks the flight data.";
        telemetry_fresh_s: f64 = 2.0, "DCS counts as connected if data arrived within this many seconds.";
    }
}

impl Settings {
    /// The help text for `section.field`, if any.
    #[allow(dead_code)]
    pub fn help(path: &str) -> Option<&'static str> {
        HELP.iter().find(|(p, _)| *p == path).map(|(_, h)| *h)
    }
}

/// The shared settings file, used when no aircraft has its own.
pub fn path() -> PathBuf {
    crate::paths::supporting_files().join("settings.json")
}

/// One aircraft's own settings file, next to its callout lines: `lines/<dir>/settings.json`.
pub fn profile_path(dir: &str) -> PathBuf {
    crate::paths::supporting_files().join("lines").join(dir).join("settings.json")
}

fn profile_slot() -> &'static RwLock<Option<String>> {
    static PROFILE: RwLock<Option<String>> = RwLock::new(None);
    &PROFILE
}

/// The aircraft folder whose settings file is in use (`f16`, `c130j`), if any.
pub fn profile() -> Option<String> {
    profile_slot().read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The file that "save" writes: the aircraft's own, or the shared one with no aircraft.
pub fn active_path() -> PathBuf {
    profile().map_or_else(path, |d| profile_path(&d))
}

/// Switch to an aircraft's settings (or back to the shared ones with `None`) and load them.
/// An aircraft with no file of its own yet uses the shared settings until one is saved.
pub fn activate(dir: Option<&str>) {
    *profile_slot().write().unwrap_or_else(|e| e.into_inner()) = dir.map(str::to_owned);
    if cfg!(test) {
        return;
    }
    let file = match dir {
        Some(d) if profile_path(d).exists() => profile_path(d),
        _ => path(),
    };
    *current().write().unwrap_or_else(|e| e.into_inner()) = Arc::new(load_from(&file));
}

/// Load the settings file again, throwing away anything not saved.
pub fn reload() {
    activate(profile().as_deref());
}

/// Save `settings` as the shared defaults, used by aircraft without a file of their own.
pub fn save_default(settings: &Settings) -> std::io::Result<()> {
    save_to(&path(), settings)
}

/// Read settings from `path`. A missing or broken file gives the defaults.
pub fn load_from(path: &std::path::Path) -> Settings {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("settings: {} is not valid ({e}); using defaults", path.display());
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

fn current() -> &'static RwLock<Arc<Settings>> {
    static CURRENT: OnceLock<RwLock<Arc<Settings>>> = OnceLock::new();
    CURRENT.get_or_init(|| {
        // Tests always run on the defaults, whatever is in the user's file.
        let s = if cfg!(test) { Settings::default() } else { load_from(&path()) };
        if !cfg!(test) && !path().exists() {
            let _ = save_to(&path(), &s);
        }
        RwLock::new(Arc::new(s))
    })
}

/// The settings in force right now. Cheap to call; read it each time rather than caching.
pub fn get() -> Arc<Settings> {
    Arc::clone(&current().read().unwrap_or_else(|e| e.into_inner()))
}

/// Use `settings` from now on and save them.
pub fn set(settings: Settings) -> std::io::Result<()> {
    if !cfg!(test) {
        save_to(&active_path(), &settings)?;
    }
    *current().write().unwrap_or_else(|e| e.into_inner()) = Arc::new(settings);
    Ok(())
}

pub fn save_to(path: &std::path::Path, settings: &Settings) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(settings).map_err(std::io::Error::other)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, json)
}

/// Seconds as a `Duration`, tolerating negative or nonsense values.
pub fn secs(s: f64) -> std::time::Duration {
    std::time::Duration::from_secs_f64(if s.is_finite() { s.max(0.0) } else { 0.0 })
}

pub const KT_TO_MS: f64 = 0.514444;
pub const LB_PER_KG: f64 = 2.204_62;
pub const FPM_TO_MS: f64 = 1.0 / 196.85;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_help_text() {
        let v = serde_json::to_value(Settings::default()).unwrap();
        for (sec, _) in SECTIONS {
            for key in v[sec].as_object().unwrap().keys() {
                assert!(Settings::help(&format!("{sec}.{key}")).is_some(), "no help for {sec}.{key}");
            }
        }
    }

    #[test]
    fn missing_keys_keep_their_defaults() {
        let s: Settings = serde_json::from_str(r#"{"fuel":{"bingo_lb":1200.0}}"#).unwrap();
        assert_eq!(s.fuel.bingo_lb, 1200.0);
        assert_eq!(s.fuel.bingo_rearm_lb, Fuel::default().bingo_rearm_lb);
        assert_eq!(s.flight, Flight::default());
    }

    #[test]
    fn settings_round_trip_through_json() {
        let s = Settings::default();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn each_aircraft_has_its_own_settings_file() {
        assert_ne!(profile_path("f16"), profile_path("c130j"));
        assert_ne!(profile_path("f16"), path());
        assert!(profile_path("f16").parent().unwrap().ends_with("f16"));
    }

    #[test]
    fn negative_times_become_zero() {
        assert_eq!(secs(-3.0), std::time::Duration::ZERO);
        assert_eq!(secs(f64::NAN), std::time::Duration::ZERO);
    }
}
