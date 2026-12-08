# Neume stage soak harness

Exercise Neume for eight hours on the hardware you intend to use. Keep
the runtime and adapter logs, then collect them into a local bundle.
The publication command writes a redacted JSON summary to disk.
[Release readiness](../../release/readiness/README.md)

## What this proves

An accepted run covers all nine phases of matrix version 1, at least 28,800
seconds, on the declared hardware and software. The bundle verification
checks file integrity, resource limits, and the explanations recorded for
anomalies. For a fixture run without hardware, use the separate not-run
record. [Run matrix](run-matrix.v1.json) · [Not-run record](not-run.v1.json)

## Files

Use `run-matrix.v1.json` for the schedule and `manifest.schema.json` for its
report. `stage_soak.py` also checks rules across fields, such as continuity
between phase timestamps or whether a measured value exceeds a declared
limit. It uses the Python standard library. [Manifest schema](manifest.schema.json)

## Prepare a real run

Choose limits before the first phase. For instance, you might allow up to
64 MiB of memory growth and a peak owner queue depth of 256, with zero audio
dropouts. Set limits for the actual host and project you plan to run.

Follow the matrix in order and record an RFC 3339 start and end for each
phase. Start the next phase when the prior one ends. Each phase has a
minimum duration, and the entire session must span at least 28,800 seconds.

Keep the following files together under one input directory. Use the
ordinary Neume and adapter outputs as you exercise each phase.

| Manifest kind | File or transcript to keep |
| --- | --- |
| `performance_log` | `.neume-perf` event log with command and live evidence |
| `replay_report` | Headless replay result or transcript |
| `runtime_telemetry` | Runtime health snapshots with audio recovery and queue counters |
| `audio_profile` | Selected versioned audio profile |
| `audio_device_catalog` | Versioned device catalog used to select the streams |
| `plugin_discovery` | CLAP and VST3 discovery result |
| `midi_clock_status` | MIDI controller and clock lifecycle evidence |
| `osc_status` | OSC and OSCQuery adapter lifecycle evidence |
| `link_audio_status` | Link Audio lifecycle and synchronization evidence |
| `open_engine_evidence` | Open-engine adapter lifecycle and result |
| `edit_evidence` | Accepted, classified, queued, rejected, and committed edits |
| `reconnect_evidence` | Fault, reopen, gap, stale-work, and transport report |
| `save_reload_evidence` | Save and reload results, including identity and sounding state |

Use the native JSON or text formats. Leave the performance log as
`.neume-perf`. Keep source, rendered or recorded audio, credentials, tokens,
and user-specific absolute paths out of the input directory.

## Write the draft manifest

For a finished physical run, set `state: completed`,
`physical_execution: true`, and `hosted_ci: false` in the manifest.
Record the required version categories in `versions`.

| Area | Required keys |
| --- | --- |
| Neume and host | `neume_revision`, `operating_system`, `audio_driver`, `audio_interface_firmware` |
| MIDI | `midi_controller_firmware`, `midi_clock_firmware` |
| Plugins and peers | `clap_plugin`, `vst3_plugin`, `osc_peer`, `link_audio_peer`, `open_engine` |

You can include up to 64 version categories. Keys can have up to 64
characters and values up to 256. In `topology`, record at least two input
and two output channels, a physical MIDI controller and clock source, one
CLAP plugin, one VST3 plugin, OSC, Link Audio, and one open engine.

In a draft, each artifact has a `kind` and a `path`. Give a path relative
to your input directory. The collector will copy that file into the bundle
and record its bytes and SHA-256 digest.

```json
{
  "kind": "performance_log",
  "path": "performance.neume-perf"
}
```

Use regular files with one entry per declared owner. The collector rejects
absolute paths, parent traversal, symlinks, unknown owner kinds, more than
256 files, a file over 16 MiB, a manifest over 4 MiB, or a bundle over 256 MiB.

## Collect and assess

Choose an absent or empty output directory, then collect the evidence.

```console
python3 ops/stage-soak/stage_soak.py collect \
  stage-draft.json stage-inputs stage-evidence
```

You can verify the collected bundle again later with this command.

```console
python3 ops/stage-soak/stage_soak.py validate stage-evidence
```

Look for `valid: true` and `acceptance_status: accepted`. A changed file
fails size or digest verification. Check phase timestamps if the validator
reports gaps, overlaps, or a phase out of order. Check the declared limits
and recorded measurements if memory growth, queues, or dropouts fail.

Record unexpected stops, silence, fallbacks, and dropped updates when they
occur. An intentional stop during a reload is still an observation. Give it
`disposition: explained`, a description of the operation, and an owner.
Unexplained anomalies block acceptance.

## Publish a safe summary

Review the raw bundle locally. Then write the summary to a separate file.

```console
python3 ops/stage-soak/stage_soak.py redact \
  stage-evidence stage-soak-public.json
```

Redaction verifies integrity and acceptance again, then checks the manifest
and artifacts for source, audio, credentials, tokens, forbidden structured
keys, and user paths. It also checks that a file labelled JSON can be parsed.
Fix any flagged input before creating a summary.

The summary includes versions, coarse capabilities, phase completion,
limits, measurements, anomaly categories and dispositions, and hashes.
The raw bundle retains device, endpoint, plugin, and adapter names, paths,
explanations, owners, and artifact contents. Share the summary. The command
writes no network traffic, and the output records `telemetry_sent: false`.

## Validate the harness

```console
python3 -m unittest discover -s ops/stage-soak/tests -v
```

The fixtures check an accepted run, incomplete topology, unexplained
anomalies, resource regressions, leakage, integrity, and path handling. They
also exercise the not-run state.

To check OSCQuery multicast discovery and withdrawal, run the DNS-SD fixture
on a multicast-capable LAN. If your default route goes through a VPN, set
`NEUME_TEST_MDNS_IP` to the address of the LAN interface.

```console
cargo test --locked -p neume-live --lib stock_dns_sd_client_resolves_then_observes_removal -- --ignored
```

Use an independent LAN client during the physical run and record which
endpoints it saw. [OSCQuery acceptance](https://github.com/neume-lang/neume/issues/10)
