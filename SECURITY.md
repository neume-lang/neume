# Neume Security Policy

Report suspected vulnerabilities through the private route below. Include the
version or commit so we can identify the affected code.

## Supported versions

| Version or branch | Security status |
| --- | --- |
| Latest tagged prerelease | Reproduce against this tag or current `main` |
| Older prereleases and development snapshots | Fixes generally target current `main` |
| Local forks and modified builds | Reproduce on an unmodified checkout if you can |

Fixes normally go to the active development branch. You may need to move to
a newer commit or prerelease to get a fix. [Upgrade a prerelease](book/src/how-to/upgrade-prerelease.md)

## Report a vulnerability privately

Use a private
[GitHub Security Advisory](https://github.com/neume-lang/neume/security/advisories/new)
for suspected vulnerabilities. Include:

- affected commit, component, feature, and platform;
- a concise impact statement and realistic threat model;
- minimal reproduction steps or a private proof of concept;
- relevant logs with credentials and personal data removed;
- known prerequisites, mitigations, or evidence of exploitation; and
- a safe way to coordinate follow-up.

If the private advisory route is unavailable, email
[aaronstevenwhite@gmail.com](mailto:aaronstevenwhite@gmail.com) with
`[NEUME SECURITY]` in the subject. Do not include an active exploit, secret, or
sensitive user data in a public issue. Ordinary bugs without a confidentiality
or integrity impact should follow [SUPPORT.md](SUPPORT.md).

The private routes are checked on a best-effort basis.

| Stage | Target |
| --- | --- |
| Receipt acknowledgement | Three calendar days |
| Initial severity and scope assessment | Seven calendar days |
| Status update while unresolved | Every fourteen calendar days |
| Coordinated disclosure decision | After impact and mitigation are understood |

These are targets, not service-level guarantees. A report affecting actively
exposed credentials, release signing, package publication, or known
exploitation should be marked `URGENT` in the private title. Revoke or rotate
credentials through the affected provider immediately when authorized to do
so. Do not wait for a repository response before taking action needed to
protect a system you control.

## What the project treats as security-sensitive

Examples include:

- arbitrary code execution through source, project, extension, plugin, archive,
  or imported-file handling;
- path traversal, unsafe extraction, or unintended file access;
- memory unsafety or undefined behavior at audio, FFI, plugin, or parser
  boundaries;
- bypass of extension capabilities, fuel limits, plugin isolation, or trust
  decisions;
- malicious dependency, release, checksum, or publication behavior;
- disclosure of secrets or private project data;
- denial of service from untrusted input that crosses an intended resource
  bound; and
- misleading security or provenance evidence that could cause unsafe trust.

For a crash in an unrestricted local development build, explain how
it crosses a trust boundary or affects a protected resource.

## Handling process

The assigned maintainer should:

1. preserve the original report and restrict access;
2. identify a non-conflicted owner for triage and communication;
3. reproduce safely using the minimum necessary data;
4. assess affected commits, artifacts, credentials, and downstream users;
5. choose containment, remediation, tests, and disclosure timing;
6. request a review of the fix without exposing exploit details unnecessarily;
7. publish an advisory when disclosure is appropriate; and
8. record lessons and process corrections without retaining unnecessary
   sensitive data.

Neume has no bug bounty program and cannot promise payment, credit, or a
particular disclosure date. Credit will be discussed with the reporter and
will not be published without consent.

## Coordinated disclosure

The project asks reporters to keep exploit details private while a confirmed
issue is being assessed and corrected. In return, maintainers should provide
useful status updates, avoid unnecessary delay, and explain any requested
embargo. A disclosure should state affected revisions, impact, prerequisites,
mitigation, fixed revisions, and verification evidence.

If maintainers and a reporter cannot agree on timing, each side should state
its safety concerns clearly. This policy does not prohibit a reporter from
following applicable law or a recognized coordinated-disclosure process.

## Exercising the reporting process

Maintainers rehearse the private reporting route with a synthetic
report. The dated release evidence records response times, severity
assessment, urgent credential escalation, remaining gaps, and their
owners. Keep details in the private channel and commit only the
publishable evidence.
[Release readiness](release/readiness/README.md)
