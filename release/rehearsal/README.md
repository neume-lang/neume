# Installed artifact rehearsal

Extract the native archive on a clean host and use the fixtures in
`share/neume/rehearsal` to check the installed programs.

The rehearsal locks the project specification with `neume-project`,
parses the selected audio profile with `neume-rt`, and activates the
sandboxed component with `neume-ext`. On Linux, it also translates the
open-engine source with the installed CLI and executes it with the pinned
Csound runner.
[Project specification](project.neume-spec.toml) ·
[Open-engine score](open-engine.neu)

Look up a fixture's source path, installed path, MIT license, SHA-256,
and purpose in the archive's `provenance.json`. The rehearsal report starts
from `acceptance.json`. Release approval uses the completed report.
[Acceptance fixture](acceptance.json) ·
[Release procedure](https://github.com/neume-lang/neume/blob/main/RELEASING.md)
