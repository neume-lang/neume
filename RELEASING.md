# Releasing Neume

A native prerelease candidate is one Git commit, one version, and one `SHA256SUMS` over the artifacts built from that commit. The release workflow rehearses those artifacts on clean hosts. A designated maintainer must approve that candidate before any publisher can run. The [release artifact reference](book/src/reference/release-artifacts.md) identifies the included surfaces.

Neume's prerelease compatibility policy applies to the language, APIs, schemas, project files, and editor protocol. [Governance](GOVERNANCE.md) names the release authority. [Security](SECURITY.md), [Support](SUPPORT.md), and the [Code of Conduct](CODE_OF_CONDUCT.md) define the reporting and escalation routes.

## Configure the repository

Protect `main` with the regular CI gate. Restrict release tag creation and package publisher environments to authorized maintainers and release tags. Configure the approval environment before the first tag.

| Environment | What to configure |
| --- | --- |
| `release-acceptance` | Require designated human reviewers, disable administrator bypass, and allow only release tags. Enable **Prevent self-review** when a second maintainer is available. For a sole maintainer, designate that account as the required reviewer, set `NEUME_SOLE_MAINTAINER` to its GitHub login as an environment variable, and allow self-review. Confirm the repository's plan and visibility support required reviewers before tagging. |
| `pypi` | Register the repository, workflow file `release.yml`, and environment as the PyPI Trusted Publisher. |
| `crates-io` | Follow the [crates.io playbook](docs/maintainers/crates-io.md). The ordinary publisher uses OIDC. Initial crate creation uses a separate protected bootstrap setting and temporary token. |
| `vscode-marketplace` | In the [Marketplace publisher settings](https://marketplace.visualstudio.com/manage), add a Trusted Publishing policy for this repository, the `release.yml` workflow, and the `vscode-marketplace` environment. |
| `github-pages` | Set the Pages source to GitHub Actions. Allow `main` for the website workflow and release tags for the full documentation bundle. |

The GitHub Release job receives `contents: write` after the same review gate. Tag provenance and access to the workflow are governed by the repository's tag ruleset and maintainer policy. See [GitHub's environment setup instructions](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) for plan and repository visibility constraints.

Before the first release, run **Publish website** from `main` to publish
the homepage and book. The native release workflow also generates the
Python API reference from the candidate wheel.

## Rehearse the candidate

Version the workspace, Python package, and editor extension together. Tag names use `vMAJOR.MINOR.PATCH` and have to match all three version sources. Check the proposed notes and crate archives locally.

Tag a commit after it lands on `main` and passes CI there. For `v0.1.0`,
the workflow verifies the reviewed public root and checks every commit in
the candidate history for tracked private files. Release fixes can land
as reviewed commits on top of that root.

The first release has [reviewed notes](release/notes/v0.1.0.md) in its
tree. The generator uses those exact bytes for the candidate. Later versions
can add their own notes or let the generator summarize commit subjects
since the previous tag.

```console
./scripts/verify-public-packages.sh
./scripts/generate-release-notes.sh 0.1.0 /tmp/neume-release-notes.md HEAD
```

Run the repository checks first. To rehearse an open pull request, apply
the `release-candidate` label. To rehearse a branch, select it under
**Actions → release → Run workflow**, or use the GitHub CLI.

```sh
gh workflow run release.yml --ref "$candidate_branch"
```

Both routes run full CI and install the constructed artifacts on clean runners.
Publication requires a version tag and the separate approval below.
[Contributor checks](CONTRIBUTING.md)

Inspect the notes and artifact manifest. The candidate includes four native archives and four inspected, target-specific VSIX files, three Python wheel distributions, five foundational `.crate` archives, and a documentation archive. Linux wheels and source-built native archives have distinct platform contracts. The installation book gives the exact targets. [Release artifacts](book/src/reference/release-artifacts.md)

On each of the four targets, the rehearsal installs a downloaded archive into a temporary prefix. It probes the CLI, TUI, wheel, and VSIX, renders a first example, resolves a locked audio profile, and activates a Wasm component. The Linux runner also rebuilds a downstream project using the downloaded crates, opens the assembled book and Python API pages, and executes a score in the pinned Csound package. Each observation records the checked asset hashes.

## Review evidence and approve publication

1. Record release authority, the proposed commit and version, delegated permissions, disclosed conflicts, and how each unresolved private security report was handled. Keep confidential details in the security reporting channel.
2. Review the four-host rehearsal and document known limitations in the REL-007 [readiness record](release/readiness/README.md). For v0.x, the physical stage run, governance exercises, and human accessibility reviews are advisory. The candidate records which of these reviews are pending. Starting with v1.0.0, all four records require acceptance.
3. Have the authorized release operator create and push an annotated tag pointing to the reviewed release commit.

   ```console
   git tag -a v0.1.0 -m 'Neume v0.1.0'
   git push origin v0.1.0
   ```

4. Open the tag run. The `release-candidate` job validates all four installed-artifact reports and the required records from the tag. Its `release-candidate.json` records the version, commit, checksum manifest digest, report hashes, accepted evidence hashes, and any pending advisory reviews.
5. As a designated reviewer, open the `release-acceptance` environment's candidate artifact. Compare its digest with the preparation job summary, inspect the evidence and release limitations, and approve or reject that deployment in GitHub. The gate reads the run's approval history and binds the approval to the prepared candidate hash. The initiator can approve only when their login matches `NEUME_SOLE_MAINTAINER`. Use a fresh workflow run for a fresh candidate and approval.

You can exercise artifact construction and installation while an evidence record says `not_ready`. A tagged run with incomplete required evidence stops before requesting approval. All publishers wait for a successful `release-readiness` job.

## Verify each distribution

GitHub Releases hosts the CLI and TUI archives. PyPI hosts the Python package, the Marketplace hosts the VSIX files, crates.io hosts the foundational Rust packages, and GitHub Pages serves the book and Python API. These jobs can publish concurrently after approval. The crates.io publisher processes dependencies in order and checks the public index digest for each uploaded archive. [Crates.io playbook](docs/maintainers/crates-io.md)

Check the resulting channels against the candidate. Start `neume --version` and `neume-tui --version` on each supported host. Import `neume` from the installed wheel. Open a `.neu` file with each target-specific VSIX and check its language-server version. Open the book and Python API from the published site. Verify the downloadable assets against `SHA256SUMS`.

## Handle a failed release

Keep the candidate, logs, approval result, and registry receipts. Establish which channels accepted which exact asset digests. An existing tag and the assets attached to it are immutable. If publication was partial, publish the correction under a new version after a fresh rehearsal and approval. For crate visibility delays and exact-byte retry behavior inside the same publication job, follow the [crates.io playbook](docs/maintainers/crates-io.md).
