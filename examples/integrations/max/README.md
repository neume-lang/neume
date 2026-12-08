# Play and inspect a Neume score in Max

The stock Max patch opens and plays *Cycle Flower*. Its companion reads
the roles from the Neume application that owns the sounding revision.
Max's `udpsend` sends play, stop, and tempo controls over OSC.

## Use the stock patch

Build the local companion from the workspace root.

```sh
cargo build --locked -p neume-control --example max_loopback
```

Open [`neume.maxpat`](neume.maxpat) in standalone Max 9.
Choose the executable at `target/debug/examples/max_loopback`
and a strict Neume audio profile, then click **connect**.
Check the Max Console for the negotiated protocol before
opening a score.
[Audio profiles](../../../book/src/reference/audio-profiles.md)

1. Click **open cycle** and **inspect**. Find `polos`, `sangsih`,
   `cycle-gong`, and `midpoint-marker` in the selected realization
   and its output provenance.
2. Click **play**, change the tempo, and use **status** to see
   what the runtime applied. **Stop** sends a zero-argument OSC
   trigger.
3. Click **edit**. The companion extends the sounding draft to 24
   bars with `repeat(2)` against the revision it observed. It
   rereads that draft and tries the original edit again. The
   second write should report `stale_document_revision`. The
   original score is still on disk.
4. Click **open yaman** and **discover**. Check the OSC port,
   then the type and range for tempo. **Disconnect** closes the
   companion's private application connection.

OSC uses IPv4 loopback UDP `9012`. OSCQuery listens on loopback
HTTP `5680`. A dispatch from Max tells you a packet went out.
Look at **status** for whether Neume applied the control. Requests
to inspect or edit use the companion's inherited authenticated pipe.

You can make the same checks without Max.

```sh
node examples/integrations/max/neume-max.js --probe \
  "$PWD/target/debug/examples/max_loopback" /path/to/audio-profile.toml
```

On macOS arm64 the probe used a BlackHole stereo callback. It
checked both original score digests, the four Cycle Flower roles,
discovery, typed tempo and transport, and the two outcomes of
submitting that edit.

## Send a macro gesture over virtual MIDI

Open [Downbeat Reply](../../small/performance/downbeat_reply.neu)
in the native Neume session and use its MIDI patch bay. Set
`input knob` to your virtual port. In Max, create `ctlout 22 1`
and select that port for its output. Connect two number messages,
`24` and `112`, to its left inlet. Send them on different bars.
At Neume's next downbeat, 24 selects Plain and 112 selects Tuck.
Listen for the later landing and wetter echo. The test uses the
same gesture as the score's CV input.
[Max ctlout reference](https://docs.cycling74.com/reference/ctlout/) ·
[Set up the Downbeat Reply patch](../../../book/src/how-to/route-cv-in.md)

## Build the MSP external

Use `neume.preview~` when you want Max to render the prepared
excerpt directly on its own vector clock. Use Max SDK Base
`v1.0.0`, commit `9d7efd34efe3ee2afbe59a141e3d5fb4ac3734c7`.
Keep the SDK outside the workspace.
[Max SDK Base](https://github.com/Cycling74/max-sdk-base/tree/v1.0.0)

```sh
cargo build --locked -p neume-sdk
cmake -S examples/integrations/max -B /tmp/neume-max-build \
  -DNEUME_MAX_SDK=/path/to/max-sdk-base \
  -DNEUME_SDK_LIBRARY="$PWD/target/debug/libneume_sdk.a"
cmake --build /tmp/neume-max-build --config Release
```

Match Max's architecture when building the SDK archive. On
Windows use `neume_sdk.lib`. Put the built external in Max's
search path and open the help patch. Set the fixture directory
to this checkout's `examples/integrations/shared/fixtures` and
send a `read` for the selected sample rate. That admits the
packets outside the callback. Playback begins at the next
vector. Send the same `read` again to replay.
[Editable help patch](neume.preview~.maxhelp)

Run at 44.1 or 48 kHz with vectors up to 2,048 frames. After a
rate change, load the fixture for the new rate. In Yaman, you
can hear `sruti_22` tuning and the prepared `gat.cutoff` changes.
The external writes 64-bit stereo vectors from the SDK's planar
float buffers. The manifest gives the automation sample rate
and the scope of the preview mix.
[Fixture manifests](../shared/README.md)

On macOS, the arm64 external loaded and rendered through `perform64`
in standalone Max. For another build, measure deadlines and
restart behavior with the device and application you'll use.
[Cycling ’74 SDKs](https://cycling74.com/downloads/sdk)
