# Release readiness gate

Review the exact artifacts you intend to publish. The `release-candidate`
job collects the installed-artifact reports and external review records. A
designated maintainer approves that candidate through `release-readiness`.

## Prepare the candidate

Run the rehearsal on Linux x86-64, macOS Intel, macOS Apple silicon, and
Windows x86-64. Each host writes a report. `bind-rehearsal` records the
version, full workflow commit, and SHA-256 of the candidate `SHA256SUMS` in
each report. Compare the asset claims with the manifest and resolve blockers
for each shipped surface before preparing a candidate.

With four passing reports and the required approvals below, the job writes
`release-candidate.json`. Its digest in the workflow summary identifies the
candidate a reviewer is being asked to approve. [Installed artifact rehearsal](../rehearsal/README.md)

## Record the external reviews

For each record in `evidence/`, keep the detailed evidence within the
appropriate access boundary and commit the approved record and the safe
artifact it names. Include the candidate version, a relative artifact path
and SHA-256, reviewer names, a review timestamp, and a durable decision
reference. The artifact must be a regular file inside this directory. If
validation fails, check for a path escape, a symlink, an unknown key, an
over-limit input, a placeholder, or stale evidence.

| Record | What to review |
| --- | --- |
| REL-007 | The installed native artifacts on four hosts, their checksums, and the prerelease's known limitations. |
| OPS-001 | A supervised eight-hour stage run with hardware, versions, topology, recovery results, anomaly dispositions, and public-safe logs. |
| GOV-001 | Monitored contacts and dated security and governance tabletop exercises. |
| ACC-001 | Clean-host keyboard, screen reader, physical-terminal, and perception checks for shipped interfaces. |

Every release requires REL-007 and all four installed-artifact reports.
For v0.x, OPS-001, GOV-001, and ACC-001 are advisory. The candidate lists
them as pending if there is no accepted evidence for its version. Starting
with v1.0.0, publication requires all four records to be accepted. Review
a record again when its evidence or candidate version changes.
[Evidence schema](evidence.schema.json) · [Stage soak](../../ops/stage-soak/README.md)

## Approve the exact run

Configure `release-acceptance` with required reviewers, administrator bypass
disabled, and deployment limited to release tags. A designated reviewer opens
the environment's deployment URL, checks the candidate digest and evidence,
and records approval in GitHub. If the repository has one maintainer, only the
account named in the environment's `NEUME_SOLE_MAINTAINER` variable can approve
a run it initiated. See [Configure the repository](../../RELEASING.md#configure-the-repository)
for the GitHub settings.

The gate reads approval history from that run. A rejection, a missing
review, or candidate bytes that differ from the reviewed bytes fails the
gate. A new candidate needs a fresh workflow run and approval. After approval, publishers use the
artifacts from that same run.

Run the local contract tests from a checkout. The protected environment
supplies authenticated approval history during a release.

```console
python3 -m unittest discover -s release/readiness/tests -v
```

[Release procedure](../../RELEASING.md)
