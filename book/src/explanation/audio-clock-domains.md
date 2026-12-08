# Audio clock domains

Two interfaces that advertise 48,000 frames per second can still run at
slightly different rates. Over a long performance that difference can fill
or empty a capture buffer. The nominal sample rate describes the format,
while the device oscillator determines the rate at which frames arrive.

## The output device drives the transport

Neume advances the transport in the output callback by the number of
frames the device requests. The scheduler renders the tick interval for
those frames.

The input device reports frames as it captures them. The two callbacks
exchange data asynchronously so neither waits for the other and risks a
dropout.

## Shared clock and shared identity

Neume treats input and output as sharing a clock when their exact
backend-qualified device identity and rate match.

Some professional interfaces can synchronize through word clock or a digital
audio link while retaining different host identities. The current profile
model still treats them as independent because the host catalog does not prove
that external synchronization. Bounded adaptation remains safe in that case
and its measured correction should settle near zero.

## Bounded adaptation

For independent devices, the input callback writes complete interleaved frames
to a fixed ring. It drops a complete newest frame when no complete frame fits,
so channel phase cannot slip. The output callback observes queue fill and
changes the interpolation step by a bounded number of parts per million.

The source step starts at `r_in / r_out` for nominal rates `r_in` and
`r_out`. A proportional controller adjusts the step according to the
distance from the target fill. Positive correction consumes input faster.
Clamping the correction limits how far a configuration or routing error
can shift pitch and duration.

The bridge waits for its target prefill before emitting captured audio. If a
running source empties, the remaining output block is silent, an underrun is
counted, and the bridge returns to prefill. Overruns, underruns, current fill,
accepted frames, output frames, and correction are all observable.

## Which clock a recording uses

Physical mapping happens first. The input callback selects declared hardware
channels, applies polarity, and produces one logical frame. Shared-device
input enters the existing recorder ring. Independent-device input enters the
bridge, is rendered once per output callback, and only then enters the loop
recorder.

A four-bar take contains the number of frames the output transport used
for four bars. By mapping channels first, Neume carries their intended
assignment through adaptation.

## Which clock a CV gesture uses

The input callback publishes the latest level from each physical
channel before the recording channel map. At the downbeat, the output
callback reads the latest level and applies the score's calibration.
A knob sent over MIDI can use the same boundary. Using separate input
and output devices changes the capture path and its latency. The
session transport determines when the gesture takes effect.
[Calibrate CV and try the same macro with MIDI](../how-to/route-cv-in.md)

## Drift and latency answer different questions

Drift measures accumulated rate difference over time. Callback jitter measures
variation in when blocks arrive. Device latency measures the backend's
timestamp distance from callback time to capture or playback. Round-trip
latency measures an actual signal leaving an output and returning through an
input. None is a substitute for another.

Neume keeps these observations separate:

- `ClockDriftSnapshot` compares cumulative input and output progress from a
  common observation epoch;
- `CallbackLatencySnapshot` reports actual block sizes, callback-period
  variation, backend timestamp latency when available, and a conservative
  one-way estimate;
- `AsyncBridgeSnapshot` reports queue health and active correction;
- `RoundTripCalibration` reports physical loopback trials only after a
  probe is detected.

The requested buffer size describes configuration. The observed block
size comes from the callback. Converter, driver, and routing delay need
backend timing or a physical loopback measurement.

## Reopen and reload boundaries

An exact audio reopen prepares a new stream pair and bridge before disturbing
the active pair. It pauses the old callbacks, stages the replacement ownership,
starts the replacement transaction, and restores the old recorder identity and
armed-track state if start fails. Successful reopen resets drift baselines,
bridge counters, callback telemetry, and any calibration tied to the old
physical path.

A full session reload does not change the immutable audio open plan. It may
replace named channel maps only when their logical input width remains the
same. A width change requires a runtime restart because recorder and bridge
storage were bounded for the original topology.
