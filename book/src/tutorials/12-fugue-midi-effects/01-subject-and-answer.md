# Write a subject and derive an answer

Listen for the two quick notes after the opening A. In `"a4 [c5 b4]
..."`, C and B share the same time as A on its own. Each quoted line
fills one bar.

Save the four bars in `fugue.neu`.

```neume
@bpm 92
@meter 4/4
@bars 4

let subject = pattern [
    "a4 [c5 b4] c5 [d5 e5]"
    "e5 [d5 c5] b4 [a4 g4]"
    "a4 [b4 c5] d5 e5"
    "[d5 c5] b4 a4 a4"
]

voice soprano on synth = subject
```

```sh
neume play fugue.neu --output fugue.wav --seconds 11
```

Transpose the subject up a fifth (seven semitones) to get a *real
answer* on E. Add `answer` after `subject` and replace the voice
declaration.

```neume
let answer = subject |> transpose(7)
voice soprano on synth = subject >> answer
```

Set `@bars` to `8` and render for 21 seconds. You should hear that same
pair of short notes in the second phrase, now G and F sharp. If you have
trouble picking them out, play A, C, B and then E, G, F-sharp on their own,
giving the last two notes of each figure half a beat each.

[Subject and answer source with an organ preset](https://github.com/neume-lang/neume/blob/main/examples/book/fugue/01-subject-and-answer.neu) ·
[Stagger the three entrances](02-three-voice-exposition.md)
