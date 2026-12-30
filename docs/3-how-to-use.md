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
  group's All on / All off, or type in the filter box. This lasts until you close the app; to
  make it permanent, set `"enabled": false` for that callout in `lines.json`.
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

## Adding a manual

Drop a PDF or HTML file into `supporting_files/module_docs/<aircraft>/` (`f16` or `c130j`) and
restart. It is read once and cached, and rebuilt if the file changes.
