//! Text-to-speech for the backseater, using Piper (offline neural voice).
//!
//! One long-lived Piper process keeps the voice model loaded, so each line costs only
//! synthesis time. Speech is non-blocking, urgent calls can interrupt whatever is being
//! said, and output can be run through a military radio effect (see `radio`).
//! Text is cleaned up first so markdown and aviation shorthand are spoken naturally.

use std::io::{BufRead, BufReader, Write};
use std::num::NonZero;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rodio::{DeviceSinkBuilder, Player};

use super::radio;

#[derive(Clone, Debug)]
pub struct TtsConfig {
    /// Folder holding `piper/piper.exe` and the voice files.
    pub dir: PathBuf,
    /// Voice name, i.e. `<voice>.onnx` and `<voice>.onnx.json` inside `dir`.
    pub voice: String,
    /// Piper length scale: below 1.0 is faster, above is slower.
    pub length_scale: f32,
    /// Output peak level, 0.0 ..= 1.0.
    pub volume: f32,
    /// Run speech through the radio effect.
    pub radio: bool,
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            dir: crate::utils::paths::supporting_files().join("tts"),
            voice: crate::utils::config::get().speech.voice.clone(),
            length_scale: crate::utils::config::get().speech.length_scale,
            volume: crate::utils::config::get().speech.volume,
            radio: crate::utils::config::get().speech.radio,
        }
    }
}

enum Cmd {
    Say { generation: u64, text: String },
    Drain(Sender<()>),
}

pub struct Speaker {
    tx: Option<Sender<Cmd>>,
    generation: Arc<AtomicU64>,
    player: Arc<Player>,
}

impl Speaker {
    pub fn new(cfg: TtsConfig) -> Result<Self, Box<dyn std::error::Error>> {
        let exe = cfg.dir.join("piper").join("piper.exe");
        let model = cfg.dir.join(format!("{}.onnx", cfg.voice));
        for p in [&exe, &model] {
            if !p.exists() {
                return Err(format!("missing TTS file: {}", p.display()).into());
            }
        }

        let (tx, rx) = mpsc::channel::<Cmd>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<Arc<Player>, String>>();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_gen = Arc::clone(&generation);

        thread::spawn(move || {
            // The audio device handle must stay alive on this thread for playback to work.
            let sink = match DeviceSinkBuilder::open_default_sink() {
                Ok(s) => s,
                Err(e) => return drop(ready_tx.send(Err(format!("no audio output: {e}")))),
            };
            let player = Arc::new(Player::connect_new(sink.mixer()));
            let mut piper = match PiperProcess::start(&exe, &model, &cfg) {
                Ok(p) => p,
                Err(e) => return drop(ready_tx.send(Err(format!("could not start piper: {e}")))),
            };
            let _ = ready_tx.send(Ok(Arc::clone(&player)));

            for cmd in rx {
                match cmd {
                    Cmd::Say { generation, text } => {
                        if generation < worker_gen.load(Ordering::SeqCst) {
                            continue; // interrupted while waiting in the queue
                        }
                        let Ok((samples, rate)) = piper.synthesize(&text) else { continue };
                        // An interrupt may have arrived during synthesis.
                        if generation < worker_gen.load(Ordering::SeqCst) {
                            continue;
                        }
                        let samples = if cfg.radio {
                            radio::apply(&samples, rate, cfg.volume)
                        } else {
                            samples.iter().map(|s| s * cfg.volume).collect()
                        };
                        if let Some(rate) = NonZero::new(rate) {
                            player.append(rodio::buffer::SamplesBuffer::new(NonZero::new(1).unwrap(), rate, samples));
                        }
                    }
                    Cmd::Drain(done) => {
                        while !player.empty() {
                            thread::sleep(Duration::from_millis(20));
                        }
                        let _ = done.send(());
                    }
                }
            }
            drop(sink);
        });

        let player = ready_rx.recv()??;
        Ok(Self { tx: Some(tx), generation, player })
    }

    /// Queue `text` after whatever is already being said. Returns immediately.
    pub fn say(&self, text: &str) {
        self.queue(text, self.generation.load(Ordering::SeqCst));
    }

    /// Cut off current speech and the queue, then say `text` right now. Use for warnings.
    pub fn say_now(&self, text: &str) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.player.clear();
        self.player.play();
        self.queue(text, generation);
    }

    /// Stop talking and clear the queue.
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.player.clear();
        self.player.play();
    }

    /// Block until everything queued so far has been spoken.
    pub fn drain(&self) {
        let (done_tx, done_rx) = mpsc::channel();
        if self.tx.as_ref().is_some_and(|tx| tx.send(Cmd::Drain(done_tx)).is_ok()) {
            let _ = done_rx.recv();
        }
    }

    fn queue(&self, text: &str, generation: u64) {
        let text = normalize(text);
        if text.is_empty() {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Say { generation, text });
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.tx.take(); // closes the channel; the worker loop ends and kills piper
    }
}

/// A running `piper.exe` that turns one stdin line into one WAV file and prints its path.
struct PiperProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    out_dir: PathBuf,
}

impl PiperProcess {
    fn start(exe: &PathBuf, model: &PathBuf, cfg: &TtsConfig) -> std::io::Result<Self> {
        let out_dir = std::env::temp_dir().join(format!("backseater_tts_{}", std::process::id()));
        std::fs::create_dir_all(&out_dir)?;
        let mut command = Command::new(exe);
        command
            .arg("-m")
            .arg(model)
            .arg("--output_dir")
            .arg(&out_dir)
            .args(["--length_scale", &cfg.length_scale.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        crate::ai::stt::hide_window(&mut command); // no black console window for the voice process
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        Ok(Self { child, stdin, stdout, out_dir })
    }

    /// Returns mono samples in -1..1 and the sample rate.
    fn synthesize(&mut self, text: &str) -> std::io::Result<(Vec<f32>, u32)> {
        writeln!(self.stdin, "{text}")?;
        self.stdin.flush()?;
        let mut path = String::new();
        if self.stdout.read_line(&mut path)? == 0 {
            return Err(std::io::Error::other("piper exited"));
        }
        let path = PathBuf::from(path.trim());
        let bytes = std::fs::read(&path)?;
        let _ = std::fs::remove_file(&path);
        parse_wav(&bytes).ok_or_else(|| std::io::Error::other("unexpected WAV from piper"))
    }
}

impl Drop for PiperProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.out_dir);
    }
}

/// Minimal parser for 16-bit mono PCM WAV, which is what Piper writes.
pub(crate) fn parse_wav(b: &[u8]) -> Option<(Vec<f32>, u32)> {
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12;
    let mut rate = 0u32;
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let size = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = pos + 8;
        match id {
            b"fmt " if body + 16 <= b.len() => {
                let channels = u16::from_le_bytes(b[body + 2..body + 4].try_into().ok()?);
                rate = u32::from_le_bytes(b[body + 4..body + 8].try_into().ok()?);
                let bits = u16::from_le_bytes(b[body + 14..body + 16].try_into().ok()?);
                if channels != 1 || bits != 16 {
                    return None;
                }
            }
            b"data" => {
                // Some writers stream with a bogus size; clamp to what we have.
                let end = body.saturating_add(size).min(b.len());
                let samples = b[body..end]
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                    .collect();
                return (rate > 0).then_some((samples, rate));
            }
            _ => {}
        }
        pos = body + size + (size & 1);
    }
    None
}

/// Turn model/telemetry text into something that sounds right when spoken.
pub fn normalize(text: &str) -> String {
    // Drop markdown decoration and anything that would break the line protocol.
    let stripped: String = text
        .chars()
        .map(|c| match c {
            '*' | '`' | '#' | '_' | '>' | '|' | '~' => ' ',
            '\r' | '\n' | '\t' => ' ',
            '°' => '\u{1}', // placeholder, expanded below
            c => c,
        })
        .collect();
    let stripped = stripped.replace('\u{1}', " degrees").replace('%', " percent");

    let mut out: Vec<String> = Vec::new();
    for tok in stripped.split_whitespace() {
        let core_end = tok.trim_end_matches(|c: char| ".,;:!?)".contains(c)).len();
        let (core, tail) = tok.split_at(core_end);
        let core_trim = core.trim_start_matches('(');
        let head = &core[..core.len() - core_trim.len()];
        let spoken = match core_trim.to_ascii_lowercase().as_str() {
            "kt" | "kts" | "kias" => "knots",
            "ft" => "feet",
            "nm" => "nautical miles",
            "fpm" => "feet per minute",
            "aoa" => "angle of attack",
            "ias" => "indicated airspeed",
            "agl" => "A G L",
            "msl" => "M S L",
            "ils" => "I L S",
            "ins" => "I N S",
            "g" | "gs" if out.last().is_some_and(|p| is_number(p)) => "G",
            _ => core_trim,
        };
        out.push(format!("{head}{spoken}{tail}"));
    }
    out.join(" ")
}

fn is_number(s: &str) -> bool {
    s.trim_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_markdown() {
        assert_eq!(normalize("**Gear** down, `flaps` _set_"), "Gear down, flaps set");
    }

    #[test]
    fn expands_aviation_shorthand() {
        assert_eq!(
            normalize("IAS 350 kt, alt 5000 ft, AoA 12.5°"),
            "indicated airspeed 350 knots, alt 5000 feet, angle of attack 12.5 degrees"
        );
    }

    #[test]
    fn keeps_punctuation_and_collapses_whitespace() {
        assert_eq!(normalize("Bingo fuel.\n\nRTB (now)!"), "Bingo fuel. RTB (now)!");
    }

    #[test]
    fn empty_input_stays_empty() {
        assert_eq!(normalize("  \n * "), "");
    }

    #[test]
    fn parses_pcm_wav() {
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&40u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&22050u32.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4u32.to_le_bytes());
        wav.extend_from_slice(&16384i16.to_le_bytes());
        wav.extend_from_slice(&(-16384i16).to_le_bytes());
        let (samples, rate) = parse_wav(&wav).unwrap();
        assert_eq!(rate, 22050);
        assert_eq!(samples, vec![0.5, -0.5]);
    }

    #[test]
    fn rejects_garbage_wav() {
        assert!(parse_wav(b"not a wav file at all, really, definitely not......").is_none());
    }

    /// Plays real audio: `cargo test live_speech -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_speech() {
        let start = std::time::Instant::now();
        let s = Speaker::new(TtsConfig::default()).unwrap();
        println!("ready after {:?}", start.elapsed());
        s.say("Backseater online. Radio check.");
        s.say("This sentence should be cut off by the next call.");
        let t = std::time::Instant::now();
        s.say_now("Pull up, pull up! Altitude 500 ft AGL.");
        s.drain();
        println!("interrupt call to done {:?}", t.elapsed());
    }
}
