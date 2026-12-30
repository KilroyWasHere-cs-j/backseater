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
use crate::dcs::ptt::{self, Binding};
use crate::dcs::shared::{LogEntry, Shared, VoiceState};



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
        let binding = shared.status().ptt;
        if shared.bind_requested.swap(false, Ordering::Relaxed) && recording.is_none() {
            capture_binding(&shared);
            continue;
        }
        let pressed = ptt::is_down(binding);
        let held = pressed;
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
                    wait_for_release(binding);
                }
            },
            (true, Some(r)) => recording = Some(r),
            (false, Some((r, started))) => {
                let samples = r.finish();
                let secs = started.elapsed().as_secs_f32();
                let level = stt::level(&samples); // logged only; nothing is filtered by loudness
                println!("[voice] recorded {secs:.1}s, level {level:.4}");
                if (secs as f64) < crate::config::get().voice.min_secs {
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

fn wait_for_release(binding: Binding) {
    while ptt::is_down(binding) {
        thread::sleep(Duration::from_millis(100));
    }
}

fn current_aircraft(shared: &Shared) -> AircraftType {
    // Testing without DCS: BACKSEATER_AIRCRAFT=f16 (or c130) pretends we are in that aircraft.
    if let Ok(name) = std::env::var("BACKSEATER_AIRCRAFT") {
        return AircraftType::from_dcs_name(&name);
    }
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
        Ok(_) => {
            shared.status().voice_note = Some("Could not make out any words; try again, a bit louder".into());
            return shared.set_voice(VoiceState::Idle);
        }
        Err(e) => return fail(shared, &e),
    };
    log(shared, "you_asked", &format!("You: {question}"), false);

    let manual = match manual {
        Some(Ok(m)) => m,
        Some(Err(e)) => return reply(shared, speaker, &format!("I have no manual for this aircraft. {e}")),
        None => return reply(shared, speaker, "The manual is not loaded yet."),
    };

    shared.set_voice(VoiceState::Thinking);
    let v = &crate::config::get().voice;
    let passages = manual.search_balanced(&question, v.passages as usize, v.min_per_document as usize);
    let sources = describe_sources(&passages);
    println!("[manual] looked at: {sources}");
    shared.status().voice_note = Some(format!("Looked at: {sources}"));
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

/// How long to wait for a key or button when the user is choosing a binding.
const BIND_TIMEOUT: Duration = Duration::from_secs(10);

/// Wait for the user to press a key or joystick button and make it the push-to-talk binding.
/// Anything already held when this starts is ignored; Escape (or ten seconds) cancels.
fn capture_binding(shared: &Shared) {
    shared.set_voice(VoiceState::Binding);
    let held_at_start = ptt::all_down();
    let started = Instant::now();
    let note = loop {
        if ptt::escape_down() {
            break "Binding cancelled".to_owned();
        }
        if let Some(b) = ptt::all_down().into_iter().find(|b| !held_at_start.contains(b)) {
            shared.status().ptt = b;
            ptt::save(b);
            break format!("Push-to-talk is now {b}");
        }
        if started.elapsed() > BIND_TIMEOUT {
            break "Binding timed out".to_owned();
        }
        thread::sleep(Duration::from_millis(30));
    };
    shared.status().voice_note = Some(note);
    // Don't let the binding press start a recording.
    let b = shared.status().ptt;
    while ptt::is_down(b) {
        thread::sleep(Duration::from_millis(50));
    }
    shared.set_voice(VoiceState::Idle);
}

/// "DCS F-16C Viper Guide p.96, p.98; POBIT_F16V-V3.5-User-Guide part 6" for the status line.
fn describe_sources(passages: &[&crate::ai::manual::Passage]) -> String {
    let mut by_doc: Vec<(&str, Vec<&str>)> = Vec::new();
    for p in passages {
        match by_doc.iter_mut().find(|(s, _)| *s == p.source) {
            Some((_, places)) => places.push(&p.place),
            None => by_doc.push((&p.source, vec![&p.place])),
        }
    }
    by_doc.iter().map(|(s, places)| format!("{s} ({})", places.join(", "))).collect::<Vec<_>>().join("; ")
}
