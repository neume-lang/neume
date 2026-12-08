# Release readiness gate

The `release-candidate` job collects installed-artifact reports and external
review records for a single set of artifacts. A second maintainer approves
that set through `release-readiness`.

## Prepare the candidate

Run the rehearsal on Linux x86-64, macOS Intel, macOS Apple silicon, and
Windows x86-64. Each host writes a report. `bind-rehearsal` records the
version, full workflow commit, and SHA-256 of the candidate `SHA256SUMS` in
each report. Compare the asset claims with the manifest and resolve blockers
for each shipped surface before preparing a candidate.

After four passing reports and approval of the records below, the job
writes `release-candidate.json`. Use the digest in the workflow summary
to identify the candidate under review.
[Installed artifact rehearsal](../rehearsal/README.md)

## Record the external reviews

Commit each approved record under `evidence/` with the artifact it names.
Keep private details with the reviewers who have access to them. Each
record includes the candidate version, the artifact's relative path and
SHA-256, the reviewers' names, the review timestamp, and a durable decision
reference. The artifact must be a regular file inside `evidence/`. If
validation fails, check for a path escape, a symlink, an unknown key, an
over-limit input, a placeholder, or stale evidence.

| Record | What to review |
| --- | --- |
| REL-007 | The installed native artifacts on four hosts, their checksums, and the prerelease's known limitations. |
| OPS-001 | A supervised eight-hour stage run with hardware, versions, topology, recovery results, anomaly dispositions, and public-safe logs. |
| GOV-001 | Monitored contacts and dated security and governance tabletop exercises. |
| ACC-001 | Clean-host keyboard, screen reader, physical-terminal, and perception checks for shipped interfaces. |

A `not_ready` record still needs evidence and approval. Review the record
again if the evidence or candidate version changes.
[Evidence schema](evidence.schema.json) · [Stage soak](../../ops/stage-soak/README.md)

## Approve the exact run

Configure `release-acceptance` with required reviewers, self-review
prevention, administrator bypass disabled, and deployment limited to release
tags. Open the environment's deployment URL, compare the checksums to the
candidate and its evidence, then have a maintainer other than the initiator
record approval in GitHub.

The gate reads approval history from that run. A rejection, a missing
review, or candidate bytes that differ from the reviewed bytes fails the
gate. A rerun needs its own approval. After approval, publishers use the
artifacts from that same run.

Run the local contract tests from a checkout. The protected environment
supplies authenticated approval history during a release.

```console
python3 -m unittest discover -s release/readiness/tests -v
```

[Release procedure](../../RELEASING.md)
