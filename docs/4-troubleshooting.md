# Troubleshooting

## "Waiting for DCS" never turns green

- Check the exporter line is at the **end** of `Saved Games\DCS\Scripts\Export.lua`, and that
  `backseater_export.lua` is in the same folder.
- Restart DCS. It only loads the exporter at startup.
- Make sure nothing else is using UDP port 7779 on this machine.

## No voice at all

- Is **Mute** ticked? Muted callouts are logged but not spoken.
- Check the red message at the top of the window. If it says text-to-speech failed to start, the
  Piper files are missing: `supporting_files/tts/piper/piper.exe` and the `.onnx` voice files.
- Check your Windows output device and volume.

## Voice questions are off

The note under "Ask the manual" says why. Common causes:

- **Missing speech model.** The file named in Settings → Voice questions (default
  `ggml-base.en.bin`) must be in `supporting_files/stt/`.
- **No manual for this aircraft.** Pick a module in the **Manual** list, or add a folder of manuals
  under `supporting_files/module_docs/`. Aircraft without a folder get
  no manual answers.

## It hears nothing, or the wrong words

- Windows may be using the wrong microphone or have it muted. Check Sound settings → Input.
- The console line `[voice] recorded …s, level …` (visible only in a debug build) shows how loud
  the recording was. A level of 0.0000 means the microphone gave pure silence.
- A larger speech model (for example `ggml-small.en.bin`) is more accurate but slower. Put it in
  `supporting_files/stt/` and set the file name in Settings.

## "Could not find that in the manual"

- Rephrase with the words the manual uses (for example "inertial navigation system" as well as
  "INS").
- The manual may not cover it. Check the "Looked at" line to see what was searched.

## Manual questions fail or are slow

- `claude` must be installed, on your PATH, and logged in. Run `claude` once in a terminal.
- The first question after starting reads and indexes the manuals, which can take a few seconds.
  PDFs also need `pdftotext` (put it on PATH or in `supporting_files/pdftotext/`).
- Choose a faster model in Settings → Voice questions → model (for example `haiku`).

## It calls out too much, or too little

Open the Settings tab and adjust the threshold or repeat time. Or untick the callout on the
Dashboard. The help text under each setting says what it does.

## The shortcut starts a slow or missing program

The shortcut points at the program that was running when you made it. Make it from the release
build (`target\release\backseater.exe`), and keep `supporting_files/` beside it or in a folder
above it.
