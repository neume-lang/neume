# Neume

Neume is a language for composing and performing music. Write patterns,
arrange sections along a timeline, or build clips to launch onstage. A
`.neu` score can produce MIDI, notation, and rendered audio, or run in a
live session.

## Start with a sound

Render a short pattern to WAV with the built-in synth. Then add a voice
and route it to play on a timeline or launch as a clip.
[Your first sound](tutorials/01-first-sound.md) · [Your first track](tutorials/02-first-track.md)

## Choose a path

| If you want to… | Read |
| --- | --- |
| Write and hear a piece | [Tutorials](tutorials/index.md) |
| Rework a phrase or put it under a physical control | [Worked language examples](how-to/worked-language-examples.md) |
| Solve one task, such as routing MIDI or rendering stems | [How-to guides](how-to/index.md) |
| Find a command, syntax form, or wire format | [Reference](reference/index.md) |
| Find a feature by topic | [Feature map](reference/feature-map.md) |
| Understand how scheduling, realization, or translation works | [Explanation](explanation/index.md) |

A harmonic frame can allow several voicings. A package supplies the
rules, realization chooses a voicing, and scheduling assigns times to
its events. You can change the rules and keep the harmonic frame.
[The realization boundary](explanation/realization-boundary.md)

## Check your setup

Neume is prerelease software. Its language, APIs, schemas, project formats,
and package boundaries can change between versions. Check device, plugin,
and application requirements before you use a live workflow.
[Feature availability](reference/roadmap-boundaries.md)

Mathematical pages use $\Gamma \vdash e : \tau$ for a typing judgment
and $\llbracket e \rrbracket\,\rho$ for an expression’s meaning in an
environment. Rust crate names use hyphens, as in `neume-core`. Module
paths use Rust's `::` notation.

Neume is available under the [MIT License](https://github.com/neume-lang/neume/blob/main/LICENSE).
[Contributing](https://github.com/neume-lang/neume/blob/main/CONTRIBUTING.md)
