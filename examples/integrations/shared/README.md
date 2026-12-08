# Prepared schedules in an embedded host

Play a *Cycle Flower* note using its frame, channel, key, and velocity.
To trace its source, find `owner_origins` in that note's
`previews[].notes` entry. Look up the plan ID and output index in
`owner.materializations` for its role, abstract origins, and derivation.

*Yaman in Teental* has two tuning variants. For a `-tuned` packet,
pass `sruti_22` to the renderer and keep the source note keys. With the 12-EDO packet, each pitched
note goes to the nearest semitone, with its source frequency in
microhertz and signed error in millicents in the manifest. Both
keep the tabla keys and identify the three voice patterns and their
sends. The tuned renderer also applies the `gat.cutoff` LFO. Its
preview samples cutoff at 100 Hz, in hertz, and holds each value
until the next one.

## Run the checks

Run the C and fixture tests from the root on macOS or Linux. They
need the workspace Rust toolchain and a C11 compiler.

```sh
examples/integrations/shared/check.sh
```

The script compares the committed bytes with a fresh projection,
passes the Rust packets through the C decoder, then uses the C API
to drive the renderer at 44.1 and 48 kHz. It tests malformed and
repeated admission, output bounds, a generation change within a
block, and recovery into a fresh epoch. The Rust library tests
also count allocations and frees in the callback.

```sh
cargo test --locked -p neume-sdk --all-features --lib
```

If you change a score or its projection, regenerate the files
and read the packet and manifest changes together.

```sh
cargo run --locked -p neume-sdk --features fixtures --example integration_fixtures
```

## Use a prepared preview

1. Read the `.tracks` file first. Its first line is the exclusive
   end frame. The remaining lines give MIDI channels counted from
   zero and built-in presets in handle order.
2. Create a renderer at the rate in the fixture name. If the
   manifest has `renderer_tuning`, use `neume_renderer_create_tuned`.
   Start at frame `0`, epoch `1`, and generation `1`. Give it
   your maximum callback block size, up to 2,048 frames.
3. Read the 48-byte packet header and the number of 24-byte
   records it declares. Admit a complete packet outside the
   callback. Your host serializes renderer access. You can
   reuse the packet's storage after admission. Each lane can
   hold up to 256 queued events.
4. In the callback, pass the next absolute frame and two
   disjoint writable `float` buffers. Advance the clock by the
   frames you render. At the end, shorten the last request to
   reach the exclusive end frame.
5. For a seek, stop, or recovery after an underrun, prepare a
   fresh epoch. For a rate change, prepare a new renderer.
   Wait for its last render before destroying the old one on
   the control side.

The C decoder can also read NEUB record kinds used by other host
adapters. The native sample renderer uses the note and built-in
synth parameter records in prepared lanes. Consult the preview
receipt for details kept in the source, such as inserts and sends.
[Native C API](../../../crates/neume-sdk/include/neume_sdk.h) ·
[Portable decoder](../../../crates/neume-sdk/include/neume_render_batch.h) ·
[Wire format](../../../docs/architecture/browser-render-abi.md)
