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
warning lights, a log of everything said, a mute switch, a status line for voice questions (hold the push-to-talk binding),
and collapsible groups of callout checkboxes.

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

**3. Build and run it.** Building needs [LLVM](https://github.com/llvm/llvm-project/releases)
(set `LIBCLANG_PATH` to its `bin` folder) and [CMake](https://cmake.org/download/) on `PATH`,
because speech recognition compiles whisper.cpp.

```powershell
cargo build --release
.\target\release\backseater.exe
```

Start the app, then fly. The status dot turns green once DCS is sending data. In the release
build no console window opens.

**4. Make a desktop shortcut (optional).** On the **Settings** tab, **Create desktop shortcut** puts
Backseater, with its icon (`supporting_files/icon.ico`), on your desktop. Use it from the release
build so the shortcut starts the fast one. To pin it, right-click the shortcut and choose
*Show more options*, then *Pin to taskbar* (Windows 11 won't let a program pin itself).

### What it needs to run

The program is a single `.exe` (whisper is built in), but it reads its voice, models and manuals
from a `supporting_files/` folder. It looks for that folder next to the `.exe`, then in the
folders above it (so `target\release\backseater.exe` finds the repo's copy). To move the program
elsewhere, copy `supporting_files/` beside it, or set the `BACKSEATER_HOME` environment variable
to the folder. Besides that you need DCS with the exporter installed, the `claude` command
(Claude Code, logged in) for manual questions, and `pdftotext` for the PDF manuals.


## Documentation

The **Help** tab in the app shows the guides, and they are plain Markdown in [`docs/`](docs/):
[what it is](docs/1-what-it-is.md), [how it works](docs/2-how-it-works.md),
[how to use it](docs/3-how-to-use.md) and [troubleshooting](docs/4-troubleshooting.md). They are built
into the program, so edit them and rebuild to change what the Help tab says.

## Asking the manual (voice)

Optional. Hold the push-to-talk binding (default **Space**, works while DCS has focus),
ask a question, and release. Your question is transcribed locally with whisper.cpp (via whisper-rs),
matched against the manuals for the aircraft you are flying, answered by your local `claude`
CLI, and spoken back. Answers come only from those manuals; if the answer isn't in them it
says so. Both question and answer appear in the log.

It remembers the last few questions, so a long procedure is read a few steps at a time: say
"next" to continue, "repeat" to hear it again, or "start over" to forget the topic. The **Manual**
list in the window follows the aircraft DCS reports, or lets you pick any module (A-10C, AH-64D and
F-100D manuals are set up this way); a new module
is just a new folder of manuals (no callouts or telemetry needed).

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
   to change the model (default `sonnet`).

Push-to-talk binding: click **Change…** next to the status line, then press the keyboard key or
the HOTAS/joystick button you want (Esc cancels). **Reset** goes back to Space. It is saved in
`supporting_files/ptt.json`. Space is also a DCS key, so you will probably want a spare stick
or throttle button instead. Joysticks are read through the Windows game-controller API
(up to 16 devices, 32 buttons each), so they must show up in `joy.cpl`.

Without the model file, the rest of the app works as before and the window says why
voice questions are off.

## Settings

Every threshold, timing and name is in `supporting_files/settings.json` (created with all the
defaults the first time you run the app; git-ignored). Edit it by hand, or use the
**Settings** tab in the window: every value has a field, its unit and a one-line explanation,
and **Apply and save** takes effect immediately. All units are imperial: feet, knots, pounds,
feet per minute, nautical miles (DCS reports metric; it is converted for you). A value missing from the file keeps its
default, and **Reset all to defaults** puts everything back.

| Section | What it covers |
|---|---|
| Sink rate and pull up | descent-rate envelope, repeat times |
| Flight limits | over-G, AoA, overspeed, gear speed, bank, flameout |
| Landing | gear warning, approach slow/fast AoA, speed brake on final |
| Fuel | bingo (pounds), re-arm, time-to-bingo calls and how burn rate is measured |
| Warning lights | when a lamp counts as lit, debounce, reminders |
| Taxi and motion, Weapons and threats, Traffic calls, Random chatter | the matching callouts |
| Voice questions | recording length, passages sent, Claude model, whisper model and language |
| Backseater voice | Piper voice, pace, volume, radio effect |
| Application | how often flight data is checked |

A few settings (the voice model files, speech pace and volume) are read at startup and say
"Restart required" in their help. The push-to-talk binding is chosen with **Change…** and lives in
`ptt.json`. The radio-altitude call heights (500, 250, 100, 50, 30, 10 ft) and the wording of every
callout (`supporting_files/lines/`) are separate files, not settings.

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
- Windows only for now (the voice player, push-to-talk key, shortcut buttons and paths assume it).
- Manual answers are only as good as the keyword search and the speech recognition; a
  vague or misheard question may get "I could not find that in the manual".
- Callout toggles in the window are not saved between runs.

## Development

```powershell
cargo test
```

Released under the [MIT License](LICENSE). This is a hobby project and is not affiliated with Eagle Dynamics.
