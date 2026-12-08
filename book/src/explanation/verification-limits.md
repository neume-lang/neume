# Verification scopes and claim boundaries

State the claim, the values it applies to, and the evidence. A Panproto
model check, a constructor check, and an exhaustive finite test support
claims of different scope.

## In plain terms

A green test can mean:

- one example worked;
- many generated examples worked;
- every value in a finite carrier was checked;
- a data structure rejected malformed input; or
- a formal model satisfied equations over the supplied interpretation.

Structural validation can check whether a relation names existing
entities. Judging the package's musical claim requires evidence about
the material and practice it models.

Name the carrier, observations, and witnesses in the report.

## Four claim classes

| Claim class | Example | Appropriate evidence |
| --- | --- | --- |
| Structural implementation | A relation endpoint names an entity in its diagram | Constructor validation, negative tests, strict decode |
| Behavioral implementation | Handler chaining preserves observable left-biased fallback | Deterministic observations plus generated tests |
| Mathematical | Correspondence composition has identities and is associative | Named category, complete or explicitly bounded carriers, law witnesses |
| Cultural or interpretive | A package's bounded phrase model is useful for a stated pedagogical setting | Sources, domain review, explicit scope, musical examples, community accountability |

Integration tests follow a score through its public entry point to the
result. For example, compile from `.neu` and verify that the runtime
consumes the scheduled events.

## Invariants enforced by types

Rust types currently ensure many important facts:

- typed IDs cannot be accidentally interchanged;
- a transform signature has explicit source and target sorts;
- a realization policy keeps hard and soft terms in separate fields;
- a result contains correspondence and provenance carriers; and
- bridge functions have named source and target Rust types.

Types alone do not establish:

- associativity of a custom composition;
- totality of a package primitive;
- correctness of a notation parser;
- optimality of a realization;
- completeness of candidate generation; or
- cultural adequacy.

A smart constructor enforces the invariants it checks when it admits a
value.

## Complete finite checking

Some models have small, complete carriers. A checker can enumerate all
relevant values and operation tuples. When:

1. the carrier is complete;
2. equality is exact for the claimed observation;
3. every required operation is total on that carrier; and
4. the checker enumerates every law assignment,

an empty violation report establishes the stated equations for that finite
model.

Examples in the workspace include finite cyclic groups and bounded
correspondence categories used in tests.

A tuning or analysis needs its own musical evidence even when the model's
group laws hold.

## Bounded and sampled checking

Many useful carriers are too large, infinite, stateful, continuous, or
externally supplied to enumerate.

The law-test harness distinguishes complete, bounded, sampled, and infinite
scopes. Empty or vacuous scopes are rejected rather than reported as success.
Violations retain:

- a stable law name;
- the witness assignment;
- carrier indices where relevant; and
- scope metadata.

A passing report records that the checker found no violation within the
declared scope. Use that scope in documentation and registration
diagnostics.

## Property testing

Property tests generate many inputs and shrink failures. They are especially
valuable for:

- canonicalization;
- round trips;
- algebraic identities over large practical domains;
- deterministic seed behavior; and
- observational equivalence.

State the generator and observation when reporting a property test. An
infinite carrier remains sampled.

For example, the effect term's left identity, right identity, and
associativity are compared through a deterministic scripted handler over
bounded generated multi-effect programs. The observation includes the ordered
effect/response trace and final result, with failure distinct from unhandled.
That is meaningful behavioral evidence for the tested fragment. It is not a
proof about arbitrary external handlers, nontermination, concurrency, or
undocumented observations.

## Negative controls

A checker tested only against valid models may be:

- vacuous;
- wired to the wrong operation;
- ignoring a carrier dimension;
- swallowing violations; or
- reporting success when setup failed.

The generalized algebra tests include deliberately broken categories,
projections, lifts, preservation systems, and correspondence models. Tests
assert the exact named law and witness that must fail.

Negative controls verify that a specific defect produces a violation.
Report it alongside the scope of the passing tests.

### The TemporalMedia boundary

The colored-operad checker now validates color closure, identity profiles,
composition domains and profiles, identities, and positional associativity
over supplied carriers. The existing ensemble operad passes its declared
bounded checks.

`TemporalMedia` is deliberately different. It retains an explicit
arity-checked substitution operation, but its normalization of mixed
sequential and parallel trees violates positional operad associativity. A
deliberately claimed adapter fails the checker with an associativity witness,
and `TemporalMedia` therefore does not implement `Operad`.

Its valid mathematical claims are checked separately: sequential
associativity, parallel associativity, and parallel commutativity for the
temporal-media algebra over the declared carrier. An available substitution
function is not enough to call a type an operad.

### Default-mediated merge equations

`DefaultMediatedMerge` states three equations: the default yields on the left,
the default yields on the right, and merging a value with itself is
idempotent. It does not present categories, a cocone, or a universal mediating
arrow, so it is not a categorical pushout.

Particular fixed-shape genre carriers may have additional checked monoid laws.
Those results must name their carrier and conflict policy. They do not turn
arbitrary recursive JSON merge into a colimit.

## Evidence attached to registrations

A stable registry key can point to a model declaration and law report. It makes
evidence discoverable and prevents a term from carrying an uncheckable prose
claim.

It does not make the claim true by being present. A consumer must:

- resolve the key;
- confirm the expected theory and model revision;
- inspect that the required laws were actually checked;
- reject failed or incomplete registration; and
- retain the report's scope.

`CategoryArrowDeclaration`, `FocusRegistration`, and
`IterationDeclaration` store such keys or declared contracts. The transform
carrier validates their structural use. The host still has to resolve them
before execution.

## Round-trip evidence

`neume-panproto` currently round-trips identities, contexts, diagrams, regions,
analyses, typed transform declarations and traces, and realization policies,
rejections, requests, correspondences, derivations, traces, assignments, and
results. Strict decoding recomputes identity and rejects malformed schemas,
unknown variants, scope mismatch, and tampering according to each codec's
declared policy.

That establishes fidelity for covered carriers. It does not establish:

- that every possible future semantic carrier already has a bridge;
- that a lossy external view is a lawful lens;
- that two different valid values have different human meanings;
- that protocol round trip proves a mathematical model law.

Coverage is machine-readable through `structural_coverage_inventory`.
The current transform and realization families contain no
`NotYetBridged` entries. Package and registry projections are also bridged.
The complete elaborated DSL program and event-bearing materialization plan use
purpose-specific strict Panproto schemas and native codecs in `neume-dsl` and
`neume-realize`. They remain outside the generalized structural harness, so
their local round-trip and tamper tests are the relevant evidence.

## Optimization claims

A `RealizationResult` can validate that its cost, traces, derivation, and
correspondence are internally coherent. Without:

- a declared candidate space;
- complete or explicitly bounded enumeration;
- evaluated hard constraints;
- a specified ordering policy;
- deterministic tie-breaking; and
- evidence that the selected candidate is minimal,

the result alone cannot claim global optimality.

`RealizationEngine::realize` supplies the missing search evidence for its
declared finite problem. Registered generators have enforced finite bounds;
hard constraints remove infeasible candidates before scoring; soft costs use
exact rational quantities; dynamic programming compares every reachable path;
and deterministic tie-breaking is retained in `RealizationSearchResult`.
Tests compare the selected path with exhaustive brute force on small
fixtures.

The resulting claim is deliberately scoped: the selected path is minimal in
the finite candidate graph supplied by those generators and evaluators. It
does not establish that candidate generation covered every musically possible
realization, nor does a finalized single-position `RealizationResult` carry
the whole path-optimality argument by itself.

## Cultural claims need different accountability

Mathematical laws can check internal consistency of a bounded model. They
cannot establish that the model:

- represents a whole tradition;
- uses community terminology appropriately;
- captures embodied performance knowledge;
- is authoritative;
- is pedagogically safe; or
- should be generalized beyond its sources.

A responsible package therefore states its sources, authorship, purpose,
repertory, exclusions, tunings or ensemble assumptions, and unresolved
disagreements. It uses examples as examples, not as proof of universality.

For a pedagogical model of Yaman, for instance, passing direction and identity
checks would show consistency with the encoded rules. It would not certify a
complete raga practice or lineage.

## A documentation template for claims

When documenting a new law or invariant, answer:

1. **Claim:** What exact proposition is being made?
2. **Carrier:** Which values and operations does it quantify over?
3. **Observation:** What counts as equality?
4. **Scope:** Complete finite, bounded, sampled, generated, or external?
5. **Evidence:** Which checker or test and which negative control?
6. **Failure:** What named witness is reported?
7. **Non-claims:** What does this evidence not establish?
8. **Integration:** Is the implementation wired into the source-to-runtime
   path?
9. **Cultural scope:** If the abstraction names a practice, whose model is it
   and for what purpose?

This template keeps precision without underselling useful engineering
evidence.

## See also

- [Theory-indexed diagrams and explicit context](./theory-indexed-diagrams.md)
- [Transform classes and free typed terms](./typed-transform-terms.md)
- [Realization: feasibility, preference, and materialization](./realization-boundary.md)
- [Why Panproto?](./why-panproto.md)
- [Representing musical traditions without flattening them](./representing-traditions.md)
