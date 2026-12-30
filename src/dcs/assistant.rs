//! Voice questions about the manual. Hold the push-to-talk key (or the window's button),
//! ask a question, release: the question is transcribed locally, matched against the
//! manuals of the aircraft you are flying, answered by Claude and spoken back.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use crate::ai::ask;
use crate::ai::manual::Manual;
use crate::ai::stt::{self, Recording, SttConfig, Transcriber};
use crate::ai::tts::Speaker;
use crate::dcs::aircraft::AircraftType;
use crate::dcs::shared::{LogEntry, Shared, VoiceState};

/// Hold this key anywhere in Windows to talk (Scroll Lock). Not bound in DCS by default.
pub const PTT_VIRTUAL_KEY: i32 = 0x91;
/// Recordings shorter than this are taps, not questions.
const MIN_SECS: f32 = 0.4;
/// Quieter than this (RMS) is silence.
const MIN_LEVEL: f32 = 0.003;
/// How many manual passages go to Claude.
const PASSAGES: usize = 8;

#[cfg(windows)]
fn key_down(vk: i32) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(vk: i32) -> i16;
    }
    // SAFETY: plain Win32 call with an integer argument.
    unsafe { GetAsyncKeyState(vk) < 0 }
}

#[cfg(not(windows))]
fn key_down(_vk: i32) -> bool {
    false
}

/// Run forever on its own thread.
pub fn run(shared: Arc<Shared>, speaker: Arc<Speaker>) {
    shared.set_voice(VoiceState::Indexing);
    let whisper = match Transcriber::load(&SttConfig::default()) {
        Ok(w) => w,
        Err(e) => {
            shared.status().voice_note = Some(format!("Voice questions off: {e} (see README)"));
            shared.set_voice(VoiceState::Idle);
            return;
        }
    };
    shared.set_voice(VoiceState::Idle);
    let mut manual: Option<(AircraftType, Result<Manual, String>)> = None;
    let mut recording: Option<(Recording, Instant)> = None;

    loop {
        let held = key_down(PTT_VIRTUAL_KEY) || shared.ptt_button.load(Ordering::Relaxed);
        let aircraft = current_aircraft(&shared);

        // Index the manual as soon as we know the aircraft, so the first question is quick.
        if manual.as_ref().map(|(a, _)| *a) != Some(aircraft) && recording.is_none() && !held {
            if aircraft.docs_dir().is_some() {
                shared.set_voice(VoiceState::Indexing);
                let loaded = Manual::load(aircraft);
                shared.status().voice_note = match &loaded {
                    Ok(m) => Some(format!("{}: {} manual passages ready", aircraft.display_name(), m.len())),
                    Err(e) => Some(format!("Manual not available: {e}")),
                };
                manual = Some((aircraft, loaded));
                shared.set_voice(VoiceState::Idle);
            } else {
                manual = Some((aircraft, Err("no manual for this aircraft".into())));
            }
        }

        match (held, recording.take()) {
            (true, None) => match Recording::start() {
                Ok(r) => {
                    speaker.stop();
                    shared.set_voice(VoiceState::Listening);
                    recording = Some((r, Instant::now()));
                }
                Err(e) => {
                    shared.status().voice_note = Some(e);
                    wait_for_release(&shared);
                }
            },
            (true, Some(r)) => recording = Some(r),
            (false, Some((r, started))) => {
                let samples = r.finish();
                let secs = started.elapsed().as_secs_f32();
                if secs < MIN_SECS || stt::level(&samples) < MIN_LEVEL {
                    shared.set_voice(VoiceState::Idle);
                } else {
                    answer(&shared, &speaker, &whisper, aircraft, manual.as_ref().map(|(_, m)| m), &samples);
                }
            }
            (false, None) => {}
        }
        thread::sleep(Duration::from_millis(40));
    }
}

fn wait_for_release(shared: &Shared) {
    while key_down(PTT_VIRTUAL_KEY) || shared.ptt_button.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
}

fn current_aircraft(shared: &Shared) -> AircraftType {
    let s = shared.status();
    if !s.connected {
        return AircraftType::Unknown;
    }
    AircraftType::from_dcs_name(s.telemetry.aircraft.as_deref().unwrap_or(""))
}

/// Transcribe, search, ask, speak. Every failure is spoken or logged rather than lost.
fn answer(
    shared: &Shared,
    speaker: &Speaker,
    whisper: &Transcriber,
    aircraft: AircraftType,
    manual: Option<&Result<Manual, String>>,
    samples: &[f32],
) {
    shared.set_voice(VoiceState::Transcribing);
    let question = match whisper.transcribe(samples) {
        Ok(q) if !q.is_empty() => q,
        Ok(_) => return shared.set_voice(VoiceState::Idle),
        Err(e) => return fail(shared, &e),
    };
    log(shared, "you_asked", &format!("You: {question}"), false);

    let manual = match manual {
        Some(Ok(m)) => m,
        Some(Err(e)) => return reply(shared, speaker, &format!("I have no manual for this aircraft. {e}")),
        None => return reply(shared, speaker, "The manual is not loaded yet."),
    };

    shared.set_voice(VoiceState::Thinking);
    let passages = manual.search(&question, PASSAGES);
    if passages.is_empty() {
        return reply(shared, speaker, "I could not find that in the manual.");
    }
    let prompt = ask::build_prompt(aircraft, &question, &passages);
    match ask::ask_claude(&prompt) {
        Ok(text) => reply(shared, speaker, &text),
        Err(e) => fail(shared, &e),
    }
}

fn reply(shared: &Shared, speaker: &Speaker, text: &str) {
    let muted = shared.muted.load(Ordering::Relaxed);
    println!("[manual] {text}{}", if muted { " (muted)" } else { "" });
    log(shared, "manual_answer", text, muted);
    if !muted {
        speaker.say_now(text);
    }
    shared.set_voice(VoiceState::Idle);
}

fn fail(shared: &Shared, error: &str) {
    eprintln!("[manual] {error}");
    shared.status().voice_note = Some(error.to_owned());
    shared.set_voice(VoiceState::Idle);
}

fn log(shared: &Shared, id: &str, text: &str, muted: bool) {
    shared.push_log(LogEntry { at: Instant::now(), id: id.into(), text: text.into(), urgent: false, muted });
}
