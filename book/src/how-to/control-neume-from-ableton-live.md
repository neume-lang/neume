# Control Neume from Ableton Live

The Max for Live example listens to Live's transport through the *Live
Object Model* (LOM) and sends OSC start and stop messages to Neume.
Test the patch in an empty Live Set first.
[Live Object Model][lom] · [Song][song]

## Map Live transport to OSC

From a Neume checkout, start the example with your audio profile.

```console
cargo run --locked -p neume-live --example ableton_osc_edge -- PROFILE.toml
```

Neume loads a four-bar score with playback stopped and prints the loopback
address `127.0.0.1:9002`. Leave the process running while you set up Live.
[Set up an audio profile][profile]

1. Add a Max Audio Effect to an audio track in an empty Live Set and open
   the effect's editor.
2. Open `integrations/ableton-osc/neume-transport.maxpat` in Max. Copy its
   boxes and wires into the effect, leaving the existing audio connections
   in place, then lock the patch.
3. Turn on **Follow Live** in the patch. Press Play in Live and listen to
   the Neume score. Stop Live and check that Neume stops as well.

`live.thisdevice` resolves `live_set`. A `live.observer` watches its
`is_playing` property, and `udpsend` sends a *trigger* whenever the state
changes. The transport state selects the trigger address. Both triggers take zero
arguments.
[Max for Live initialization][device] · [Max 8 observer][observer] ·
[Max 8 UDP sender][udp] · [Neume OSC controls][osc]

| State in Live | Address |
| --- | --- |
| Playing | `/transport/play` |
| Stopped | `/transport/stop` |

Follow is off when you open the patch. If you disable it while Neume is
playing, stop Neume separately or re-enable Follow and stop Live. Press Enter
in the Neume terminal to end the test and read `Transport writes admitted to
the runtime`. If the count is zero, check the Follow toggle and the UDP
port in both programs. To share tempo, beat, and phase, set up Link in
addition to sending the transport triggers. [Synchronize with Link][link]

## Send a phrase cue from a clip

Use the MIDI patch bay in Downbeat Reply and set `input knob` to the
virtual MIDI port you send to from Live. Enable **Track** for that
port's output in Live's MIDI settings. On a MIDI track routed to the
port, make a two-bar clip. In the clip envelope chooser, select
**MIDI Ctrl** and CC 22. Start with a low value such as 24. Put a high
value such as 112 near the end of the first bar, before Neume's next
downbeat. Leave the values at each level long enough to hear a full
reply.
[Live's MIDI settings](https://help.ableton.com/hc/en-us/articles/209774205-Live-s-MIDI-Settings) ·
[MIDI controller envelopes](https://www.ableton.com/en/live-manual/12/clip-envelopes/)

Use Link if you want Live and Neume to share beat and phase. In Neume,
watch for Plain and Tuck in the TUI scene grid. CC 22 changes the
phrase's contour, landing and echo at the next Neume downbeat.
[Downbeat Reply patch](route-cv-in.md#use-a-midi-knob) ·
[Synchronize with Link][link]

## Inspect a clip

Select a clip in Live and click the patch's clip inspection button.
`live.object` prints the `getinfo` response for `live_set view detail_clip`
to the Max Console. This lets you see the properties exposed by the build
you have open. [Song.View][song-view] · [`live.object`][live-object]

For instance, the Live 13 beta notes describe `midi_clip_type`. A Step
Sequencer clip doesn't expose the ordinary MIDI note calls described for a
MIDI Notes clip. If you need those calls, establish the clip type first.
You can convert a copy in Live, then check which events and step behavior
were retained. [Live 13 beta release notes][live-13-notes]

## Compatible Live versions

The patch uses the observer and UDP interfaces documented in Max 8 and Max
9. The repository tests check the patch wiring and the receiver's two
triggers. On the build you intend to use, check that you can hear Neume
start and stop with the Set you intend to play.
[Which Max comes with Live][max-versions] · [Ableton's Live 13 schedule][live-13]

| Your setup | What to use |
| --- | --- |
| Live 10 or 11 with Max for Live | The patch through the Max 8 interfaces. |
| Live 12 with Max for Live | The patch through the bundled Max 9. |
| Live 13 public beta with Max for Live | Check the transport and inspect the properties of your clip type on the build you have. |
| Live with Link or an edition without Max for Live | Use Link for tempo and phase, available from Live 9.6. |
| Live 12.4 or later with Link Audio | Use the optional Link provider after checking the peer setup. |
| MIDI export from Live | Neume reads the timing from the file. Live 13 writes 480 ticks per quarter note where earlier exports used 96. |

[Link availability][link-faq] · [Link Audio availability][link-audio] ·
[Live 13 beta release notes][live-13-notes]

If you use AbletonOSC on Live 11 or later, map its `/live/...` paths to
Neume's `/transport/...` addresses explicitly. The Max patch already makes
the two mappings above. [AbletonOSC][ableton-osc] · [Extensions SDK preflight][sdk]

To drive the temporary override example from Live, send CC 74 or 71 to the
virtual MIDI port named in the score. The OSC patch can keep following Live's
transport while the MIDI route supplies control values.
[Temporary MIDI override](route-midi-in.md#shape-a-controller-range)

[lom]: https://docs.cycling74.com/apiref/lom/
[song]: https://docs.cycling74.com/apiref/lom/song/
[device]: https://docs.cycling74.com/reference/live.thisdevice/
[observer]: https://docs.cycling74.com/legacy/max8/refpages/live.observer
[udp]: https://docs.cycling74.com/legacy/max8/refpages/udpsend
[song-view]: https://docs.cycling74.com/apiref/lom/song_view/
[live-object]: https://docs.cycling74.com/reference/live.object/
[live-13-notes]: https://www.ableton.com/en/release-notes/live-13-beta/
[live-13]: https://www.ableton.com/en/shop/live-13/
[max-versions]: https://help.ableton.com/hc/en-us/articles/209772305-Recommended-Max-versions
[link-faq]: https://help.ableton.com/hc/en-us/articles/209776125-Link-features-and-functions-FAQ
[link-audio]: https://help.ableton.com/hc/en-us/articles/25425913328924-Link-Audio-FAQ
[ableton-osc]: https://github.com/ideoforms/AbletonOSC
[profile]: ../reference/audio-profiles.md
[osc]: ../reference/osc-control-input.md
[link]: sync-ableton-link.md
[sdk]: prepare-ableton-extensions.md
