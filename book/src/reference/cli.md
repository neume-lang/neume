# CLI

Use `neume` to check, inspect, play, or export a score. Run a subcommand
with `--help` to see its options and examples.

In a checkout, use `cargo run --release --locked -p neume-cli --` followed
by the same subcommand and arguments.

## Top-level subcommands

| Subcommand | Role |
| --- | --- |
| `check` | Schedule a `.neu` file and check its voices against a named multi-voice rule set. |
| `parse` | Parse and schedule a `.neu` file. Use `--json` to print the parsed syntax tree. |
| `unparse` | Parse a `.neu` file and emit canonical source (round-trip test). |
| `migrate` | Check or update `.neu` files and fenced score examples between grammar revisions. |
| `fmt` | Emit canonical ergonomic source; `--write` updates the file in place. |
| `lint` | Report redundant or needlessly low-level source forms; `--fix` rewrites safe cases. |
| `expand` | Print the explicit core declarations produced by ergonomic sugar. |
| `export` | Render a `.neu` file or JSON-shaped pattern to MIDI / MPE / Lilypond / MusicXML / Reaper RPP. |
| `convert` | Translate source between music DSLs (neume / lilypond / abc / supercollider / csound / tidal-mini / tidal). |
| `play` | Play a `.neu` file through the built-in synth and audio output (or render to WAV). |
| `meter` | Offline LUFS / true-peak analysis of a WAV, per-track analysis of a `.neu` file, or realtime meters streamed to stderr. |
| `meta` | Print the program's tempo automation map. |
| `genres` | Inspect genres, punctuations, or role schemes, or compose genre definitions. |
| `recipes` | List or print per-axis named recipes (pitch / rhythm / groove / ...). |
| `packages` | Discover installed structural packages, contracts, and components; optionally filter by an active composition. |
| `tunings` | List/show soundable tuning tables or import a Scala `.scl` file. |
| `transforms` | Enumerate the typed one-way pattern-transform registry. |
| `history` | Inspect and edit a panproto-vcs-backed composition history: `log`, `concepts`, `diff`, `blame`, `blame-bar`, `branch`, `merge`, `bisect`, `merge-base`, `is-ancestor`, `olog`. |
| `inspect` | Inspect validated diagrams, analyses, candidates, selected paths, costs, and realization provenance. |
| `olog` | Inspect the workspace olog (categorical knowledge graph of schemas / theories / transforms): emit DOT or list concept names. |
| `midi` | MIDI port helpers (`list-inputs`, `list-outputs`). |
| `plugin` | Inspect plugin bundles: `list`, `params`. |
| `project` | Manage declarative specifications and locks plus `.neume-project` performance snapshots. |
| `gui` | Open the native plugin GUI for one track of a `.neu` session. |
| `replay` | Replay a recorded performance log and write a deterministic MIDI rendering. |
| `completions` | Generate a completion script for Bash, Zsh, Fish, PowerShell, or Elvish. |
| `man` | Generate troff manual pages for the complete command tree. |

Running `neume` without a subcommand prints a short orientation screen and
exits successfully. Every top-level command’s `--help` includes concrete
examples.

The mutually exclusive global flags `--quiet` and `--verbose` control
continuously updating status output. Offline renders use one in-place stderr
progress line on an interactive terminal, stay silent when stderr is piped,
and emit bounded newline-delimited progress under `--verbose`. Live playback
uses the same policy. Rendered data and machine-readable output remain on
stdout or in their requested destination file; progress never does.

The global `--diagnostic-format text|json` flag selects diagnostics on standard
error. `text` is the default compiler-style presentation. `json` emits one
versioned JSON object per line, including clap argument failures, source
diagnostics, and final command errors. Help and version output remain ordinary
text. Use JSON when an assistive tool, editor adapter, or automation needs
fields instead of terminal layout.

Long-running `play` and `gui` commands report typed events from the live
runtime and native window manager. `runtime_endpoint_degraded`, `runtime_plugin_callback`, and
`runtime_gui_control` retain exact endpoint, track, plugin generation,
parameter, and window identities. `window_manager_outcome` separately reports
actual native request completion. `runtime_diagnostic_overflow`,
`runtime_diagnostic_coalesced`, and `window_manager_overflow` expose bounded
loss with exact counts. Use runtime sequence values to correlate events. Process every JSON line
in delivery order, including when a lower sequence follows a higher one.

## Common subcommand surfaces

### `neume migrate`

Run `neume migrate --check` to see the installed grammar chain and check that
removals have converters. To migrate files, pass `--from REV` and one or more
files or directories. `--to REV` defaults to the installed grammar. Use
`--dry-run` to preview or `--output DIRECTORY` to write copies. See
[Migrate score source](../how-to/migrate-source.md) for examples and diagnostic
handling.

### `neume parse FILE`

Parses the file, walks it to the AST, runs the schedule pass, and prints a one-screen declaration summary. A parse failure exits 5; a schedule failure prints its diagnostic and exits 8. Both write the structural counts to stdout and the diagnostic to stderr. Useful for syntax / sanity checks in an editor's lint pipeline.

### `neume check FILE [--rules NAME] [--json]`

Schedules every voice, resolves the named rule set from the registry, and
prints stable, tick-ordered multi-voice diagnostics. The default rule set is
`fux_species`; the other bundled names are `chorale_voice_leading` and
`interlock`, and an unknown name reports the current registry contents. A
clean result exits zero. Detected violations are printed with voice names,
rule index, tick, and typed violation kind, then the command exits one.
With `--json`, the command writes one complete versioned document to standard
output. A failed check still writes every violation before it exits one.

```text
neume check examples/parallel_fifths.neu
neume check chorale.neu --rules chorale_voice_leading
neume check chorale.neu --rules chorale_voice_leading --json
```

### `neume check FILE --types [--json]`

Check definitions, record types, and module interfaces before score
preparation. A draft with typed holes reports their goals and exits zero.
Type errors exit 8. `--json` writes a versioned document with the `clean`
or `draft` status and the list of hole goals. A successful handler law
check adds a report in `law_checks` with its case count and domain identity.
A passing lens check reports its whole and replacement counts and domain
identity in `lens_checks`. [Compositional lenses](compositional-lenses.md#check-the-lens-laws)
Failed checks give the first counterexample and use the elaboration error
status.
[Typed holes](typed-definitions.md#typed-holes) · [Effect laws](checked-effects.md#effect-laws)

### `neume fmt FILE [--write]`

Parses the score and prints the canonical source. Without `--write`, formatted
source goes to stdout so it can be reviewed or diffed. With `--write`, the
file is replaced only after parsing succeeds.

```text
neume fmt score.neu
neume fmt --write score.neu
```

Formatting preserves ergonomic declarations such as `instrument`, inline
voice targets, `pattern` blocks, and role families.

### `neume lint FILE [--fix] [--write]`

Reports source that is valid but unnecessarily hard to read: redundant
default directives, repeated root seeds, explicit quantization already
implied by the active frame, and other safe simplifications. `--fix` prints
the corrected program; combine it with `--write` to update the file.

```text
neume lint score.neu
neume lint --fix score.neu
neume lint --fix --write score.neu
```

The linter does not invent musical intent. In particular, it preserves named
punctuation, role schemes, and other registry-backed abstractions.

### `neume expand FILE`

Prints the lower-level core program after surface desugaring. Use it to learn
what typed instruments, inline targets, and role-family declarations mean or
to diagnose a scheduler issue:

```text
neume expand examples/book/balinese/01-polos-sangsih.neu
```

Edit the original score after inspecting the expansion.

### `neume packages`

Queries the immutable package registry used by the application:

| Form | Output |
| --- | --- |
| `packages list` | exact installed package IDs, versions, summaries |
| `packages show PACKAGE` | complete sorts, components, sources, documentation, and modeling limits |
| `packages components` | every public component, with owning package and kind |
| `packages components --kind KIND` | constructors, notation, typed transforms, analyses, constraints, policies, realizers, or diagnostics |
| `packages components --package PACKAGE` | components supplied by one package |

Add `--json` for machine-readable output. Add `--source FILE` before the
action to restrict results to packages actually imported by that composition:

```text
neume packages --source song.neu list
neume packages --source song.neu components --kind typed-transform
```

The command reads the same `PackageContract` and `RegistrySnapshot` used
by the runtime.

### `neume inspect [--detail concise|expanded] VIEW FILE`

Reads a canonical JSON artifact from `FILE` (or `-` for standard input) and
prints a structure-aware view. `VIEW` is one of:

| View | Canonical carrier | Principal questions |
| --- | --- | --- |
| `abstract` | `MusicalDiagram` | Which stable entities and relations constitute this structure? |
| `analysis` | `Analysis` | Which context, region, frame, package, and sources support this reading? |
| `candidate` | `GeneratedCandidate` | Which hard rules passed and what local costs remain? |
| `selected-path` | `RealizationSearchResult` | Which globally optimized candidate path was selected? |
| `cost` | `RealizationSearchResult` | Which exact local and global costs determined the result? |
| `provenance` | `RealizationResult` | Which package, transform, correspondence, and decisions produced the concrete entities? |
| `audition` | `RealizationInspection` | Which candidates can I audition, why were others rejected, what is frozen, which anchors are manual, and which provenance and plan belong to the selection? |
| `source-provenance` | scheduled `.neu` source | Which retained structural result and entity evidence did this source materialize? |

Examples:

```text
neume inspect abstract diagram.json
neume inspect analysis analysis.json --detail expanded
neume inspect selected-path search.json --detail expanded
neume inspect cost search.json
neume inspect provenance result.json --entity entity1:...
neume inspect audition realization-inspection.json --detail expanded
neume inspect source-provenance composition.neu --binding realized
```

The `--entity` provenance query explains a concrete entity through the
canonical transform trace index. It can expose one-to-many correspondence
(including doublings), substitutions, package evidence, source context,
request/step identities, and structural provenance. Unknown entity identities
fail explicitly. Expanded mode shows complete payloads, relations,
requirements, exact diagnostics, and evidence fields; concise mode keeps stable
identities and principal decisions.

`audition` reads the common realization format used by tonal, SATB, serial,
spectral, modal, cyclic, and external packages. Concise output includes deterministic candidate ranks,
exact local costs, hard rejection rules, the monotone frozen prefix, manual
anchors, selected package provenance, and immutable materialization plan
identities. Expanded output adds named cost and evidence payloads.
The command checks the selected rank against the saved request and search
evidence before handing it to the package materializer.

### `neume play FILE [OPTIONS]`

Loads the file, builds a live runtime, resolves an explicit physical audio
profile, and pumps audio. Live playback requires either `--audio-profile PATH`
or the verified pair `--project-specification SPEC --project-lock LOCK`.
Per-field output overrides are `--audio-device`, `--audio-rate`,
`--audio-buffer`, `--audio-format`, `--audio-channels`, and repeated
`--audio-role CHANNEL=ROLE`. Input has corresponding `--audio-input-*` flags,
plus `--audio-input` and `--no-audio-input`.
Role overrides replace the complete persisted role list with unbound role
annotations, so they also disable an explicit profile channel map for that
direction. Author persistent `track/NAME`, `group/NAME`, `send/NAME`,
`master`, and `input/NAME` bindings in the audio profile.

`--project PATH` remains the separate `.neume-project` performance snapshot
option. It does not select physical audio. `--output PATH` is offline and
requires no profile. `--list-devices --json` prints the factual catalog used to
author profiles. The CLI reports exact negotiated input and output facts and
every fallback applied. It also reports `output_only`, `shared_device`, or
`independent_devices` clock mode. With independent devices, startup prints the
bounded bridge capacity, target fill, and correction limit. `--verbose` adds
current correction in parts per million and queue fill to the live status.
Audition mode is detected from the file.

Use `--scene NAME_OR_INDEX` to launch a particular scene, or
`--loop` and `--no-loop` to choose repetition. `--bpm` overrides the
initial tempo. `--click`, `--no-click`, and `--count-in BARS` override
the source metronome and count-in.

`--midi PORT` opens an additional output, and `--no-synth` uses external
MIDI alone. Use `--midi-in NAME=PORT[@CHANNEL]` to open another input
and `--midi-route EXPRESSION` to add a route, omitting the leading
`route` keyword. Both flags can repeat. `--midi-clock-master PORT` and
`--midi-clock-slave PORT` select clock ports. [MIDI input](../how-to/route-midi-in.md) · [MIDI clock](../how-to/sync-midi-clock.md)

The application polls the runtime's audio-fault coordinator while playing. A
fault stops transport, silences retained notes, and produces textual status.
Automatic recovery waits for the same persistent device identity and exact
configuration. A changed configuration keeps playback stopped until an operator
approves it. A successful recovery record
includes the silent gap, configuration decision, transport and session
revision continuity, and stale command and input counts observed before report
publication. In JSON diagnostic mode, a probe record contains the serialized
probe and exact missing endpoint identities, while a successful record contains
the complete `AudioRecoveryReport`. Work reserved before the replacement
callback cutoff remains rejected even if its producer inserts it after report
publication, so both discard fields explicitly end in `before_report`.
`--verbose` keeps text records newline-delimited instead of overwriting a
terminal line.

The `--output` (`-o`) flag writes a 16-bit stereo 48 kHz WAV instead of
opening a device. With `--seconds`, this is the offline-render path used by
`meter --analyze` internally. On an interactive terminal the render reports
progress in place on stderr; `--quiet` suppresses it and `--verbose` emits
periodic newline-delimited updates.

### `neume export -i FILE -o PATH -f FORMAT [--track-name NAME]`

Format is one of `midi`, `mpe`, `lilypond`, `musicxml`, `rpp`. `mpe`
realizes notes through the active tuning with one member channel per
overlapping note and a channel-local pitch bend. `--track-name` restricts any
format to one named voice. Without it, a single-voice source selects its lone
voice. A multi-voice source has target-specific behavior:

- `midi` writes a Type 1 Standard MIDI File with a conductor track and one
  track per voice.
- `mpe` combines every voice's notes and controls into one Type 0 MPE track.
  MPE member channels express simultaneous notes, not source-voice identity.
- `musicxml` writes one MusicXML part per voice.
- `rpp` writes one Reaper track per voice.
- `lilypond` reports an ambiguous-voice error and requires `--track-name`.

The program-level Lilypond language view used by `neume convert` and the TUI
is a separate interface that can represent several `\new Voice` blocks. The
`export -f lilypond` command instead writes one selected scheduled pattern.

Inputs can also be JSON-shaped `Pattern<MidiEvent>` on stdin (`-i -`); the format selector switches to JSON automatically.

Every successful export prints one compact JSON report to stdout after the
artifact and any requested provenance commit have completed. The report names
the target, support status, requested voices, exported voices, any hard voice
limit, and stable target-owned diagnostic codes for representation boundaries.
The voice and diagnostic lists use deterministic ordering. Redirect stdout if
you want to retain the report alongside the artifact:

```text
neume export -i song.neu -o song.mid -f midi > song.export.json
```

The scoped multi-voice Lilypond rejection also prints its JSON report before
the command exits with code 8. Its `lilypond.cli.single_voice_limit` diagnostic
records the tested one-voice limit and explains why `--track-name` is required.
No partial Lilypond file is written. Other parser, scheduler, I/O, and writer
failures continue to use their existing CLI errors and do not claim a completed
export report.

### `neume convert --from LANG --to LANG [--capability CAPABILITY] [FILE|-]`

Translates one native document through an implemented semantic route. `LANG`
is one of `neume`, `lilypond`, `abc`, `supercollider`, `csound`, `tidal-mini`,
`tidal`, `music-xml`, `smf`, or `scl`. `CAPABILITY` is `score`, `pattern`,
`transform`, `tuning`, `harmony`, `routing`, or `automation`.

The input defaults to stdin (`-`). `--output PATH` writes to a file instead of
stdout. Use a file path for binary SMF input and output. Other current carriers
are UTF-8 text.

If the current document has exactly one valid route to the target, the
capability can be omitted. If several routes are valid, the command reports an
ambiguity and requires `--capability`. It never resolves semantic ambiguity by
registry order.

```text
neume convert --from neume --to lilypond \
  --capability score score.neu --output score.ly

neume convert --from neume --to tidal \
  --capability pattern loop.neu --output loop.hs
```

The default policy rejects unrepresentable target fields. `--allow-lossy`
permits only losses declared by the selected target profile. A parse failure,
unsupported capability, forbidden loss, wrong text or binary carrier, or
ambiguous route exits nonzero with source and target context.

See the [foreign-language translation
reference](./foreign-languages.md) for the complete route matrix and explicit
nonclaims.

### `neume meter`

Three mutually-exclusive modes:

| Flag | What it does |
| --- | --- |
| `--master <WAV>` | Read a stereo WAV, print integrated LUFS, true-peak, EBU R128 / streaming / ATSC / podcast delivery summary. |
| `--analyze <NEU>` | Render the `.neu` file offline, print per-voice and per-bus LUFS / short-term / true-peak. |
| `--realtime` | Live session, one meter line per 100 ms to stderr. |

### `neume tunings`

`neume tunings list` prints the built-in tuning registry. `neume tunings show NAME`
prints one `TuningTable` as JSON. `neume tunings import SCALE.scl [--name NAME]`
parses Scala cents and ratio entries, inserts the implicit unison, and prints
the resulting table as JSON.

### Genre and recipe registry commands

| Command | Output |
| --- | --- |
| `neume genres list` | Display the registered genre names. Add `--json` for structured output. |
| `neume genres show NAME` | Print one genre definition. |
| `neume genres compose NAME [NAME ...] [--name RESULT] [--policy POLICY]` | Print the merged definition as JSON. The default `take_right` policy resolves conflicts in favor of the later input. |
| `neume genres punctuations list` / `neume genres punctuations show NAME` | List the registered punctuation models or print one activation as JSON. |
| `neume genres role-schemes list` / `neume genres role-schemes show NAME` | List the registered role schemes or print one activation as JSON. |
| `neume recipes --axis AXIS list` / `neume recipes --axis AXIS show NAME` | List the available recipes on an axis or inspect one recipe. |

See [Compose genres](../how-to/compose-genres.md) for merge policies and a worked example.

### `neume history <SUBACTION>`

The panproto-vcs facade. Sub-actions:

| Sub-action | What it does |
| --- | --- |
| `log --dir <DIR>` | Print every revision reachable from HEAD in reverse-chronological order. |
| `concepts --dir <DIR> [--rev REV]` | Print the olog concepts at the given revision (default HEAD). |
| `diff --dir <DIR> --from REV1 --to REV2` | Print structural diff between two revisions. |
| `blame --dir <DIR> --vertex VID [--rev REV]` | Walk the commit DAG and print attribution for a schema element. |
| `blame-bar --dir <DIR> --bar N` | Print the revision that introduced the section covering bar N. |
| `branch --dir <DIR> --name NAME --at REV` | Create a branch at a revision. |
| `merge --dir <DIR> --branch NAME [--author AUTHOR]` | Merge a branch into the current branch. |
| `bisect --dir <DIR> --good REV --bad REV --vertex VID` | Find the first revision that contains a schema vertex. |
| `merge-base --dir <DIR> --a REV1 --b REV2` | Print the lowest common ancestor of two revisions. |
| `is-ancestor --dir <DIR> --ancestor REV1 --descendant REV2` | Exit 0 if first is an ancestor of second, else exit 1. |
| `olog --dir <DIR> [--rev REV] [--union] [--format concepts\|dot]` | Emit the olog at a revision (or the union of all revisions). |

Revisions are 64-character hex object ids.

### `neume olog <SUBACTION>`

Queries an olog of the current workspace registry.

| Sub-action | What it does |
| --- | --- |
| `dot [--theories\|--architecture] [--root ROOT]` | Emit Graphviz DOT. `--theories` adds category-theory projections; `--architecture` selects the generalized identity/context/structure/analysis/transform/realization/package projection. `--root ROOT` restricts output to a reachable slice. |
| `concepts [--theories\|--architecture]` | List concept names in the selected projection, lexicographically sorted. |
| `path [--theories\|--architecture] --from FROM --to TO` | Shortest directed path between two concepts, one concept id per line (empty output if no path). |
| `architecture-path QUERY` | Execute a named generalized path such as `realization-to-provenance` or `registry-to-package`. |
| `query realizes --result RESULT.json --source ENTITY` | List concrete entities realizing an abstract entity by following correspondence branches. |
| `query introduced-by --result RESULT.json --entity ENTITY` | Show the persisted transform trace that introduced a concrete entity. |
| `query competing-analyses OVERLAY.json...` | List regions carrying multiple distinct stable analyses and their packages. |
| `query doubling --request REQUEST.json --result RESULT.json --source ENTITY` | Show the complete policy, derivation, and provenance evidence for a one-to-many realization. |
| `query package --result RESULT.json --operation NAME` | List exact package versions attributed to a structural operation. |

The transform registry is a separate top-level command, `neume transforms list`, not an `olog` sub-action.

### `neume project lock SPECIFICATION [--output LOCK]`

Loads and normalizes a `.neume-spec.toml` project specification, resolves every
declared local file or directory without network access, and atomically writes
canonical `.neume-lock.json`. The default output replaces
`piece.neume-spec.toml` with `piece.neume-lock.json`. Missing, changed,
unsupported, or invalid content fails with its exact project field path.

### `neume project metadata SPECIFICATION [--lock LOCK]`

Prints normalized project metadata as JSON without starting audio or Wasmtime.
Without `--lock`, referenced files do not need to exist and `lock_status` is
`not_supplied`. With `--lock`, the command verifies the complete lock and emits
it with `lock_status` set to `verified`.

### `neume project audio-profile SPECIFICATION --lock LOCK`

Verifies the project and exact selected profile bytes, parses those bytes with
the runtime audio schema at the CLI application edge, and prints the path,
digest, byte length, profile identity, and schema version as JSON. It does not
enumerate devices or start audio.

### `neume project extensions SPECIFICATION --lock LOCK`

Verifies the manifest and component bytes against the project lock and
activates the exact sandboxed WebAssembly components in Wasmtime. Read the
extension report to see which components the host admitted. See
[Project specification](project-specification.md) for the declarations and
the limits on extension capabilities.

### `neume project save FILE --output PROJECT.json`

Loads `FILE.neu`, builds a fresh session and its plugin hosts without opening
an audio device, captures bus levels, plugin parameters, cooperative bounded
CLAP or VST3 state, scene assignments, and mixer settings, then writes
`PROJECT.json`. The `--output` flag also accepts `-o`; it defaults to
`<source>.neume-project` next to the source file. The file is a strict JSON
`Project`. Unsupported native state is reported while parameter capture
continues.

### `neume project load PROJECT.json --audio-profile PROFILE.toml`

Reads `PROJECT.json`, locates the `.neu` source it references, warns on stderr
if the recorded source SHA does not match the file on disk and continues,
boots a runtime, restores exact-identity native plugin state, and applies the
project's parameter and other overrides. Missing, changed, or incompatible
plugins produce visible diagnostics rather than receiving unchecked bytes.

### `neume project diff FROM.json TO.json`

Prints a structural diff: which bus levels changed, which plugin params, which mixer settings. Output is human-readable; for machine consumption read the two project files directly.

### `neume project bundle pack SPECIFICATION --lock LOCK --project PROJECT -o BUNDLE`

Verifies the existing project specification and lock, checks the live snapshot
against its exact relative source, and streams all locked distributable bytes
into a deterministic `.neume-bundle`. Repeated `--stem` and `--stem-manifest`
paths add optional render artifacts. Repeated `--require-plugin` and
`--require-device` values record external resources without copying their
binaries.

### `neume project bundle inspect BUNDLE`

Validates canonical framing, paths, finite resource limits, owner documents,
and every payload digest. Repeated `--available-plugin`, `--available-device`,
and `--available-native-package` values describe the receiving host. The JSON
result includes the manifest and complete `missing_requirements` list.

### `neume project bundle unpack BUNDLE --destination DIRECTORY`

Validates the complete archive and host requirements before staging files.
The command streams files into a fresh directory, verifies the staged project
with its existing lock owner, and publishes it with one filesystem rename. A
destination found during preflight is rejected. See [Checked project
bundles](./project-bundles.md) for requirement syntax, limits, and concurrency
semantics.

### `neume replay PERF --source FILE -o OUT.mid`

Loads a strict-versioned `.neume-perf` log, replays its timestamped commands
against the original `.neu` source, writes the deterministic MIDI result, and
prints the applied-command transcript. The command rejects missing or incompatible performance data.

The same performance word can contain live source revisions. Replay preserves
their stable identities, sparse or full-reload classification, bounded queue
decisions, actual runtime commit order, prepared sparse cut and crossfade
steps, full-reload state-transfer reports, and adapter lifecycle. Rejected,
coalesced, and dropped revisions remain visible but never replace the last
known good sounding state. The command rejects truncated commands or evidence.

```text
neume replay set.neume-perf --source song.neu -o replay.mid
```

### `neume plugin <list|params>`

`neume plugin list PATH` lists the classes in a VST3 bundle or CLAP entry.
`neume plugin params PATH SELECTOR` opens the selected class long enough to
list its parameters, ranges, defaults, and flags.

### `neume completions SHELL`

Writes a completion script to stdout. Redirect it to the location expected by
your shell, for example `neume completions zsh > _neume` or
`neume completions bash > neume.bash`.

### `neume man --dir DIR`

Writes `neume.1` plus pages for every command and nested action into `DIR`.
The generated files are ordinary troff manual pages suitable for installation
under a `man1` directory.

## Machine-readable output

These are the current `--json` output formats. They may change between
prereleases.

`--diagnostic-format json` emits JSON Lines on standard error. A source error
first emits a `diagnostic` record with `code`, `severity`, `path`, byte, row,
column, source line, caret, and hints. The process then emits an `error` record
with its stable `kind`, `exit_code`, and message. An invalid command line emits
an `argument_error` record. For example:

```json
{"schema_version":1,"record":"error","kind":"parse_failure","exit_code":5,"message":"source parse failed"}
```

`neume check FILE --json` emits one document on standard output:

```json
{
  "schema_version": 1,
  "status": "failed",
  "rule_set": "fux_species",
  "voice_count": 2,
  "violation_count": 1,
  "violations": [
    {
      "tick": 480,
      "voices": ["lower", "upper"],
      "rule_index": 0,
      "kind": "parallel(interval_pc=7,motion=parallel)"
    }
  ]
}
```

The failed result exits one after writing the complete document. The clean
result uses `"status": "clean"`, an empty array, and exit zero.

`neume export` always emits a compact version 1 report on stdout for a
completed artifact, and before the scoped multi-voice Lilypond rejection. Its
shape is:

```json
{
  "schema_version": 1,
  "target": "midi",
  "support_status": "supported",
  "voices": {
    "requested": ["bass", "lead"],
    "exported": ["bass", "lead"],
    "limit": null
  },
  "diagnostics": [
    {
      "owner": "neume_output::midi",
      "code": "midi.section_structure_not_emitted",
      "summary": "SMF output does not encode Neume section identities or boundaries"
    }
  ]
}
```

The diagnostic array lists target-specific results. The example shows one
Lilypond diagnostic.

`neume genres list --json`, `neume recipes -a AXIS list --json`, and
`neume transforms list --json` emit sorted arrays of strings:

```json
["ambient", "spectral", "western_12tet"]
```

`neume meta FILE --json` emits:

```json
{
  "ppq": 480,
  "points": [
    {
      "tick": 0,
      "bpm": 120.0,
      "ramp": {
        "target_tick": 1920,
        "target_bpm": 128.0,
        "curve": "linear"
      }
    }
  ]
}
```

`neume meter --analyze FILE --json` emits:

```json
{
  "seconds": 32.0,
  "sample_rate": 48000,
  "master": {
    "integrated_lufs": -14.2,
    "short_term_lufs": -13.8,
    "true_peak_l_db": -1.0,
    "true_peak_r_db": -1.1
  },
  "tracks": [
    {
      "name": "lead",
      "kind": "Midi",
      "integrated_lufs": -20.0,
      "short_term_lufs": null,
      "true_peak_l_db": -4.2,
      "true_peak_r_db": -4.4
    }
  ]
}
```

Non-finite master or per-track LUFS values are encoded as `null`.

`neume plugin list PATH --json` emits:

```json
[
  {
    "id": "class-or-plugin-id",
    "name": "Instrument",
    "vendor": "Vendor",
    "description": "Instrument class"
  }
]
```

`neume plugin params PATH SELECTOR --json` emits:

```json
{
  "plugin_name": "Instrument",
  "plugin_vendor": "Vendor",
  "sample_rate": 48000.0,
  "block_size": 128,
  "params": [
    {
      "id": 1,
      "name": "Cutoff",
      "min": 0.0,
      "max": 1.0,
      "default": 0.5,
      "flags": ["automatable"]
    }
  ]
}
```

## Exit codes

The mapping from `CliError` to exit status is `exit_code_for` in [`crates/neume-cli/src/main.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-cli/src/main.rs); that function is the source of truth, and this table mirrors it so the two cannot drift.

| Code | `CliError` variant(s) | Meaning |
| --- | --- | --- |
| 0 | (none) | Success |
| 1 | `SilentExit(1)` | A shell predicate reported false (for example `history is-ancestor` on a non-ancestor pair); nothing is printed |
| 2 | `Io` | File read/write error (file not found, permission denied, EOF during read, ...) |
| 3 | `Json` | Input pattern JSON parse error |
| 4 | `Midi`, `MusicXml` | MIDI or MusicXML export write error |
| 5 | `ParseFailure` | The `.neu` source did not parse |
| 6 | `UnknownGenre`, `UnknownRecipe`, `UnknownTuning`, `UnknownVoice` | A named genre, recipe, tuning, or voice was not found |
| 7 | `ComposeRequiresNames`, `Compose` | Genre composition failed (or was called with no names) |
| 8 | `Schedule`, `NoVoices`, `AmbiguousVoice` | Schedule pass failed, no voices declared, or an ambiguous voice selection |
| 9 | `FromProgram` | Building a live session from the program failed |
| 10 | `Output` | Foreign-DSL output write error (Lilypond emission) |
| 11 | `ImportResolution` | An `import` could not be resolved (missing module file, unparsable module, or a circular import chain) |
| 12 | `Usage` | Invalid flag combination or argument value |
| 13 | `Runtime` | Live or offline runtime error |
| 14 | `Plugin` | Plugin host or bundle load error |
| 15 | `ProjectSpecification` | Project specification, lock, local content, or component-manifest resolution failed |

Exit code `1` is produced only by `SilentExit(1)`, the false result of a shell predicate. clap's own argument-parsing failures (unknown flag, conflicting flags, missing required argument) exit with clap's conventional code `2` before any handler runs.

## See also

- [Reference: TUI](./tui.md) for the `neume-tui` binary.
- [How-to: install and set up](../how-to/install.md) for installation.
- [Reference: file formats](./file-formats.md) for what each `export` format writes.
- [Reference: project file](./project-format.md) for the `.neume-project` schema.
- [Reference: project specification and lock](./project-specification.md) for
  `.neume-spec.toml` and `.neume-lock.json`.
- [Reference: accessibility status](./accessibility.md) for tested keyboard,
  color-independent, diagnostic, and non-audio routes and their evidence gaps.
