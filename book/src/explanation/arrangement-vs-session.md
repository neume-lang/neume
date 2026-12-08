# Arrangement vs session

Use an *arrangement* for named sections on a fixed bar grid, as in the
timeline in Pro Tools or Logic. Use a *session* for a matrix of launchable
loops, as in Ableton Live. The runtime selects a mode from the declarations.
One `.neu` file can contain both sections and loops.

## In plain terms

The same voices can be:

- Played in order, with explicit start / end bars per section. That is an **arrangement**.
- Held in cells that the operator triggers manually. That is a **session**.

Most studio composition uses arrangement. Most live performance uses session. Both modes live in the same `LiveRuntime`; the difference is which declarations are in your `.neu` file.

## Arrangement mode

A program with `section` declarations and no `loop` declarations is an arrangement. The voices play through their explicit segment plans (the `>> rest(N) >> ...` arithmetic) once and end:

```neume
voice kick on drums = "bd ~ bd ~" |> repeat(128)
section 'main' bars 0..128 voices all
```

`neume play` on this program plays through 128 bars and exits. The audition mode is `Arrangement` (auto-detected by `crates/neume-cli/src/play.rs`).

`--loop` forces it to repeat once. For deeper looping, write the repeat explicitly into the voice's segment plan.

## Session mode

A program with `loop 'NAME' voices [...]` declarations is a session. Each loop becomes a launchable cell in the scene-grid widget:

```neume
voice kick on drums = "bd ~ bd ~"
voice hat on drums = "hh*8"
voice bass on bass = "a2 c3 a2 e3"
loop 'A' voices [kick, snare, hat]
loop 'B' voices all
```

`neume play` on this program launches the first loop and holds; the loop repeats until Ctrl-C. The audition mode is `Session`.

In the TUI, improv mode (F2) shows the scene grid. The operator launches loops with Space; each launch fires on the next bar boundary at the session's launch-quantize setting.

## Audition mode (no sections, no loops)

A program with only voices, no `section` or `loop`, is an *audition*. The runtime synthesises a default `'default'` scene that holds every voice and loops. Useful for sound-design iteration:

```neume
@bpm 120
instrument pad = synth :warm_pad
voice tone on pad = "60"
```

`neume play` on this plays the held tone until Ctrl-C.

## Mixing arrangement and session

In a file with both `section` and `loop` declarations, sections drive
arrangement playback and loops remain available for launch.
The following excerpt is from `examples/small/sections/section_and_loops.neu`.

```neume
voice kick  on drums = "bd ~ bd ~"
voice snare on drums = "~ sd ~ sd"
voice hat   on drums = "hh*8"

section 'main' bars 0..16 voices [kick, snare, hat]

loop 'A' voices [kick, snare, hat]
loop 'B' voices all
```

`neume play` defaults to the arrangement (Section mode). With `--scene A`, it launches loop `'A'` instead. The TUI's improv mode shows both: the section timeline at the top, the scene grid for live launching at the right.

## When to choose which

| Use case | Mode |
| --- | --- |
| A finished piece that should play through end to end. | Arrangement |
| Live-coding a track from scratch in front of an audience. | Session (start small, add loops as you go). |
| Studio composition where you iterate on a 4-bar idea. | Audition (no sections, no loops; just voices). |
| A DJ-style live set where you switch between several prepared pieces. | Multiple session files, one per piece. |
| Soundtrack work where sections have to land on specific cues. | Arrangement with named sections at the cue bars. |

## The semantic difference

In the categorical view (see [Reference: free hierarchy](../reference/recipes.md) and [Explanation: free hierarchy](./free-hierarchy.md) for the formal version):

- An **arrangement** is a *linearised* hierarchy: the voices live as initial-algebra paths over time, with sections projecting them to the top level. Playback is a fold.
- A **session** is the *coalgebraic* dual: each loop is a co-iteration step, the launcher chooses which step to advance, and the resulting trace is a stream.

The audition mode is the degenerate case where the coalgebra has one cell and the launch is implicit at startup.

The schedule pass at [`crates/neume-dsl/src/schedule.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/schedule.rs) implements both: arrangement-mode schedules emit a finite event list per voice; session-mode schedules emit a generator that the launcher iterates.

## Tempo and meter

Both modes share the program's `@bpm` and `@meter`. Per-section tempo changes (`tempo at bar 16 ramp to 130 over 8 bars`) apply only in arrangement mode; sessions inherit the program's static tempo.

## See also

- [Reference: declarations](../reference/declarations.md) for the `section`, `loop`, `scene` syntax.
- [Tutorial: arrangement chapter](../tutorials/03-microhouse/05-arrangement.md) for arrangement walkthrough.
- [Tutorial: TUI tour](../tutorials/05-tui-tour.md) for the session-view improv mode.
- Implementation: [`crates/neume-live/src/session.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/session.rs).
