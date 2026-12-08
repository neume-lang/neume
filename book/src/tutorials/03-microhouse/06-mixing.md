# 6. Mix the kit and add an echo

The kick already has its own bus. Group the two remaining kit voices in
a *submix* so you can turn both down with one control, then send the pad
to a delay.

## Turn the kit down together

Add this declaration after the voices. You can leave the sections where
they are.

```neume
group kit_mix submix { hats snare } volume -8 pan 0.0
```

The group applies −8 dB to hats and snare together, preserving their
relative level. `pan 0.0` centers the submix.

```console
neume play microhouse.neu --output quieter-kit.wav --seconds 25
```

Compare the second beat of bar 0 in the two files. You should hear
the snare recede. The kick on the beat is a point of comparison
because it goes through the other bus.

## Give the pad an echo

A *send* copies the voice's signal to an effect. Declare a delay and
send some of `pad` to it. You will hear the echo over the original
signal.

```neume
send slap : delay time=0.369 feedback=0.30 mix=1.0
send pad -> slap amount=-12
```

I chose `time=0.369` to put the first echo about a dotted eighth
after the original. At 122 BPM a quarter note is 60/122 seconds.
We want three quarters of that, or about 0.369 seconds. With
`mix=1.0` the return consists of the delayed signal.

```console
neume play microhouse.neu --output mix.wav --seconds 25
```

If you have trouble picking out the echo, try `amount=-6`. This
sends more of the pad to the delay. You can return the effect to
its original level without altering where the echoes fall.

[Mix checkpoint on GitHub](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-06-mix.neu) ·
[Next, play and export the arrangement](07-performing.md) ·
[Effect chains](../../how-to/write-effect-chain.md)
