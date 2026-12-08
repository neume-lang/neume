# Neume Support Policy

You can ask for help with Neume through GitHub Issues. Maintainers triage
reports on a best-effort basis. Include the version or commit you're using.

## Current support status

| Surface | Current status |
| --- | --- |
| Tagged prereleases | Best-effort help for the latest prerelease |
| Source builds from `main` | Development assistance on a best-effort basis |
| Local forks and modified builds | Maintained by their authors |
| Third-party plugins, audio drivers, devices, and package registries | Governed by their providers |

A prerelease may replace APIs, syntax, schemas, project files, crate
boundaries, examples, and tools. Fixes may require updating to a newer
commit when the project chooses against a backport.

## Where to ask

Use a GitHub issue for a reproducible Neume defect, documentation error, or
focused feature proposal. Before opening one:

1. search existing issues and current documentation;
2. reproduce against an unmodified recent checkout when practical;
3. reduce the example while retaining the failure; and
4. remove credentials, personal data, proprietary plugin state, and music you
   cannot share.

Include the commit, operating system, toolchain, command, expected result,
actual result, and smallest shareable source or project. For audio or plugin
problems, also include the backend, device or plugin identity, sample rate,
buffer size, and whether the built-in synth reproduces the problem.

Do not report a vulnerability publicly. Follow [SECURITY.md](SECURITY.md).
Report private conduct concerns through [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## Response expectations

The project targets initial issue triage within fourteen calendar days. Triage
may classify, request information, redirect, close, or accept an issue. There is
no guaranteed response, resolution, release, or backport window. Maintainers may
prioritize safety, data loss, release integrity, regressions, and broadly
reproducible failures over environment-specific assistance.

A contributor may submit a focused pull request while an issue awaits
triage. Merge and release decisions follow the documented governance
process.
[Contributing](CONTRIBUTING.md) · [Governance](GOVERNANCE.md)

## Support boundaries

The project can reasonably investigate behavior owned by this repository. It
cannot promise to:

- debug arbitrary operating-system, driver, DAW, plugin, device, or network
  configurations;
- obtain or redistribute proprietary plugins, presets, audio, or credentials;
- recover damaged files without a reproducible defect and available backup;
- provide individualized composition, production, or music-theory consulting;
- maintain private forks or prerelease snapshots indefinitely;
- guarantee real-time performance on untested hardware; or
- provide legal, medical, accessibility-certification, or security-audit
  services.

Maintainers may ask for a reproduction using built-in components or a minimal
fixture before investigating a third-party integration. Never upload an opaque
plugin-state blob or project archive unless you are authorized to share every
included asset.

## Emergency escalation

For suspected exploitation, exposed publication credentials, unsafe archive or
extension behavior, or another confidentiality or integrity risk, use the
private security route and mark the report `URGENT`. Immediately revoke or
rotate credentials for systems you control when authorized.

For threats, harassment, or immediate personal safety concerns, use the
confidential conduct route and appropriate local emergency resources. Neume
does not operate an emergency-response service.

For a release incident, preserve logs and checksums, stop further publication
when authorized, and follow the failure process in
[RELEASING.md](RELEASING.md). Do not replace an existing tagged artifact to
hide a partial or compromised publication.
