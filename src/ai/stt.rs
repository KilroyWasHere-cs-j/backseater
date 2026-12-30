//! Speech-to-text, fully local: record the microphone while the push-to-talk key is
//! held, then run the audio through whisper.cpp (via `whisper-rs`) in this process.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, Stream};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// Whisper wants 16 kHz mono.
pub const WHISPER_RATE: u32 = 16_000;

#[derive(Clone, Debug)]
pub struct SttConfig {
    pub dir: PathBuf,
    /// Model file name inside `dir`.
    pub model: String,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("supporting_files").join("stt"),
            model: crate::config::get().voice.whisper_model.clone(),
        }
    }
}

impl SttConfig {
    /// An error message if the model file is missing.
    pub fn check(&self) -> Result<(), String> {
        let p = self.dir.join(&self.model);
        if p.exists() { Ok(()) } else { Err(format!("missing speech-to-text model: {}", p.display())) }
    }
}

/// A microphone recording in progress. Dropping it stops the capture.
pub struct Recording {
    _stream: Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
}

impl Recording {
    pub fn start() -> Result<Self, String> {
        let device = cpal::default_host().default_input_device().ok_or("no microphone found")?;
        let config = device.default_input_config().map_err(|e| format!("microphone: {e}"))?;
        let channels = config.channels() as usize;
        let rate: u32 = config.sample_rate().into();
        let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let limit = rate as usize * crate::config::get().voice.max_record_s as usize;

        let err_fn = |e| eprintln!("microphone error: {e}");
        let stream = match config.sample_format() {
            SampleFormat::F32 => device.build_input_stream(
                config.into(),
                capture::<f32>(Arc::clone(&samples), channels, limit),
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                config.into(),
                capture::<i16>(Arc::clone(&samples), channels, limit),
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                config.into(),
                capture::<u16>(Arc::clone(&samples), channels, limit),
                err_fn,
                None,
            ),
            other => return Err(format!("unsupported microphone format {other:?}")),
        }
        .map_err(|e| format!("microphone: {e}"))?;
        stream.play().map_err(|e| format!("microphone: {e}"))?;
        Ok(Self { _stream: stream, samples, rate })
    }

    /// Stop and return the audio as 16 kHz mono.
    pub fn finish(self) -> Vec<f32> {
        let raw = std::mem::take(&mut *self.samples.lock().unwrap_or_else(|e| e.into_inner()));
        resample(&raw, self.rate, WHISPER_RATE)
    }
}

/// An input callback that mixes the channels down to mono and appends to `samples`.
fn capture<T>(
    samples: Arc<Mutex<Vec<f32>>>,
    channels: usize,
    limit: usize,
) -> impl FnMut(&[T], &cpal::InputCallbackInfo) + Send + 'static
where
    T: cpal::SizedSample,
    f32: FromSample<T>,
{
    move |data: &[T], _| {
        let mut out = samples.lock().unwrap_or_else(|e| e.into_inner());
        for frame in data.chunks(channels.max(1)) {
            if out.len() >= limit {
                return;
            }
            let sum: f32 = frame.iter().map(|s| f32::from_sample(*s)).sum();
            out.push(sum / frame.len() as f32);
        }
    }
}

/// Linear-interpolation resampler. Plenty for speech recognition.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = (input.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * ratio;
            let idx = pos as usize;
            let frac = (pos - idx as f64) as f32;
            let a = input[idx];
            let b = input.get(idx + 1).copied().unwrap_or(a);
            a + (b - a) * frac
        })
        .collect()
}

/// RMS level of the clip, 0.0 ..= 1.0. Used to ignore an empty (silent) recording.
pub fn level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Words that help whisper with the vocabulary of fast-jet manuals.
const PROMPT: &str = "DCS World cockpit question. F-16 Viper, C-130J Hercules, HOTAS, MFD, HUD, \
    DED, UFC, HSD, FCR, TGP, HARM, AMRAAM, JDAM, CMDS, RWR, ILS, TACAN, INS, JFS, EPU, SOI, CCRP.";

/// A loaded whisper model. Loading takes a second or two, so keep one around.
pub struct Transcriber {
    ctx: WhisperContext,
}

impl Transcriber {
    pub fn load(cfg: &SttConfig) -> Result<Self, String> {
        cfg.check()?;
        let path = cfg.dir.join(&cfg.model);
        let ctx = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
            .map_err(|e| format!("could not load whisper model: {e}"))?;
        Ok(Self { ctx })
    }

    /// Transcribe 16 kHz mono audio. Returns the recognised text, possibly empty.
    pub fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
        let mut state = self.ctx.create_state().map_err(|e| format!("whisper: {e}"))?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        let language = crate::config::get().voice.whisper_language.clone();
        params.set_language(Some(&language));
        params.set_initial_prompt(PROMPT);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        state.full(params, samples).map_err(|e| format!("whisper: {e}"))?;
        let raw: String = state.as_iter().map(|s| s.to_string()).collect::<Vec<_>>().join(" ");
        Ok(clean_transcript(&raw))
    }
}

/// Whisper marks silence and noise as `[BLANK_AUDIO]`, `(wind blowing)` and the like.
pub fn clean_transcript(raw: &str) -> String {
    let mut out = String::new();
    let mut depth = 0u32;
    for c in raw.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            c if depth == 0 => out.push(if c == '\n' { ' ' } else { c }),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(windows)]
pub fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(not(windows))]
pub fn hide_window(_cmd: &mut Command) {}





#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_whisper_annotations() {
        assert_eq!(clean_transcript(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean_transcript("(engine noise) How do I align the INS? [music]\n"), "How do I align the INS?");
    }

    #[test]
    fn resamples_to_the_expected_length() {
        let input = vec![0.5; 48_000];
        assert_eq!(resample(&input, 48_000, 16_000).len(), 16_000);
        assert_eq!(resample(&input, 16_000, 16_000).len(), 48_000);
    }

    #[test]
    fn silence_has_no_level() {
        assert_eq!(level(&[0.0; 100]), 0.0);
        assert!(level(&[0.5; 100]) > 0.4);
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Needs the model in supporting_files/stt: `cargo test live_whisper -- --ignored --nocapture`.
    /// Silence must transcribe to nothing without crashing.
    #[test]
    #[ignore]
    fn live_whisper() {
        let w = Transcriber::load(&SttConfig::default()).unwrap();
        let t = std::time::Instant::now();
        let text = w.transcribe(&vec![0.0; 16_000 * 2]).unwrap();
        println!("{text:?} in {:?}", t.elapsed());
    }
}

#[cfg(test)]
mod live_speech {
    use super::*;

    /// `BACKSEATER_TEST_WAV=path cargo test live_speech -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_speech() {
        let Ok(path) = std::env::var("BACKSEATER_TEST_WAV") else { return };
        let (samples, rate) = crate::ai::tts::parse_wav(&std::fs::read(path).unwrap()).unwrap();
        let w = Transcriber::load(&SttConfig::default()).unwrap();
        println!("HEARD: {:?}", w.transcribe(&resample(&samples, rate, WHISPER_RATE)).unwrap());
    }
}

#[cfg(test)]
mod live_mic {
    use super::*;

    /// Records two seconds from the default microphone: `cargo test live_mic -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_mic() {
        let r = Recording::start().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let s = r.finish();
        println!("MIC: {} samples ({:.1}s at 16k), level {:.4}", s.len(), s.len() as f32 / 16000.0, level(&s));
    }
}
