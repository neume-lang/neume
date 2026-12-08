# Connect Neume to another music tool

For DAW editing, export note tracks. Include aligned audio if you need to
hear the original sound alongside the edit. If your host will render
prepared Neume events, start with the two shared scores and compare the
reference renders with the output of your callbacks.
[Prepared schedules and C fixtures](shared/README.md)

| Host | What to try |
| --- | --- |
| [DAW](daw/README.md) | Open MIDI or MPE to edit notes, an RPP with one MIDI track per voice, or DAWproject with the rendered stems |
| [JUCE](juce/README.md) | Play a prepared schedule through the reference processor's stereo output |
| [Max](max/README.md) | Inspect the sounding score over the companion, send a phrase cue over virtual MIDI, or render prepared events in MSP |
| [ES-9 or another DC-coupled interface](../../book/src/how-to/route-cv-in.md) | Calibrate an audio input and let an LFO choose the reply at each downbeat |
| [MIDI calibration provider](foreign-midi/README.md) | Supply a 128-value curve from another application and prepare a controller route for a delay parameter |
| [VCV Rack](vcv-rack/README.md) | Use the stock MIDI patches or give each prepared role pitch, gate, and velocity CV |
| [Pure Data](pure-data/README.md) | Open gates from Neume's velocity events and send play, tempo, or parameter changes back |
| [SuperCollider](supercollider/README.md) | Let three Neume voices drive their own synth nodes and send controls from `sclang` |

For a session using an installed VST3, the Prophet-5 fugue directs
three voices to three Arturia Prophet-5 V instances. Set the
bundle paths for your own installation and use `neume plugin params`
to see the installed class's parameter names and identifiers.
[Prophet-5 fugue](vst3/prophet5-fugue/)

For Live transport and clip inspection, start with the Ableton guide.
For sharing a checked revision with an optional audio preview, use
the AT Protocol guide.
[Ableton Live](../../book/src/how-to/control-neume-from-ableton-live.md) ·
[AT Protocol](../../integrations/atproto/README.md)
