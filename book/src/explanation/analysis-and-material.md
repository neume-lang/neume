# Analysis is not material

`neume-structure` records an analysis as a typed, attributed assertion about
a diagram region. Several assertions can refer to the same region and be
edited independently of its sounding events.

## In plain terms

One passage might simultaneously be described as:

- a root-position sonority in one analytical frame;
- a set class in another;
- an arrival on a melodic pole;
- a high-density phase of a cycle; and
- the result of a particular generative process.

The accounts can disagree. Removing one leaves the diagram and its notes,
strokes, or other entities intact.

An `AnalysisOverlay` stores zero or more `Analysis` values for an
immutable subject diagram and region.

## Subject and assertion

The subject side consists of:

- a `MusicalDiagram`;
- a `MusicalRegion` selecting entities, relations, and support within it; and
- the shared `DiagramScope`.

The assertion side consists of:

- an `AnalysisFrameRef`;
- a package-defined `AnalysisKind`;
- a typed payload;
- method, package, source, and parameter provenance;
- optional exact confidence;
- authority; and
- status.

`Analysis::new` checks agreement between the context, region, and frame.
Identity includes the subject and full specification, so two analyses can
share a display label and still have distinct frames or provenance.

## Status is semantic

The current carrier distinguishes three statuses:

- **descriptive**: an interpretation of material that already exists;
- **prescriptive**: a proposal that may be selected for later realization;
- **generated**: an analysis produced by a process and retained with that
  provenance.

Status describes the purpose of the assertion. Confidence records the
strength of the assertion. A low-confidence observation is still
descriptive, and a feasible realization supplies one result for a
prescription.

`AnalysisAuthority` records who or what supplied the claim, such as an
author, an inference process, or a package-defined source.

## Zero, one, or many interpretations

An unlabelled region has a valid, empty `AnalysisOverlay`.

Adding an analysis validates its subject and stable identity. Queries by
kind or frame retrieve the matching entries. A package can compare or
reconcile them when it defines a relation between the analyses.

The removal test verifies that the operation returns the selected analysis
and preserves the subject diagram and region.

## From prescription to realization

A prescriptive analysis can be selected with
`AnalysisOverlay::select_for_realization`. The result is an
`AnalysisRealizationRequest`.

The method records the selection for a later realization pass.

An `AnalysisDerivationEdge` links the analysis to the pending realization
identity. The later request chooses a typed transform, policies, and seed
path and includes the structural provenance. Search and scheduling take
place after selection.

To realize a descriptive or generated interpretation, first create a
prescriptive assertion and select it explicitly.

## Independent identities for analyses

Suppose a sounding region is first labeled `C6`, then reanalyzed as `Am7/C`.
If that label were stored as the sounding structure's identity:

- reanalysis would rename or replace the material;
- two analysts could not disagree without duplicating events;
- history could not distinguish an interpretive edit from a musical edit; and
- realization provenance would confuse what sounded with what was asserted.

The overlay gives the region and each assertion their own identities. A
reviewer can see in history whether a change affected the interpretation
or the notes.

## Descriptive and prescriptive information can interact

A realization request may use:

- a prescriptive analysis as its selected abstract input;
- descriptive analyses as additional context or candidate evidence;
- hard constraints derived from authored requirements; and
- soft policies informed by one analytical frame.

The result carries a derivation back to the analyses and policies that
guided it. The source assertions remain independently queryable.

## Implementation boundary

The public APIs include the following operations and data.

- analysis frames, kinds, payloads, provenance, confidence, authority, and
  status;
- immutable overlays with zero-or-more analyses;
- queries by kind and frame;
- strict scope and subject validation;
- explicit selection of prescriptive analyses for realization;
- registered bounded realization search and provenance-complete
  materialization from selected requests;
- Panproto round trips for analysis carriers; and
- CLI and TUI views for regions, overlapping analyses, derivations, candidates,
  and realized structure.

Package-qualified DSL components can produce analyses and realization plans.
Generic construction and queries for arbitrary `AnalysisOverlay` values,
and package-specific compatibility or contradiction relations, are outside
the current DSL.

## Mathematical and cultural limits

The overlay checks type, scope, identity, and provenance. Testing an
analytical theory requires evidence about its claims on musical material.

Package documentation must give enough context to assess its model and
sources.

- whose terminology it uses;
- what repertory or practice bounds its claims;
- whether a value is descriptive, pedagogical, prescriptive, or generative;
- which disagreements it cannot represent; and
- what musical knowledge remains outside the model.

## See also

- [Theory-indexed diagrams and explicit context](./theory-indexed-diagrams.md)
- [Realization: feasibility, preference, and materialization](./realization-boundary.md)
- [Representing musical traditions without flattening them](./representing-traditions.md)
- [Verification scopes and claim boundaries](./verification-limits.md)
