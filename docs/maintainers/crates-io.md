# Publishing the Rust libraries

The Rust release publishes `neume-core`, `neume-cat`, `neume-bus`,
`neume-hierarchy`, and `neume-package`. The packaging job checks that list
against Cargo metadata. Set the publication status explicitly when you add
a workspace crate.

## From workspace to archive

Each `.crate` archive contains a normalized manifest that resolves
workspace paths and Git URLs through registry dependencies. The job
checks the manifests and README files in the archives and builds a consumer
against the five unpacked packages. The consumer obtains external
dependencies from crates.io.
[Panproto’s publication workflow](https://github.com/panproto/panproto/blob/v0.78.0/.github/workflows/publish-crates.yml) ·
[Cargo package](https://doc.rust-lang.org/cargo/commands/cargo-package.html)

The package job calls `cargo package --locked --no-verify` with all five
packages selected. Cargo uses a local registry to assemble interdependent
crates before their first publication. The downstream consumer verifies
the resulting archives and normalized manifests together. For each archive
the job compares the packaged MIT notice with the root `LICENSE` and checks
the README and Git commit recorded in the package.

The reusable package job uploads the archives as `neume-rust-packages`. The release workflow includes them in `SHA256SUMS` and exercises those files during the clean-host rehearsal. The crates.io publisher checks the same archive hashes and Git commit before it requests credentials. Locally, `NEUME_PACKAGE_ALLOW_DIRTY=1 ./scripts/verify-public-packages.sh` lets you exercise packaging while editing. The uploader requires clean commit metadata, so local dirty archives cannot take the publication path.

## Dependency order and registry confirmation

The publisher reads the normalized manifests with `cargo metadata --no-deps` and sorts the five crates by their dependencies. Build dependencies, optional dependencies, target-specific dependencies, and development dependencies all enter the sort. In the current graph, `neume-core` precedes `neume-cat`, and `neume-cat` precedes `neume-bus`, `neume-hierarchy`, and `neume-package`. The order is derived each time, and a cycle causes the preflight to fail.

The publisher checks all five versions for collisions before uploading.
It sends the checked archives through Cargo's Registry Web API and confirms
each version and checksum in the crates.io sparse index. If an upload
response is lost, the index records whether the upload took effect. A retry
reuses an unyanked version with the same checksum. A different checksum
or a yanked version needs a maintainer decision.
[Cargo Registry Web API](https://doc.rust-lang.org/cargo/reference/registry-web-api.html#publish) ·
[Cargo registry index](https://doc.rust-lang.org/cargo/reference/registry-index.html)

## Registry setup

The ordinary path uses crates.io Trusted Publishing. Configure the verified repository, `release.yml` workflow, and `crates-io` environment on the settings page for each crate. Require approval on the GitHub environment and restrict deployments to release tags. The auth action exchanges the workflow identity for a short-lived token and revokes it at the end of the job. Once every crate is configured, the registry's Trusted Publishing Only setting can require this route for future releases. [Rust Trusted Publishing announcement](https://blog.rust-lang.org/2025/07/11/crates-io-development-update-2025-07/) · [Trusted Publishing Only](https://blog.rust-lang.org/2026/01/21/crates-io-development-update/) · [Rust auth action](https://github.com/rust-lang/crates-io-auth-action)

Crates.io requires the first version of a new crate to be created with a maintainer token. Before approving a first release, check whether each name is available or its existing crate is controlled by the release owner. To create a new crate from the approved candidate, set `CRATES_IO_BOOTSTRAP` to `true` for the release, with a short-lived `CRATES_IO_BOOTSTRAP_TOKEN` scoped to the required publish permission in the protected `crates-io` environment. Remove the setting and revoke the credential after the first publication. Register the five Trusted Publishers before the next release. An OIDC failure during an ordinary release is a reason to correct the registry configuration. It does not enter bootstrap mode.

## Publish and recover

Proceed through the [release runbook](../../RELEASING.md) and the [readiness gate](../../release/readiness/README.md). The tag job downloads the checked archives and validates them offline before requesting a token. You can use the same check to inspect downloaded artifacts from the tag run.

```sh
./scripts/publish-public-crates.sh --dry-run \
  --artifacts candidate --checksums candidate/SHA256SUMS \
  --version "$release_version" --commit "$release_commit"
```

After a partial upload or registry timeout, preserve the artifacts and rerun the failed publisher against that candidate. It confirms versions already recorded at crates.io before continuing in dependency order. If you change a release artifact, prepare a new version and rehearse it through the same gates. Once all five uploads finish, verify the published versions and checksums in the sparse index and try a minimal Cargo project with registry dependencies. Those checks exercise what a reader can install after publication.
