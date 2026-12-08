# Releases after v0.2

Build the browser compiler and live runtime first, then put the workbench
on [neumelang.org](https://neumelang.org/). Use the same musical fixtures
when the workbench, another host, or a device offers a different way to
play or edit a score. The versions below reserve a place for the 37 issues
open after the v0.2 release. The issue acceptance still names the evidence
needed for each capability.

| Release | Branch | Scope |
| --- | --- | --- |
| [v0.3.0](https://github.com/neume-lang/neume/milestone/3) | `feat/browser-foundation` | Shared editing, the portable runtime, and a browser rehearsal |
| [v0.4.0](https://github.com/neume-lang/neume/milestone/4) | `feat/browser-workbench` | Composition and performance on the public site |
| [v0.5.0](https://github.com/neume-lang/neume/milestone/6) | `feat/live-interchange` | A common host contract and the first live and file handoffs |
| [v0.6.0](https://github.com/neume-lang/neume/milestone/5) | `feat/device-hosts` | Embedded boards and in-process host adapters |
| [v0.7.0](https://github.com/neume-lang/neume/milestone/2) | `feat/stage-integrations` | Ableton Live integration and physical stage verification |
| [v0.8.0](https://github.com/neume-lang/neume/milestone/7) | `feat/score-sharing` | Revision-backed score publication and opt-in music service connections |

Start the branches from main. Update each from main before starting its
implementation so it picks up the preceding release. Cut tags after the
main CI run and use the existing artifact, rehearsal, and publishing
procedure. [Release procedure](../../RELEASING.md)

## v0.3.0 · Browser foundation

- Route browser edits through the same document session and action catalog as
  the TUI. Finish revisioned dispatch, undo and conflict projections, and
  bounded resync. Check stale and invalid UTF-8 edits and compare serialized
  action results across transports. [#13](https://github.com/neume-lang/neume/issues/13)
- Compile the standard package assembly in WebAssembly. Compare structural
  realization, note events, tuning, effect maps, and performance macros
  against native execution. Run source analysis in a worker so it can be
  replaced independently of the sounding revision. Keep the native device,
  socket, and plugin dependencies outside the portable build. Record build
  size and peak memory, load and first-play time, and compile time for small
  and large scores. [#14](https://github.com/neume-lang/neume/issues/14)
- Pass prepared schedules to the AudioWorklet with the render batch ABI. Test
  transferable buffers with the existing static host and compare shared
  memory where the deployment can set isolation headers. Run the same frame
  trace at 44.1 and 48 kHz, and measure deadline misses and discontinuities
  during changes and sustained play. [#15](https://github.com/neume-lang/neume/issues/15)
- Persist the source, revision, and assets through the existing project
  repository. Test fallback from OPFS to IndexedDB, interrupted writes,
  quota failure, recovery, migration, portable backup, and an offline reload.
  Verify origin and embed behavior in each supported tier, and exercise
  authenticated encrypted sharing with test projects.
  [#16](https://github.com/neume-lang/neume/issues/16)
- Exercise atomic, typed parameter gestures, downbeat automation transitions,
  and transport authority. Test stopped-only authority transfer and reject
  stale generations. Use the same macro target for an on-screen gesture and
  a MIDI knob where the browser exposes the device.
  [#17](https://github.com/neume-lang/neume/issues/17)
- Check the browser and companion routes in the parity inventories against
  representative endpoint, clock, and consent fixtures. Record which
  browser versions and device and licensing constraints apply.
  [#18](https://github.com/neume-lang/neume/issues/18)
- Rehearse one complete workflow. Open a score, play a built-in synth, edit
  and compile it, see the error from an invalid edit while playback continues,
  then reload the project offline. Use a reproducible static build and a
  browser matrix with observed results for audio, storage, keyboard, and
  connectivity. [#12](https://github.com/neume-lang/neume/issues/12) ·
  [#19](https://github.com/neume-lang/neume/issues/19)

## v0.4.0 · Browser workbench

- Put the editor, Play and Stop, and current revision and transport status in
  the initial view. Use the TUI's action names, keyboard workflows, and
  command suggestions where browser shortcuts permit them. Give touch users
  access to the same actions. Use the language owner for score completions
  and show the source range for each diagnostic. Open inspectors for pattern
  queries, realization, and provenance on demand. Keep the last confirmed
  playback revision available during editing.
  [#21](https://github.com/neume-lang/neume/issues/21)
- Offer a keyboard-operable first-run walkthrough with steps for playing an
  example, editing it, and finding or editing a macro. Remember the choice
  to skip it on future visits and expose it from Help. Keep help and
  suggestions available while leaving the score room to read.
  [#20](https://github.com/neume-lang/neume/issues/20)
- Bring over scene launch, transport and clock selection, sends, mixer,
  automation and monitoring. Verify a two-knob score whose macros change
  interval and pulse structure as well as a send. Exercise cancellation,
  device recovery, and bounded updates to meters and visuals.
  [#22](https://github.com/neume-lang/neume/issues/22)
- Exercise all built-in synths and their descriptors, parameter gestures,
  sample and soundfont imports, effect routing, recording, and deterministic
  export. Check sample timing and safe asset replacement while sounding.
  [#23](https://github.com/neume-lang/neume/issues/23)
- Finish revision history, asset and project import/export, embed, sharing,
  install and offline startup. Test quota failure and project restore with
  real assets. Explain which preferences stay in the browser profile.
  [#24](https://github.com/neume-lang/neume/issues/24)
- Offer the companion for native audio, calibrated CV, plugin hosting, files,
  and supported external clocks. Verify authenticated loopback, deliberate
  pairing when LAN use is enabled, and stopped authority handoff. Use the
  capability inventories for MIDI, OSC, score and pattern bridges, Strudel
  translation, and visuals. Give the interface a way to explain unsupported
  commands and routes. [#25](https://github.com/neume-lang/neume/issues/25) ·
  [#26](https://github.com/neume-lang/neume/issues/26)
- Deploy a client-side build under the current site and link it from the
  landing page and book. Load the editor and help separately from media and
  inspectable projections, and defer the render module until audio is needed.
  Track transferred bytes, cold and cached startup, large-score edit latency,
  worklet deadlines, and memory. Compare each build with the v0.3 rehearsal.
  Verify offline startup after installation, keyboard and assistive technology,
  the hosted browser matrix, and the parity checklist. Publish worked examples
  and make a release artifact from the same build.
  [#27](https://github.com/neume-lang/neume/issues/27)

## v0.5.0 · Live interchange

- Finish the versioned semantic projection, revision-checked actions, and
  prepared schedule contract. Run both shared scores through the owner trace,
  native C harness, and a portable decoder. Record one real host and one
  physical device trace before fixing the next SDK ABI. Specify authority,
  units, capacity, and which fields remain available when a target
  approximates tuning or drops provenance.
  [#28](https://github.com/neume-lang/neume/issues/28) ·
  [#31](https://github.com/neume-lang/neume/issues/31)
- Start with the stock VCV Rack MIDI patch and standalone Max/MSP control
  patch. Exercise the declared bend range or explicit fixed-tuning profile,
  role mapping, typed parameter writes, Stop, discovery, and stale revisions
  on the named hosts. Carry the native Rack module and Max audio external into
  v0.6. [#32](https://github.com/neume-lang/neume/issues/32) ·
  [#33](https://github.com/neume-lang/neume/issues/33)
- Compare SMF, MPE, RPP, and aligned WAV and stem projections before
  importing them into REAPER and a second named DAW. Verify one live mapped
  control and clock path with Pd or SuperCollider and one Python client that
  can inspect the same score role. Document the losses and source links from
  each route. [#37](https://github.com/neume-lang/neume/issues/37)

Use [Cycle Flower](../../examples/book/cyclic-interlocking/cycle-flower.neu)
for the pointed cycle, density and boundary roles, and
[Yaman in Teental](../../examples/book/hindustani/04-yaman-in-teental.neu)
for raga, tuning, and the named cutoff lane. Keep the same source revisions
when measuring tuning error and frame timing across hosts.

## v0.6.0 · Device and host adapters

- Add the Rack CV module and standalone Max audio external over the prepared
  ABI from v0.5. Verify rates, buffer sizes, latency, reset, and recovery on
  the supported Rack and Max builds. Review SDK terms for each deliverable.
  [#32](https://github.com/neume-lang/neume/issues/32) ·
  [#33](https://github.com/neume-lang/neume/issues/33)
- Build an opt-in JUCE processor and check offline output and state recovery
  before packaging a Standalone and VST3 target. Record JUCE and host builds,
  observed behavior, and applicable distribution terms.
  [#34](https://github.com/neume-lang/neume/issues/34)
- Start from the source builds on `feat/embedded`. Flash a named Daisy Seed
  and the Arduino Leonardo and UNO R4 Minima profiles. Measure USB recovery,
  control latency, and sample onset. Pick the scheduled transport after the
  bench run. Record the board, bootloader, wiring, toolchain, and capacity for
  each result. [#35](https://github.com/neume-lang/neume/issues/35) ·
  [#36](https://github.com/neume-lang/neume/issues/36)

## v0.7.0 · Stage and Ableton Live

- Reuse the clean-host harness from the two published releases. Bind the
  exact install reports and reviewer approval to the candidate digests.
  The earlier issues have published release evidence. Reconcile their
  checklists with the current release procedure, which describes how a
  sole maintainer records approval.
  [#6](https://github.com/neume-lang/neume/issues/6) ·
  [#9](https://github.com/neume-lang/neume/issues/9) ·
  [v0.1.0 release](https://github.com/neume-lang/neume/releases/tag/v0.1.0) ·
  [v0.2.0 release and rehearsal](https://github.com/neume-lang/neume/actions/runs/47997244068)
- Run the reporting tabletops and document the non-sensitive results. Run
  keyboard and assistive-technology checks on the installed distribution
  surfaces with the named OS and tool versions.
  [#7](https://github.com/neume-lang/neume/issues/7) ·
  [#8](https://github.com/neume-lang/neume/issues/8)
- Obtain the licensed Extensions SDK and matching Live build before building
  the thin adapter. Check SDK capabilities and redistribution terms first.
  Verify Set round trips within the supported subset and try Max/OSC with
  the named older Live and Max versions.
  [#1](https://github.com/neume-lang/neume/issues/1) ·
  [#2](https://github.com/neume-lang/neume/issues/2) ·
  [#3](https://github.com/neume-lang/neume/issues/3)
- Use independent physical peers for Link Audio and DNS-SD, and an actual
  audio output for SuperCollider. Carry those captures into the eight-hour
  stage run with MIDI, audio, plugins, and deliberate device and network
  interruption. Retain the peer versions, clocks, timing traces, and recovery
  observations for the tested commit.
  [#4](https://github.com/neume-lang/neume/issues/4) ·
  [#5](https://github.com/neume-lang/neume/issues/5) ·
  [#10](https://github.com/neume-lang/neume/issues/10) ·
  [#11](https://github.com/neume-lang/neume/issues/11)

## v0.8.0 · Score sharing

- Exercise the local Neume Lexicons, schema migration, and disposable PDS
  rehearsal with the shared scores. Verify exact source and package identity,
  stale writes, CID and blob digests, and offline import and remix in two
  clients. Confirm the project-controlled authority and public share scope
  before publishing production Lexicons.
  [#38](https://github.com/neume-lang/neume/issues/38)
- Begin with a page for one exact score revision. Qualify one authorized
  plyr.fm upload and revision-backed Bluesky card, then an opt-in listen
  receipt with duplicate suppression. Check teal.fm and Rocksky against
  their deployed schemas and current account boundaries. Evaluate
  indiemusi.ch only where artists can supply the necessary credits and
  rights. Test retry, revocation, and mismatched playback and revision IDs.
  [#39](https://github.com/neume-lang/neume/issues/39)

For each release, update the CLI, TUI, book, and examples wherever the new
capability changes a workflow. Use the [crate map](../../book/src/reference/crate-map.md)
to place shared behavior and the [browser inventory](browser-parity.md) to
track the different surfaces. Use hardware and licensed-host results for
the claims they prove. The existing prerelease procedure lists which
physical and human reviews are advisory for publication.
