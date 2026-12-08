# Neume Governance

Neume is in prerelease development. This policy sets the process for
technical decisions, including breaking changes. Anyone can submit a
proposal for review under that process.

## Principles

Project decisions should:

- serve musicians and composers without treating one tradition as universal;
- preserve coherent abstractions and explicit dependency direction;
- prefer a clean breaking change over prerelease compatibility scaffolding;
- reuse existing abstractions when they satisfy the requirements;
- include tests, documentation, migration of repository-owned material, and
  deletion of superseded paths;
- separate evidence from aspiration; and
- record material reasoning where contributors can inspect it.

## Roles

### Contributor

Anyone who reports a problem, proposes a design, writes code or documentation,
reviews a change, tests an artifact, or participates constructively is a
contributor. Contributors may propose and discuss decisions. Contribution does
not by itself grant merge, moderation, security, or release authority.

### Reviewer

A reviewer is a contributor asked to assess a change in an area they
understand. Reviewers check scope, correctness, architecture, tests,
documentation, safety boundaries, and conflicts with concurrent work. A review
approval is technical evidence for a maintainer. It is not independent merge
or release authority unless the reviewer also has that role.

### Maintainer

A maintainer has repository authority to merge changes, moderate project
spaces, appoint reviewers, and make recorded project decisions. The repository
owner is the current maintainer and release authority. Additional maintainers
must be appointed through a documented governance decision that states their
scope and permissions.

Maintainers must protect confidential reports, disclose conflicts, preserve
decision records, and avoid claiming evidence that has not been produced.

An appointment, delegation, scope change, leave, or removal must have a dated
record naming the affected role, permissions, effective date, decision owner,
and any expiry or review date. Access to repository settings, publication
services, signing material, and confidential reports must match that record.
Changing a title in this document alone does not grant or revoke provider
access.

## Decision process

Routine corrections and well-scoped implementation work may be decided in a
pull request. A material decision requires a durable issue, pull request, or
repository document that records:

1. the problem and affected users;
2. constraints and relevant existing abstractions;
3. options considered, including meaningful objections;
4. dependency direction, ownership, and deletion or migration work;
5. safety, security, accessibility, and tradition-specific implications;
6. tests and acceptance evidence;
7. the decision, responsible maintainer, and date; and
8. unresolved risks and follow-up owners.

Material decisions include language semantics, public APIs, persistence,
security or conduct policy, crate ownership, release process, maintainer
appointments, and decisions that substantially constrain future architecture.

Seek consensus. The decision record should address material objections
and explain which option best meets the stated constraints. If consensus
is unavailable, a non-conflicted maintainer makes the decision and
records any dissent.

## Conflicts of interest

Participants must disclose a material personal, financial, employment, vendor,
or close-collaborator interest when it could affect a decision. A conflicted
maintainer may provide facts and technical analysis but should not be the sole
final decision maker. The repository owner should appoint a non-conflicted
reviewer or state publicly why independent review is not currently available.

Conduct and vulnerability reports follow their confidential policies and must
not be moved into a public governance record.

## Appeals

A contributor may appeal a material decision when there is significant new
evidence, a factual error, an undisclosed conflict, or a failure to follow this
process. The appeal should link the original record, identify the precise
problem, and propose a remedy. Repeating a preference without new evidence is
not an appeal.

A non-conflicted maintainer should decide the appeal and append the result to
the original record. When no independent maintainer exists, the repository
owner may appoint a named independent reviewer for advice, but final repository
authority remains with the owner. That limitation must be documented.

## Merge and release authority

Only a maintainer may merge to a protected project branch. Only the repository
owner or a maintainer explicitly delegated release authority may authorize and
push a release tag or approve publication credentials and environments.

A release delegation must be recorded before use. The record names the
delegate, exact authority, effective date, expiry or revocation condition, and
the maintainer who granted it. A delegation to prepare or review artifacts does
not imply authority to tag or publish them.

Release authority must verify the requirements in [RELEASING.md](RELEASING.md),
the private security status, version identity, checksums, and construction
evidence. A reviewer, automation result, or passing test does not independently
authorize publication. A failed or partially published release follows the
failure process in the release guide.

## Inactivity and succession

A maintainer who expects to be unavailable for thirty days should document a
temporary delegate and the delegate's scope when practical. A maintainer who
has not participated in project decisions for ninety days may be recorded as
inactive after a public attempt to contact them and a thirty-day response
period.

Inactive status removes no legal ownership automatically. Repository ownership,
package ownership, signing access, and publication credentials may be
transferred only by someone authorized by the relevant service. A succession
decision must name the new maintainer, permissions, credential-transfer plan,
effective date, and any unresolved access risk. Contributors must not infer
authority from silence or appoint themselves by editing this document.

If the sole maintainer is unexpectedly unavailable, contributors may continue
to prepare reviewable changes in forks but must not claim an official release
or project decision. Emergency security actions should use provider-level
credential revocation and the process in [SECURITY.md](SECURITY.md).

## Exercising the decision process

Before a release, maintainers use a synthetic proposal to exercise technical
review, conflict disclosure, recusal, decision recording, and appeal. The
release reviewer needs a dated record of how each step went and who will
address any gaps. Keep confidential details with the appropriate reporting
channel. [Release readiness](release/readiness/README.md)
