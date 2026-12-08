# Dependency and License Policy

Neume is an MIT-licensed prerelease project. The repository checks every
workspace dependency, including optional and platform-specific dependencies,
before it accepts a change.

## Policy

Dependencies must satisfy all of these rules:

- The license expression must be covered by the explicit allowlist in
  `deny.toml`.
- Registry dependencies must come from crates.io.
- Git dependencies are denied unless their exact repository is listed in
  `deny.toml`. Panproto is the only approved Git source.
- RustSec vulnerabilities, unmaintained packages, and yanked packages fail the
  audit unless an explicit, reasoned exception is recorded.
- GPL, LGPL, AGPL, and proprietary-only dependencies are not allowed in the
  public MIT workspace.

Prefer upgrading, replacing, or removing the dependency. For an
unavoidable exception, name the package or advisory, explain why Neume
is unexposed, link the removal issue, and give a review date. A
non-conflicted maintainer must approve and record the decision. Report a
suspected compromise, malicious release, exposed publication credential,
or exploitable advisory through the private security route.
[Governance](GOVERNANCE.md) · [Security](SECURITY.md)

## Local verification

CI uses cargo-deny 0.20.2 and cargo-audit 0.22.2. Install those exact versions:

```console
cargo install --locked cargo-deny --version 0.20.2
cargo install --locked cargo-audit --version 0.22.2
```

Run the same gates as CI from the workspace root:

```console
cargo deny check licenses sources
cargo audit --deny warnings
```

`cargo-deny` checks licenses and sources. `cargo-audit` checks the locked
dependencies against RustSec advisories. The CI `cargo machete` job
reports unused direct dependencies.

## Changing the policy

A dependency change that needs a new license or source must update `deny.toml`
in the same pull request. The change description must identify:

1. the dependency and the workspace capability that requires it;
2. the license expression and why it is compatible with Neume's MIT
   distribution;
3. the registry or exact Git repository;
4. any duplicate-version effect and the plan for convergence;
5. the local output from both policy commands.

Do not add broad organization-level Git allowances. Approve individual
repositories so a new source always receives review.

## Optional provider boundaries

Capabilities that require separately licensed code belong behind
application-supplied provider traits. The public workspace may define and test
the provider contract, but its default build must report the capability as
unavailable and must not bundle the incompatible implementation. Ableton Link
uses this model through `neume_rt::LinkProvider`.

The GPL-2.0-or-later implementation lives in the independent
`providers/ableton-link` workspace. It has its own manifest, lockfile, license,
build, tests, and install prefix. The root workspace neither lists nor resolves
it. Verify both sides of that boundary with:

```console
./scripts/ableton-link-provider.sh boundary
```

Build and test the provider only by following the
[provider workflow](providers/ableton-link/README.md). Root release binaries,
crate archives, wheels, extensions, documentation, and SBOMs must never include
the provider dependency graph or binary. Ableton's
[official Link license](https://github.com/Ableton/link/blob/master/LICENSE.md)
is GPLv2+ or a separate proprietary license; this repository does not interpret
which option is appropriate for a downstream application.
