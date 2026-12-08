# neume-sdk

The Neume SDK renders a prepared schedule against a host's sample
clock. Build the workspace's static library and include `neume_sdk.h`.

```sh
cargo build --locked -p neume-sdk --lib
examples/integrations/shared/check.sh
```

On the control side, create the renderer, configure its sample
rate and tracks, and admit the ordered NEUB event packets. On
the callback side, supply two disjoint output buffers and the
next absolute frame. Serialize access to the renderer in the
host. The prepared format carries note and built-in synth
parameter records, plus tuning for supported note keys. Frame
coverage, generation changes, and recovery epochs tell the host
when a batch can be used.

The fixture guide shows the same source, schedule, and role evidence
at 44.1 and 48 kHz. It also describes which processing the prepared
preview covers. Source edits and checked schedule construction take
place in the application before it sends a batch. Build the SDK from
source for each target you're integrating.
[C header](include/neume_sdk.h) ·
[Fixture guide and C decoder](../../examples/integrations/shared/README.md) ·
[Integration contracts](../../book/src/reference/integration-contracts.md)

[MIT license](../../LICENSE)
