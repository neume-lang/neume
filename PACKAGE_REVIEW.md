# Package and Cultural Model Review

The review of a Neume package records the scope of its software model,
the evidence behind it, and who is responsible for correcting or removing
it. The review applies to the bounded model recorded in the contract.
Assess claims about scholarly, practitioner, community, or cultural
authority in their own context.

This policy applies to every package selected by a repository-owned bundled
application assembly. Downstream package authors are encouraged to use the
same record and process. A downstream registry may adopt stricter review
requirements.

## One metadata owner

The `provenance` and `modeling_limits` fields of
`neume-package::PackageContract` record authorship, attribution, sources,
and the limits of the model. `PackageReview` adds the fields below for
review and maintenance.

- a positive statement of model scope;
- package-local terminology notes;
- documented consultation notes or an explicit statement that no
  consultation is represented;
- the implementation and bundled-data license;
- executable fixtures;
- maintainer responsibility; and
- an evidence-backed correction and removal process.

Do not create a second package manifest, a cultural authority registry, or a
central list of traditions. The standard application assembly remains the
owner of its concrete package selection. `RegistrySnapshot::review_records`
projects that actual immutable selection in canonical package identity order
and fails if any installed package lacks a complete review.

## Required review record

A package proposed for bundled use must provide all of the following in its
`PackageContract`.

### Scope

State the finite software model positively and precisely. Name the carriers,
operations, analyses, policies, and realization boundary that are actually
implemented. Do not use a tradition, genre, region, people, or community name
as evidence that the implementation is complete.

The existing `modeling_limits` collection must identify material exclusions.
It should cover omitted practices, output approximations, finite search or
corpus boundaries, and distinctions that the implementation cannot preserve.
Passing a law or fixture proves only the named software property.

### Provenance and attribution

Name the package authors or maintainers and cite the sources that support each
material model decision. Prefer stable primary or scholarly sources when they
exist. Give a locator when one can be shared lawfully. Attribution must state
whose work or practice informed the model and must qualify the package's
relationship to that work.

A citation is not permission to claim cultural authority. A package must not
imply endorsement, consultation, or community consensus that did not occur.

### Consultation

Record consultation only when the participants, scope, and relevant outcome
can be stated accurately and shared with permission. Otherwise use
`Consultation::NotRecorded` and explain which cited evidence and limitations
bound the review. `NotRecorded` is an explicit gap. It does not mean that
consultation was unnecessary.

Consultation may be appropriate when a package names a living tradition,
community, culturally specific practice, or contested terminology. Reviewers
should consider who is affected by the representation, who is credited, and
whether the proposed abstraction erases a distinction the cited sources treat
as material. Do not guess identities, affiliations, views, or consent.

### Terminology

Record every term whose package-local meaning could be mistaken for a broader
historical, analytical, practitioner, or cultural claim. Define how the term
is used in code and name the boundary. Prefer neutral structural names in the
generic kernel. Keep tradition-specific ergonomics inside the package that
owns and documents them.

### License and fixtures

Name the license that governs the implementation and bundled data. Confirm
that cited publications are references, not copied datasets, unless the
repository has explicit permission to redistribute the data.

List executable fixtures that witness the claimed scope and boundaries. At a
minimum, fixtures should cover successful construction, rejection outside the
declared scope, retained provenance, and any lossy realization or interchange
path. Documentation examples count only when the repository executes them in
tests.

### Maintainer responsibility

Name a person or repository role accountable for all of the following:

1. keeping scope, terminology, sources, attribution, limits, and fixtures in
   agreement;
2. reviewing evidence-backed corrections;
3. identifying affected documentation and examples;
4. preventing unsupported authority or completeness claims; and
5. removing the package from the bundled assembly when responsible
   maintenance cannot continue.

A package must not remain bundled solely because its code still compiles.

## Contributor workflow

For a new package or a material model change:

1. Write or update the `PackageContract` before changing application
   selection.
2. Add or revise provenance, attribution, sources, and modeling limits in that
   contract.
3. Add a `PackageReview` with scope, terminology, consultation status,
   license, fixtures, maintainer responsibility, and correction policy.
4. Add executable witnesses for positive behavior and scope rejection.
5. Call `PackageContract::review_record` in package-local tests.
6. Exercise the repository's existing bundled application assembly. Its
   registry registration validates every declared record, and its immutable
   snapshot provides the exhaustive review projection.
7. In the pull request, identify each changed claim, source, term, limitation,
   fixture, and documentation page. State whether consultation is represented.
8. Obtain review under the roles and decision process in
   [GOVERNANCE.md](GOVERNANCE.md).

Do not add an allowlist that maps package identities to review status. The
review travels with the exact package version in the existing contract.

## Review questions

Reviewers should answer each question with evidence from the contract, source,
fixtures, and documentation.

- Does the scope describe only implemented behavior?
- Do cited sources support the material modeling decisions?
- Is attribution accurate and narrower than any claim of endorsement?
- Is consultation documented honestly, including when it is absent?
- Are package-local or culturally specific terms qualified?
- Do modeling limits name important omissions and output losses?
- Is every listed fixture executable and relevant to the reviewed claim?
- Does the declared license cover repository-owned implementation and bundled
  data?
- Is one maintainer or role accountable for correction and removal?
- Would a user reasonably mistake the package for a complete authority? If so,
  narrow the model or its presentation before bundling.

## Correction and removal

Use the route recorded in the package review. For the repository-owned bundled
set, [SUPPORT.md](SUPPORT.md#where-to-ask) directs non-confidential defects,
documentation errors, and focused proposals to a GitHub issue. Conduct and
security reports still use their private policy routes.

A correction record should include:

1. the exact package identity and version;
2. the disputed claim, term, attribution, source, behavior, or omission;
3. evidence and the smallest reproducible fixture when relevant;
4. affected code, documentation, examples, and downstream projections;
5. the responsible maintainer and decision; and
6. the correction deadline or removal decision.

Apply accepted corrections to the contract, implementation, fixtures, and
documentation together. Neume is fully prerelease, so make a clean breaking
change when the model or language must change. Do not preserve a misleading
name, schema, behavior, or package selection for compatibility.

Remove a package from the bundled assembly when material harm, unsupported
claims, inadequate attribution, failed evidence, or lost maintenance makes a
timely correction insufficient. Removal does not erase the decision record.
It prevents the repository from continuing to present the package as reviewed
and maintained. Reintroduction requires a new complete review against the
current contract and fixtures.

## Verification

The generic laws live in `neume-package` tests:

- incomplete declared reviews fail before registry mutation;
- missing records cannot disappear from an exhaustive snapshot projection;
- provenance and modeling limits come from `PackageContract` rather than a
  second schema;
- record ordering is deterministic; and
- duplicate or blank review evidence is rejected.

The standard assembly test builds the selected package set and validates
each package's review record. When adding or removing a package, update
the selection in its owner.
