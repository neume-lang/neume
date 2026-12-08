# Continuous pitch gestures

A pitch gesture gives a host note a semitone curve with its own start
and duration. The built-in synth, ordinary MIDI, and MPE can all
realize the same gesture.
[Build one continuous glide and realize it three ways](../tutorials/19-continuous-pitch/index.md)

## Core types

| Type | Meaning |
|---|---|
| `PitchGesturePoint` | Finite semitone displacement at a normalized phase in `0..=1` |
| `PitchGestureCurve` | Complete curve with at least two strictly ordered points at phases 0 and 1 |
| `PitchCurveInterpolation` | `Linear`, `Smooth`, or `Hold` interpolation between points |
| `PitchGesture` | Curve plus absolute tick span and source note anchor |
| `PitchBendRange` | Finite symmetric range greater than zero and at most 127.99 semitones |
| `PitchGestureApproximation` | At least two samples plus an explicit overflow policy |
| `PitchGestureTarget` | Validated built-in synth, ordinary MIDI, or MPE capabilities |
| `PitchGestureRealization` | Low-level bend events paired with evidence |
| `PitchGestureEvidence` | Stable, serializable account of a realization decision |

Constructors validate every invariant. Deserialization uses the same
validation path for points, curves, gestures, bend ranges, targets, and
approximations.

## Curve rules

A curve:

- contains at least two points;
- begins at phase `0.0`;
- ends at phase `1.0`;
- uses finite phases and semitone values;
- advances through strictly increasing phases.

`Linear` interpolates at constant rate. `Smooth` uses cubic smoothstep between
each adjacent pair. `Hold` retains the left value until the next point.

Curve points store semitone offsets. The MIDI realizers convert them to
integer bend values for the requested bend range.

## Approximation and overflow

`PitchGestureApproximation::new(samples, overflow)` requires at least two
samples.

| Overflow policy | Result |
|---|---|
| `Reject` | Return `PitchGestureError::BendRangeExceeded` before emitting events |
| `Clamp` | Clip to the declared range and record `clipped = true` in evidence |

Use `Reject` when preserving requested pitch is mandatory. Use `Clamp` only
when a deliberate lossy rendition is acceptable.

Every realization ends with a neutral bend at the gesture end tick.

## Target capabilities

### Built-in synth

Create capabilities with `PitchGestureTarget::built_in_synth`. Configure the
same range on `DefaultSynth::set_pitch_bend_range` before sending bend events.
The synth validates channels and ranges and recalculates held bend state when
the range changes.

### Ordinary MIDI

Create capabilities with `PitchGestureTarget::midi`. A `MidiPitchScope` is
mandatory:

| Scope | Caller guarantee |
|---|---|
| `IsolatedChannel` | No other sounding note shares the channel |
| `ChannelWide` | Bending every sounding note on the channel is intentional |

`write_midi_with_metadata_and_gestures` realizes the curve, emits Pitch Bend
Sensitivity RPN 0,0 on every affected channel, writes the file, and returns
evidence. The typed API never invents a scope or bend range.

`write_midi_with_metadata_and_bends` remains the low-level writer for bend
events that are already target encoded. It does not claim that raw events
retain gesture intent.

### MPE

`MpePitchGestureOptions` requires consecutive lower-zone member channels
starting at zero-based channel 1. `realize_mpe_gestures_with_options` allocates
a distinct free member channel to each overlapping note, remaps the host note,
and realizes its gesture on the same channel.

MPE host matching uses the gesture's source onset, pitch, and channel.
Realization requires exactly one matching host note.

## Evidence fields

`PitchGestureEvidence` exposes:

- stable realization and source gesture identifiers;
- target kind and assigned channel;
- configured bend range and ordinary MIDI scope;
- approximation and overflow policy;
- requested peak displacement;
- clipping status;
- maximum observed semitone error;
- emitted event count.

Evidence identities are deterministic for the source identity, target,
channel, bend range, approximation, and clipping decision.
