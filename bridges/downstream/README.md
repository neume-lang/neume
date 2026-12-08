# Downstream bridge runners

Run a downstream profile to check the source Neume emits in the target
tool. Csound renders a WAV for comparison, while LilyPond engraves a
score. Each profile also checks that the installed tool rejects its
invalid fixture.

## Pinned profiles

| Profile | Runner | What it checks |
| --- | --- | --- |
| `tidal-1.10.1-ghci-v1` | Tidal `1.10.1`, GHC `9.8.2` | Evaluate emitted statements in GHCi and reject malformed Haskell. |
| `supercollider-3.14.1-sclang-v1` | `sclang` `3.14.1` | Evaluate emitted pattern code and reject malformed source. |
| `csound-6.18.1-render-v1` | Ubuntu Csound `1:6.18.1+dfsg-1ubuntu4` | Parse and render, compare the WAV with the expected result, and reject an invalid orchestra. |
| `lilypond-2.24.4-engrave-v1` | LilyPond `2.24.4` | Engrave emitted notation and reject malformed notation. |

The installers check the SuperCollider and LilyPond downloads against
upstream digests. For Csound, the installer requests the exact Ubuntu
package version. For Tidal, it pins Tidal, GHC, Cabal, and the Hackage index.
The LilyPond binary must accept the `\version "2.24.0"` family Neume emits.
[Profile definitions](profiles.json)

## Run without external tools

Validate the profiles and fixtures from the checkout. Use the local
not-run report to record that no external tools ran.

```console
python3 bridges/downstream/run.py validate
python3 bridges/downstream/run.py record-not-run \
  --output /tmp/neume-downstream-not-run.json
cargo test -p neume-foreign --test downstream_profiles
```

`validate` checks manifest revision 8, all seven capability routes per bridge,
profile identities, fixture digests, and the Csound golden contract. It can
run in a checkout without any of the target programs installed.

## Run one installed profile

Install the pinned tool for the profile you want. Then run the profile from
the checkout. For example, check the Csound render with this command.

```console
python3 bridges/downstream/run.py run \
  --profile csound-6.18.1-render-v1 \
  --output-dir /tmp/neume-csound-evidence
```

The runner regenerates the bridge source and manifest through the Rust helper
and checks the executable version. If it fails before opening the tool, look
for fixture drift, the wrong manifest revision, or an executable-version
mismatch. If it reaches the tool, check the positive and negative results in
the report and, for Csound, the golden audio check.

## Scheduled workflow

Run `downstream-bridges.yml` manually for a profile or wait for its monthly
run. Each job installs one target program and uploads its logs, rendered
artifacts, manifest snapshot, and evidence. These jobs can run separately
from library, CLI, and audio builds.

## Evidence boundary

Cite the `evidence.json` for the profile you ran. It records the exact runner
and fixtures, positive and negative results, and canonical bridge record.
Its `canonical_manifest_updated` field is `false`. The registry continues to
show `not_run` until a separate review changes that claim.
[Example report without a downstream run](evidence/local-not-run.json)
