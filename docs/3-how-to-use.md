# How to use it

## Set up once

1. **Install the exporter.** Copy `supporting_files/backseater_export.lua` to
   `Saved Games\DCS\Scripts\`, then add this line to the end of `Saved Games\DCS\Scripts\Export.lua`
   (create the file if you do not have one):

```
pcall(function() local l=require('lfs'); dofile(l.writedir()..[[Scripts\backseater_export.lua]]) end)
```

2. **Restart DCS.** It only loads the exporter at startup.
3. **Start Backseater**, then load into an aircraft. The dot at the top turns green and says
   "DCS connected" once data arrives.

## The Dashboard

- **Live readouts:** height, airspeed, Mach, angle of attack, G, vertical speed, fuel, gear, speed
  brake, guns, weapons and countermeasures.
- **Warning lights:** lit lamps are named, or "all off".
- **Ask the manual:** shows the push-to-talk key and what it is doing.
- **What the backseater said:** everything it has said, newest first. Red is urgent, grey was muted.
- **Callouts (right):** every callout in collapsible groups. Untick one to silence it, use a
  group's All on / All off, or type in the filter box. Press Save to keep your choices in that
  aircraft's `lines.json`; Load reads it back. It loads by itself when DCS reports that aircraft.
- **Mute** (top right) logs callouts but does not speak them.

## Asking the manual

1. Hold the push-to-talk binding. The default is **Space**. The status says it is listening.
2. Ask your question in plain words: "How do I align the INS?", "What are the HARM modes?"
3. Let go. It transcribes, looks it up and answers out loud. It takes a few seconds.

Tips:

- Say the weapon or system name clearly. Names like AMRAAM, HARM, JDAM and TGP are helped along.
- Ask one thing at a time. Short, specific questions find the right page best.
- If it says it could not find the answer, rephrase using the words the manual would use.
- Pressing the key again while it is speaking cuts it off.
- Space is also a DCS key. Bind push-to-talk to a spare **HOTAS button** instead.

## Changing the push-to-talk binding

On the Settings tab (or the Dashboard), click **Change…**, then press the key or the stick or
throttle button you want. Esc cancels. **Reset** goes back to Space. Joysticks must be visible to
Windows (check `joy.cpl`).

## The Settings tab

Every number the app uses is here, grouped by topic, each with its unit and a one-line
explanation. Edit a value, then click **Apply and save**. Changes apply immediately, except a few
marked "Restart required". **Revert** drops your edits and **Reset all to defaults** restores
everything. Units are imperial: feet, knots, pounds, feet per minute and nautical miles.

## A desktop shortcut

On the Settings tab, **Launcher → Create desktop shortcut** puts Backseater on your desktop with
its icon. To pin it, right-click the shortcut, choose *Show more options*, then *Pin to taskbar*.

## Changing what it says

Open `supporting_files/lines/<aircraft>/lines.json`. Each callout has an `enabled` flag and a list
of lines; one is picked at random each time. Edit the lines to change its personality.

## Choosing the manual

Under "Ask the manual" there is a **Manual** list. **Auto** follows the aircraft DCS reports, so
the F-16C and C-130J pick their own manuals. Choose a module from the list to ask about it
without being in it, for example while planning on the ground, or for a module that has manuals
but no callouts. Your choice is remembered. Switching module starts a fresh conversation.

## Follow-up questions and long procedures

Backseater remembers the last few questions and answers, so you can talk to it naturally:

- A long procedure is read out a few steps at a time. Say **"next"** for the following steps,
  **"repeat"** to hear the last ones again, or **"go back"**.
- Short follow-ups such as "and for the other mode?" keep the same topic.
- Say **"start over"** or **"new topic"**, or click **New conversation**, to forget what you were
  talking about. It also forgets after 15 minutes of quiet, or when you change the manual.

Settings → Voice questions has the controls: how many turns it remembers, how long, how many
steps it reads at a time, and how many extra manual passages a follow-up gets. For a very long
procedure (a full cold start), raise **passages** so more of the manual is in view.

## Adding a manual or a new module

Drop PDF or HTML files into a folder under `supporting_files/module_docs/`, for example
`supporting_files/module_docs/fa18c/`. The folder appears in the **Manual** list (it may take a
couple of seconds). It is read once, cached, and re-read if a file changes.

- A module needs only manuals: no callouts or telemetry are involved. Think of it as a person on the
  ground reading the manual to you.
- A manual saved as many HTML pages works too: copy the whole folder (sub-folders are searched).
  Menus and footers are ignored. Pages named index, search, 404, print_page and test are skipped.
- To set the name shown in the list, put a one-line `name.txt` in the folder. Otherwise the
  folder name is tidied up (`fa18c_hornet` becomes "FA18C Hornet").
- In Auto mode, a folder is matched to DCS when its name is the start of the DCS aircraft name,
  ignoring dashes and underscores (`fa18c` matches `FA-18C_hornet`).
