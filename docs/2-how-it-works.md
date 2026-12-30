# How it works

## The pieces

```
DCS --(Lua exporter, UDP 127.0.0.1:7779)--> Backseater --> Piper voice + radio effect --> speakers
                                                  ^
microphone --> whisper --> manual search --> claude -p
```

## Flight callouts

1. A small Lua script inside DCS sends a snapshot of your flight about ten times a second:
   speed, height, angle of attack, G, fuel, gear, warning lamps, ordnance, countermeasures,
   radar warning and nearby aircraft.
2. Backseater runs a set of small checks against every snapshot. Each check watches for one
   condition, such as sink rate above a limit or fuel below bingo.
3. When a check fires, Backseater picks a random line for that callout from `lines.json`, so it
   does not repeat itself, and speaks it.
4. Urgent calls (pull up, missile launch, gear) cut off whatever is being said. Normal calls queue.
5. Most calls repeat while the problem lasts, at an interval you can change, and stop when it clears.

## The voice

Speech comes from **Piper**, an offline neural voice. The audio is then run through a radio
effect: a narrow band-pass, light compression and grit, a faint carrier hiss, and a squelch burst
when it keys up and a tail when it lets go.

## Voice questions

1. **Record.** While you hold the push-to-talk binding, the microphone is recorded.
2. **Transcribe.** When you let go, **whisper** (speech recognition built into the program)
   turns the audio into text on your machine.
3. **Search.** The question is matched against the manuals for the current aircraft. The PDFs and
   HTML guides in `supporting_files/module_docs/<aircraft>/` are read once, cut into passages and
   ranked by keyword. Every document that matches gets a fair share of the places, so a big manual
   cannot crowd out a small guide.
4. **Ask.** The best passages go to your local `claude` command with a strict instruction: answer
   only from these excerpts, keep it to a few spoken sentences, and say so if the answer is not
   there.
5. **Remember.** The last few questions and answers are shown to Claude with each new question, and a short follow-up like "next" is searched together with the earlier topic. That is how a long procedure can be read out a few steps at a time.
6. **Speak.** The answer is spoken, and logged in the window. The line under "Ask the manual"
   lists which documents and pages it looked at.

Only one module is searched at a time (the aircraft you are flying, or the one you pick in the Manual list), so the F-16 never sees the C-130J manual.

## Settings and files

- `supporting_files/settings.json` holds the shared thresholds and timings. Each aircraft can have its own `supporting_files/lines/<aircraft>/settings.json`, which loads automatically when DCS reports that aircraft and is what the Settings tab saves to. An aircraft without one uses the shared file.
- `supporting_files/lines/<aircraft>/lines.json` holds the wording of each callout.
- `supporting_files/ptt.json` holds the push-to-talk binding.
- `supporting_files/module_docs/<aircraft>/` holds the manuals.

Anything missing from a file falls back to its default.
