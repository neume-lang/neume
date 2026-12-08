# Write an effect chain

Put a compressor *insert* in the kick's signal path. Use a *send*
from both the kick and lead to share a reverb on a *return* track.

## Insert effects on a track

Save this as `effects.neu`. The `fx` declarations name the voice
whose track they process.

```neume
percussion drums = kit :default
voice kick on drums = "bd ~ bd ~"
voice lead with synth :pluck = "c4 e4 g4 e4"
fx kick : compressor threshold_db=-14 ratio=2 attack_ms=20 release_ms=100
fx kick : saturator drive_db=6 mix=0.7
```

The order is compressor, saturator, then the kick fader. After
rendering it, comment out the saturator to hear what that second
stage contributes. [Effect properties](../reference/dsp-effects.md)

## Send-and-route pattern

Use one return for the room reverb and another for the slap delay. Set
the effects on the returns fully wet. The original tracks already
send their dry signals to the mix.

```neume
send room : reverb decay=2.2 damping=0.50 width=0.95 predelay_ms=30 mix=1.0
send slap : delay time_l_s=0.369 time_r_s=0.46 feedback=0.40 cross_feed=0.30 lp_hz=5000 hp_hz=200 mix=1.0

send kick -> room amount=-18
send lead -> slap amount=-21
send lead -> room amount=-15

section 'A' bars 0..4 voices [kick, lead]
```

Try changing only the lead's send to the room. You'll hear a change
in the lead's contribution to the reverb while the kick's send
stays at `-18` dB. Both signals go through the same reverb on their
way from the return to the master. [Bus routing](../reference/bus-targets.md)

## Automate a parameter

Use the name the effect exposes. For instance, `Feedback` belongs
to the delay return.

```neume
param room.'Dry/Wet' = lfo(rate=0.061, depth=0.08, center=0.32)
param slap.'Feedback' = lfo(rate=0.031, depth=0.18, center=0.42)
```

The right side supplies a modulator. For a plugin parameter, get
the exposed name with `neume plugin params`.
[Parameter declarations](../reference/declarations.md#param-mapping)

## Sidechain pump trick

If you want a periodic duck under the kick, try modulating the
gain of another voice. In the complete microhouse score, the kick
lands once a beat at 122 BPM. So we can set a saw LFO to
`122 / 60`, or about 2.033 cycles per second, on the sub's gain.

```neume
param sub.gain = lfo(rate=2.033, depth=0.120000, center=0.493333, shape=saw)
```

The normalized coordinates correspond to about 0.56 to 0.92 on
the synth's 0 to 1.5 gain range. Adjust `rate` if you change
the tempo. The LFO follows its own frequency.
[Mixing lesson](../tutorials/03-microhouse/06-mixing.md) ·
[Complete microhouse score](https://github.com/neume-lang/neume/blob/main/examples/compositions/microhouse_d_dorian.neu)
