# What Backseater is

Backseater is a talking copilot for **DCS World**. It sits in the back seat while you fly the
**F-16C Viper** (and, in a lighter way, the **C-130J Hercules**), watches your flight data, and
speaks up over a radio-filtered voice when something needs your attention. You can also ask it
questions out loud and it answers from the aircraft manuals.

## What it does for you

- **Calls out problems and events.** Sink rate and pull up, gear not down, over-G, high angle of
  attack, overspeed, bank angle, flameout, bingo fuel and time to bingo, warning lights, radar
  warning lock and missile launch, guns and weapons, chaff and flares running low or out.
- **Calls the landing.** Radio altitude on final (500, 250, 100, 50, 30, 10 feet), fast or slow by
  angle of attack, and speed brake still out.
- **Reports traffic.** Other aircraft nearby, friendly and hostile, with bearing and altitude.
- **Chats when it is quiet.** An occasional dry remark when nothing is going on.
- **Answers questions from the manual.** Hold the push-to-talk binding, ask, let go. It looks in
  the manuals for the aircraft you are flying and answers out loud.

## What it needs

| Thing | Why |
|---|---|
| DCS World with the exporter script installed | Sends your flight data to Backseater |
| `supporting_files/` next to the program | The voice, speech recognition model, manuals and settings |
| `claude` (Claude Code), logged in | Answers manual questions, using your own plan |
| `pdftotext` | Reads the PDF manuals |
| A microphone | For voice questions |

Everything else runs on your own computer. Flight callouts need no internet and no account. Only
the manual answers go through Claude.

## What it is not

It does not fly the aircraft or press cockpit switches. It listens, watches and talks. Its
knowledge of the cockpit comes from the manuals in `supporting_files/module_docs/`, so it can only
answer what those documents say, and it will tell you when it cannot find something.
