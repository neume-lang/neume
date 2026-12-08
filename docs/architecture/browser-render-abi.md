# Render batches

A render batch contains prepared events in a half-open range of absolute
audio frames. The sender looks up each target's handle in the current
epoch. The receiver checks event and handle capacities before reading a
range through the validated view. Keep the underlying bytes immutable as
long as the view is in use.
[Rust encoder and decoder](../../crates/neume-engine/src/render_batch.rs) ·
[Portable C decoder](../../crates/neume-sdk/include/neume_render_batch.h)

## Wire layout

All fields are little endian. The header is 48 bytes. Each event
record is 24 bytes.

| Header byte offset | Field |
| --- | --- |
| 0 | Four-byte signature `NEUB` |
| 4 | ABI version as `u16`, currently 1 |
| 6 | Reserved `u16`, zero |
| 8, 12, 16 | Epoch, schedule generation, and batch sequence as `u32` |
| 20 | Event count as `u16` |
| 22 | Reserved `u16`, zero |
| 24, 32 | Inclusive start and exclusive end frame as `u64` |
| 40 | CRC-32 over all packet bytes except this field |
| 44 | Reserved `u32`, zero |

| Event byte offset | Field |
| --- | --- |
| 0 | Absolute frame as `u64` |
| 8 | Source ordinal as `u32` |
| 12 | Epoch-local target handle as `u16` |
| 14, 15 | Operation tag and channel as bytes |
| 16, 20 | Operation payload and auxiliary word as `u32` |

| Tag | Operation | Payload | Auxiliary word |
| --- | --- | --- | --- |
| 1 | Note-off | MIDI key | Zero |
| 2 | Control change | Controller then value in the low two bytes | Zero |
| 3 | Pitch bend | Unsigned 14-bit value centered at 8,192 | Zero |
| 4 | Channel pressure | MIDI pressure | Zero |
| 5 | Parameter | Finite IEEE 754 single-precision value | Local `u16` parameter ID |
| 6 | Note-on | Key then positive velocity in the low two bytes | Zero |

MIDI channels are zero-based, in the range 0 through 15.
A parameter record uses channel zero. MIDI key, pressure, controller,
and velocity values fit in seven bits. At a given frame, releases precede
controls and parameters, which precede starts. Source ordinals order ties.
Admission rejects out-of-range handles and frames, invalid payloads,
and nonzero reserved bytes.

## Epochs and generation changes

Batches arrive in sequence with continuous coverage from the epoch
anchor. The timeline can hold one staged successor generation. The
sender declares its activation frame and minimum ready-through frame.
Arm the change once old coverage reaches the activation frame and
successor coverage reaches the requested horizon.

A block crossing the activation gets two spans. The new generation
supplies the events starting at the activation frame. When coverage
ends before a requested block, the timeline returns an underrun.
Start a fresh epoch to recover. [Frame timeline implementation](../../crates/neume-engine/src/frame_timeline.rs)

## Executable checks

The audio worklet fixture compares captured Chromium stereo
samples against a second instance of the same WebAssembly renderer.
It exercises transferable packets, built-in synths, admission errors,
and a note scheduled at an explicit sample offset. The native tests
also exercise capacity, underrun, and allocation. The C SDK fixture
tests the same wire format against owner-derived schedules.
[AudioWorklet fixture](../../examples/audio-worklet/README.md) ·
[Prepared render fixtures](../../examples/integrations/shared/README.md)
