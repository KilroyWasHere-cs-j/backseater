//! Speech-to-text, fully local: record the microphone while the push-to-talk key is
//! held, then hand the audio to `whisper-cli.exe` (whisper.cpp) and read the text back.
//!
//! Files live in `supporting_files/stt/`: `whisper-cli.exe` (with its DLLs) and a ggml
//! model such as `ggml-base.en.bin`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, Stream};

/// Whisper wants 16 kHz mono.
pub const WHISPER_RATE: u32 = 16_000;
/// Never record longer than this, whatever the key is doing.
pub const MAX_SECS: usize = 30;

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
            model: "ggml-base.en.bin".into(),
        }
    }
}

impl SttConfig {
    fn exe(&self) -> PathBuf {
        self.dir.join("whisper-cli.exe")
    }

    /// An error message if whisper is not installed.
    pub fn check(&self) -> Result<(), String> {
        for p in [self.exe(), self.dir.join(&self.model)] {
            if !p.exists() {
                return Err(format!("missing speech-to-text file: {}", p.display()));
            }
        }
        Ok(())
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
        let limit = rate as usize * MAX_SECS;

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

/// 16-bit PCM mono WAV bytes.
pub fn wav_bytes(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    b
}

/// Words that help whisper with the vocabulary of fast-jet manuals.
const PROMPT: &str = "DCS World cockpit question. F-16 Viper, C-130J Hercules, HOTAS, MFD, HUD, \
    DED, UFC, HSD, FCR, TGP, HARM, AMRAAM, JDAM, CMDS, RWR, ILS, TACAN, INS, JFS, EPU, SOI, CCRP.";

/// Transcribe 16 kHz mono audio with whisper.cpp. Returns the recognised text.
pub fn transcribe(cfg: &SttConfig, samples: &[f32]) -> Result<String, String> {
    cfg.check()?;
    let wav = std::env::temp_dir().join(format!("backseater-question-{}.wav", std::process::id()));
    fs::write(&wav, wav_bytes(samples, WHISPER_RATE)).map_err(|e| format!("writing audio: {e}"))?;

    let mut cmd = Command::new(cfg.exe());
    cmd.arg("-m").arg(cfg.dir.join(&cfg.model));
    cmd.arg("-f").arg(&wav);
    cmd.args(["-l", "en", "-nt", "-np", "--prompt", PROMPT]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("could not run whisper-cli: {e}"));
    let _ = fs::remove_file(&wav);
    let out = out?;
    if !out.status.success() {
        return Err(format!("whisper-cli failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(clean_transcript(&String::from_utf8_lossy(&out.stdout)))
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
    fn wav_has_a_header_and_two_bytes_per_sample() {
        let w = wav_bytes(&[0.0, 1.0, -1.0], 16_000);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(i16::from_le_bytes([w[46], w[47]]), i16::MAX);
    }

    #[test]
    fn silence_has_no_level() {
        assert_eq!(level(&[0.0; 100]), 0.0);
        assert!(level(&[0.5; 100]) > 0.4);
    }
}
