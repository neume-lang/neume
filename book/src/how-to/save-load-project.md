# Save and load a runtime project

Save a *performance snapshot* to reopen the fader levels and plugin
settings from a running session. Keep the snapshot beside the source
and WAV takes it references. Use the project specification and lock to
choose an audio device for a locked project.
[Project specification](../reference/project-specification.md)

## Save the current state

In the TUI, enter `:save-project state.json` after you make the
changes you want. To see what was saved, open the file and find your
bus under `tracks`. A native plugin state capture can interrupt
audio briefly.

To get a baseline you can compare with that snapshot, save directly
from the same score at the command line.

```console
neume project save FILE.neu --output baseline.json
```

The command opens a fresh session with the score's plugin and mixer
settings and defaults. It doesn't open an audio stream.
When a plugin supports native state capture, the snapshot includes
that payload as well as parameter values. Check the diagnostic if
capture failed or the plugin lacks that interface.

## Load a project

```console
neume project load state.json --audio-profile studio.toml
```

The CLI finds the score referenced by the snapshot, then restores plugin
state for matching plugins and applies the captured settings. Check the
source digest diagnostic if you've edited the score since making the
snapshot. Neume reports a mismatch and continues.

To restore settings in an open TUI session, enter `:load-project state.json`.
Watch the fader return to its saved level. Loading a snapshot preserves
the current playhead position.

## Diff two snapshots

```console
neume project diff baseline.json state.json
```

If all you moved was one fader, look for a change in that track's level.
Plugin parameter differences and send levels appear here too.

## Schema

A snapshot records the source path and digest, transport settings
such as tempo and launch quantization, track and group settings, and
captured plugin and synth state. Sends and saved takes belong to
individual tracks. For field names, size limits, and native plugin
fingerprints, see the [project file schema](../reference/project-format.md).

Use the same Neume version to save and load the snapshot. If the
prerelease format changes, recreate the snapshot with the new version.
If a replacement plugin has a different native ID or fingerprint,
check the diagnostic and restore compatible parameter values separately.
[Upgrade a prerelease installation](upgrade-prerelease.md) ·
[Project commands](../reference/cli.md)
