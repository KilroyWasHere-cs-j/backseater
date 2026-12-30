# Backseater

A talking copilot for the **DCS World F-16C**. It watches your live flight data and speaks
up, over a radio-filtered voice, when something needs attention: sink rate, gear, bingo
fuel, warning lights, RWR threats, weapons and countermeasures, and the occasional dry
remark when everything is quiet.

Flight callouts run locally and offline, with no cloud service or API key. The optional voice
questions use speech recognition on your machine and your own Claude Code login to answer from
the aircraft manuals.

```
DCS  --(Lua exporter, UDP 127.0.0.1:7779)-->  backseater  -->  Piper TTS + radio effect  -->  speakers
```

## What it calls out

| Area | Callouts |
|---|---|
| Landing | Radio altitude on final (500, 250, 100, 50, 30, 10), fast or slow by AoA, speed brake out, gear not down |
| Flight | Sink rate and pull up, over-G, high AoA, overspeed, gear speed, bank angle, flameout, motion start |
| Fuel | Bingo, plus ten and five minutes to bingo from the measured burn rate |
| Warning lights | All 8 telelights and 24 caution-panel lights, named, reminded every 45 s while lit |
| Weapons | Guns firing and empty, weapon away, stores jettisoned, winchester |
| Threats | RWR lock ("spike") and missile launch |
| Countermeasures | Low and out, for chaff and for flares (each "out" is called once) |
| Chatter | A random unprompted comment every few minutes when things are calm |

Each callout picks a random line from [`supporting_files/lines/f16/lines.json`](supporting_files/lines/f16/lines.json),
so it doesn't repeat itself. Edit the lines to change the personality.

## The window

Running the app opens a small window with the DCS connection status, live readouts, lit
warning lights, a log of everything said, a mute switch, a hold-to-talk button for manual
questions, and a checkbox for every callout.

## Setup (Windows)

You need [Rust](https://rustup.rs/) and DCS World with the F-16C.

**1. Install the exporter.** Copy
[`supporting_files/backseater_export.lua`](supporting_files/backseater_export.lua) to
`Saved Games\DCS\Scripts\`, then add this line to the **end** of
`Saved Games\DCS\Scripts\Export.lua` (create the file if you don't have one):

```lua
pcall(function() local l=require('lfs'); dofile(l.writedir()..[[Scripts\backseater_export.lua]]) end)
```

It chains with any other export scripts you use. Restart DCS afterwards, since DCS only
loads it at startup.

**2. Get the voice.** Download [Piper](https://github.com/rhasspy/piper/releases) (the
Windows build) and the `en_US-ryan-high` voice from
[rhasspy/piper-voices](https://huggingface.co/rhasspy/piper-voices/tree/main/en/en_US/ryan/high),
and lay them out like this (this folder is git-ignored):

```
supporting_files/tts/
  piper/piper.exe          (and the rest of the Piper folder)
  en_US-ryan-high.onnx
  en_US-ryan-high.onnx.json
```

**3. Run it.**

```powershell
cargo run --release
```

Start the app, then fly. The status dot turns green once DCS is sending data.

## Asking the manual (voice)

Optional. Hold **Scroll Lock** (works while DCS has focus) or the window's **Hold to talk**
button, ask a question, and release. Your question is transcribed locally with whisper.cpp (via whisper-rs),
matched against the manuals for the aircraft you are flying, answered by your local `claude`
CLI, and spoken back. Answers come only from those manuals; if the answer isn't in them it
says so. Both question and answer appear in the log.

```
mic --> whisper-rs --> search manuals/<aircraft> --> claude -p --> Piper --> speakers
```

The manuals live in `supporting_files/module_docs/<aircraft>/` (`f16` and `c130j`), as PDF
or HTML. A question only ever sees the folder for the current aircraft. To add a manual,
drop it in the folder.

Setup:

1. Speech recognition runs inside the app through `whisper-rs`, which compiles whisper.cpp,
   so building needs [LLVM](https://github.com/llvm/llvm-project/releases) (set
   `LIBCLANG_PATH` to its `bin` folder) and [CMake](https://cmake.org/download/) on `PATH`.
   Download a model such as
   [`ggml-base.en.bin`](https://huggingface.co/ggerganov/whisper.cpp/tree/main) into
   `supporting_files/stt/` (git-ignored).
2. PDFs are read with `pdftotext` (Xpdf or Poppler). Put it on `PATH` or in
   `supporting_files/pdftotext/`. The extracted text is cached in `module_docs/*/.cache/`
   and rebuilt if a manual changes. The first load of a big manual takes a few seconds.
3. Install [Claude Code](https://claude.com/claude-code) and log in. Set `BACKSEATER_MODEL`
   to change the model (default `sonnet`). To change the key, edit `PTT_VIRTUAL_KEY` in
   `src/dcs/assistant.rs`.

Without the model file, the rest of the app works as before and the window says why
voice questions are off.

## Switching callouts off

In the window, untick a callout (this lasts until you close the app). To make it permanent,
edit `lines.json`:

```json
"guns": { "enabled": false, "lines": ["Guns.", "Guns, guns."] }
```

## How it works

- `supporting_files/backseater_export.lua` sends a JSON snapshot about ten times a second:
  flight data, the 32 F-16 warning lamps, ordnance, countermeasures and RWR contacts.
- `src/dcs/checks.rs`, `flight.rs` and `armament.rs` hold the checks. Each implements one
  small `Check` trait and returns the callouts it wants made.
- `src/dcs/chatter.rs` makes the random comments, only when things are calm.
- `src/ai/` turns a line into speech: Piper for the voice, then a band-pass, compression and
  squelch to make it sound like a radio.
- `src/ai/stt.rs` records the mic and runs whisper; `manual.rs` extracts, chunks and ranks
  (BM25) manual text; `ask.rs` sends the best passages to `claude -p`; `src/dcs/assistant.rs`
  ties it together on its own thread so slow answers never delay callouts.

## Caveats

- **Not all data is verified in flight.** The ordnance, RWR and warning-lamp readings use
  DCS APIs whose F-16C behaviour hasn't been confirmed in a live flight. The console prints `[lamps]` and
  `[armament]` lines when those values change; if one shows `?`, that callout can't work yet.
- Windows only for now (the voice player, push-to-talk key and paths assume it).
- Manual answers are only as good as the keyword search and the speech recognition; a
  vague or misheard question may get "I could not find that in the manual".
- Callout toggles in the window are not saved between runs.

## Development

```powershell
cargo test
```

Released under the [MIT License](LICENSE). This is a hobby project and is not affiliated with Eagle Dynamics.
