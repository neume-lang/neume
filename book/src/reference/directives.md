# Directives

Directives configure the whole composition. Each starts with `@`. The
grammar's `directive_name` rule accepts only the listed names.

The parser reads a directive's value as an expression using `_expr`.
The semantic-check pass in `crates/neume-dsl/src/walk.rs` checks whether
that expression has the type the directive expects.

## Metadata directives

| Directive | Value shape | What it sets |
| --- | --- | --- |
| `@bpm` | Integer or float | The global tempo in beats per minute. Default: 120. |
| `@meter` | Fraction (`4/4`, `6/8`, `7/16`) | The global time signature. Default: `4/4`. |
| `@key` | String (`'D minor'`, `'F# major'`) | The key for documentation; informational. |
| `@scale` | Symbol or string | Active modal frame. Resolves `^degree` atoms and supplies implicit pitch-frame handling for pitched instruments. |
| `@tuning` | Symbol or string | Built-in synth tuning table. Frame coordinates realize through this table; absent means ordinary MIDI 12-EDO. |
| `@root` | String (`'C'`, `'D'`) | The tonic pitch class for tonal analysis. |
| `@swing` | Float (0.50..0.75) | Global swing ratio for downstream transform defaults. |
| `@title` | String | The track title (carried into MIDI / MusicXML / Reaper exports). |
| `@composer` | String | The composer name (carried into exports). |
| `@album` | String | The album name (carried into exports). |
| `@ppq` | Integer | Ticks per quarter note. Default: 480 (the PPQ neume-core constant). |
| `@bars` | Integer | The arrangement horizon used by offline render duration and horizon-aware generators. It does not stretch a mini-notation string; every standalone mini string remains one active bar. Default: 1. |
| `@seed` | Integer | Root for reproducible stochastic operations. Child calls infer stable seeds unless they override `seed=`. |

A typical header:

```neume
@bpm 122
@key 'D dorian'
@scale :dorian
@tuning '24edo'
@seed 23
@title 'Microhouse, D Dorian'
@composer 'Your Name Here'
```

Defaults are intentionally omitted here: `4/4`, one bar, and other defaults
need not be typed. `neume lint` reports redundant default directives and
`neume lint --fix` can remove them.

## Click and count-in

```neume
@click on accent_on=1 volume=-12.0
@click off
@count-in 1 bars
```

`@click on` enables the metronome with optional kwargs (`accent_on=1` to accent beat 1, `volume=-12.0` for level in dB). `@click off` disables it. `@count-in N bars` arms an N-bar count-in before the transport unfreezes. Both directives can be overridden at the CLI (`--click`, `--no-click`, `--count-in N` on `neume play`).

## MIDI clock

```neume
@midi-clock master on 'IAC Driver Bus 1'
@midi-clock slave on 'External Hardware'
@midi-clock send-transport on
@midi-clock send-transport off
@midi-clock pll-bandwidth 0.1
@midi-clock offset-ms 5
```

The first two forms set the role (master generates MIDI clock; slave follows external clock through a PLL). `send-transport` toggles whether Start / Stop / Continue messages flow alongside the clock pulses. `pll-bandwidth` and `offset-ms` are tuning parameters for the PLL when in slave mode.

## Tempo automation

```neume
tempo at bar 0  = 120
tempo at bar 16 ramp to 130 over 8 bars
tempo at bar 16 ramp to 130 over 8 bars curve 'ease_in_out'
@tempo curve 'linear' from 110 to 130 over 32 bars
```

`tempo at bar N = BPM` sets a step change. `tempo at bar N ramp to BPM over M bars [curve 'NAME']` ramps over M bars with an optional named curve (`linear`, `ease_in_out`, `exp`, etc.). The `@tempo` form is a global initial-ramp shortcut.

## Lifecycle hooks

Use a lifecycle hook to report a milestone or require a condition before
the host accepts an operation. Each block has its own local `let` bindings.
The source order of blocks and bindings determines evaluation order.

```neume
@on_compile
    let notice = perform report('composition compiled')

@on_export
    let checked = perform require(1 < 2, 'check failed')
```

`perform report('text')` stages a notice. `perform require(condition,
'text')` rejects the operation when its boolean condition is false. Use
single quotes for text. Hooks are local to the composition being opened
or processed.

| Hook | When it runs |
| --- | --- |
| `@on_compile` | The host compiles a composition for an operation or accepts a revised editor source. For a running session, notices wait for the runtime to adopt the revision. |
| `@on_load` | The host explicitly opens a composition or loads it for playback, after its compile hook. |
| `@on_save` | The editor saves a composition or a host saves its project state. |
| `@on_export` | The host writes an export from the composition, including a requested offline render. |

When an operation includes several phases, compilation runs first. Notices
appear after success in TUI messages, CLI diagnostics, or application control
diagnostics. A failing requirement preserves an existing output and discards
notices for the whole operation. Parse, check, lint, and format commands
inspect hook declarations without running them. Hooks can report and check
conditions. File, transport, and plugin commands are outside the hook vocabulary.

The Python `render` helper also evaluates compile and export hooks when
rendering a `Program` or a `Schedule` derived from it. Exporting a detached
`Pattern` has no composition scope.

## See also

- [Reference: declarations](./declarations.md)
- [Reference: expressions](./expressions.md)
- [Tutorial: foundations chapter of the microhouse tutorial](../tutorials/03-microhouse/01-foundations.md) for a worked example.
