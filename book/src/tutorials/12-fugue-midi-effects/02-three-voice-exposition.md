# Stagger the three entrances

Give the subject to the soprano and the answer to the alto. Replace the
one voice declaration with these two. The alto waits four bars, then
enters just as the soprano finishes the subject.

```neume
voice soprano on synth = subject
voice alto on synth = rest(4) >> answer
```

A *countersubject* is a melody that accompanies the subject or answer.
Here the soprano repeats a one-bar figure throughout the four-bar
answer. Put the `let` before the voices and update the soprano.

```neume
let countersubject = "c5 [d5 e5] b4 a4" |> repeat(4)
voice soprano on synth = subject >> countersubject
```

For the bass entrance, use the subject again, an octave lower. Add this
after the alto and set `@bars` to `12`.

```neume
voice bass on synth = rest(8) >> (subject |> octave(-1))
```

Render for 32 seconds and listen for the three opening pitches (A4, E5,
and A3). Now try `rest(3)` in the alto. Where does the high E fall against
the last bar of the soprano subject? If the parts are hard to tell apart,
comment out the bass and give the alto a different synth preset. The
linked example also gives the upper voices something to play over the
bass's entrance.

[Three-voice source](https://github.com/neume-lang/neume/blob/main/examples/book/fugue/02-three-voice-exposition.neu) ·
[Change velocity and timing](03-midi-effects.md)
