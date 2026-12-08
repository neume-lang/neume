# Record audio input as a clip

To record a microphone into the clip grid, open a TUI session with an audio
input profile. Arm the track, play the phrase, then disarm the track to
finish the take. [Configure duplex audio](configure-duplex-audio.md)

## In the TUI improv mode

Press F2 to enter improv mode. For a track named `lead`, enter
`:rec arm lead`, play the phrase, then enter `:rec disarm lead`.

You can also move to the track and press `r` to arm or disarm it. One track
records at a time. When you arm a second track, the first track's take ends.

If you use a profile with named input buses, give `lead` an
`AudioCaptureRoute` in the session. The route chooses which bus to record.
For instance, you might have separate input buses for the voice and the room
mic and want this track to take only the voice. [Physical channel maps](../reference/audio-profiles.md#explicit-physical-channel-maps)

## Play and save the take

A successful recording appears in the track's first empty clip slot.
Move to that cell and press Enter. The clip begins at the next launch
boundary for that session. If you don't hear the take, check that the clip
appeared, then check the input and capture route.

With a source named `song.neu` saved to disk, the recording goes in
`song.assets/` as a WAV. The first take on track zero, for instance, is
`track0_take_1.wav`. Save a `.neume-project` snapshot and keep it with the
source and assets if you want to reopen the clip.
[Save and load a runtime project](save-load-project.md) ·
[TUI commands](../reference/tui.md)
