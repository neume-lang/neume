# Transform classes and free typed terms

`neume-transform` uses free typed terms to record primitive operations and
how they compose. A registry supplies the package or host implementation
for each primitive. The term can be validated before any primitive runs.

## In plain terms

A transformation's source and target sorts identify the values it
accepts and produces.

One operation may always return exactly one value. Another may fail outside a
register. Another may return alternatives, require optimization, consume a
seed, depend on live input, or vary continuously. Treating all of them as the
same callback hides behavior that affects composition, diagnostics, and
reproducibility.

A `TransformTerm` therefore records:

- a source sort;
- a target sort;
- a conservative evaluation profile;
- context and capability requirements;
- optional category-arrow evidence; and
- a tree describing how the operation was assembled.

## Sorts are qualified

An atomic `TransformSortRef` contains:

- the package reference that owns the vocabulary;
- theory and model identities; and
- a package-local sort name.

The local name alone is insufficient. Two packages may both export a sort
named `Row` or `Phrase` without making those sorts equal.

`TransformSort` currently has three structural forms:

- an atomic qualified sort;
- an ordered tensor of sorts; and
- a focused sort containing both the focus and its preserved complement.

Sequential composition requires adjacent target and source sorts to match.
Parallel composition derives tensor sources and targets from its children.
Focused composition checks the inner sort and the complement declared by the
registered optic.

## Evaluation class requirements

`TransformClass` currently distinguishes:

| Class | Required interpretation |
| --- | --- |
| `TotalDeterministicPure` | one deterministic result for every admitted input |
| `Partial` | typed failure remains possible |
| `Relational` | several results may be admitted |
| `Optimizing` | a policy or objective is required |
| `Stochastic` | a stable seed binding is required |
| `Interactive` | evaluation requires external/live input |
| `Continuous` | the result varies over time or another parameter |

A `TransformProfile` is a non-empty set of these requirements. Composition
joins profiles conservatively. Once an effectful class appears, an outer pure
wrapper cannot launder it back into `TotalDeterministicPure`.

The runtime enforces the corresponding resources and cardinalities:

- total deterministic, stochastic, interactive, and continuous primitives
  return exactly one result;
- partial primitives return zero or one result;
- relational primitives return a deterministically ordered finite set;
- optimizing primitives return scored alternatives and require an explicit
  objective before the minimum is selected;
- stochastic primitives carry their `SeedPath` binding into evaluation;
- interactive primitives are rejected from offline-pure evaluation; and
- continuous primitives require an exact reduced evaluation index.

Every primitive also declares a finite result bound. The complete interpreter
has separate step and retained-result budgets, including tensor products and
iteration, so an open package cannot create unbounded work by accident.

## The free syntax

`TransformExpression` currently contains only generic constructors:

- identity;
- package-defined primitive;
- sequential composition;
- parallel composition;
- lawful focus around a subterm;
- structural substitution;
- explicit choice among alternatives; and
- finite iteration under a registered iteration algebra.

There is no constructor named after jazz, serialism, raga, maqam, gamelan, or
another tradition. Package semantics enter through qualified primitive names,
typed payloads, model identity, and registration evidence.

“Free” here has a precise and limited meaning: the syntax tree records formal
composition before an evaluator interprets primitives. It does not mean that
all terms are automatically lawful, executable, invertible, or culturally
meaningful.

## Construction performs structural checking

The smart constructors reject:

- an empty transform profile;
- a stochastic primitive without a seed binding;
- a non-stochastic primitive with a spurious stochastic binding;
- sequential endpoint mismatches;
- parallel signatures that disagree with their tensor children;
- focus signatures that lose or change the declared complement;
- a substitution that is not a pure endomorphism;
- an invalid explicit choice; and
- iteration whose signature or registered algebra is incompatible.

Sequential construction also normalizes nested sequences and identities.
Normalization reduces representation drift; it is not by itself evidence
that any registered evaluator preserves every musical meaning.

## Category arrows are optional and specific

A `TransformSignature` may attach a `CategoryArrowDeclaration`. That value
holds the stable key of a registry-ready model whose category laws have the
declared evidence.

Without that attachment, a transform is still a typed transform, but it is not
called a morphism. With it, the claim is only about the named category and
registered model. It does not imply:

- invertibility;
- stochastic or optimizing semantics;
- preservation by a realizer;
- a lens; or
- a culturally valid operation.

Composition checks that category-arrow declarations remain coherent. The law
evidence itself belongs to `neume-cat`'s registration and checker machinery,
not to the shape of the term.

## Focus is stronger than selection

A `FocusRegistration` names a focus, a registered model, and the complement
sort. It advertises:

- Get-Put;
- Put-Get;
- Put-Put; and
- complement preservation.

A focus needs a registered model for putting updates back and preserving
the complement. A selection callback provides only the selected value.

The bounded certificate is honest about its scope: it is evidence over the
supplied carrier, not a manufactured universal proof. Concrete region, layer,
analysis, role, and entity optics still belong to their structural/package
owners.

## Terms and traces are different

Evaluation returns one `EvaluatedTransform` for each admitted result.
Its ordered `TransformExecutionStep` path records primitive, focus,
substitution, and iteration work, plus the class profile, seed, score,
and package evidence.

A persisted `TransformTraceStep` is immutable identity evidence connecting
that work to realization. It links:

- the term;
- input and output entity identities;
- the exact source musical-context identity;
- the realization-request identity; and
- package-defined evidence.

The context is not inferred from the concrete result. It participates in the
trace identity and in the realization-result identity. Deserialization rejects
a trace whose context differs from the source diagram, even when every entity
and operation is otherwise unchanged. This matters because the same structural
term may mean something different under another tuning, temporal model,
ensemble, seed root, or theory model.

The realization result requires persisted traces for its concrete entities
and checks that they agree with the derivation and correspondence. Finalizing
a selected realization performs that validation; a runtime evaluation path
does not silently claim to be the final entity trace.

## Explanations are views of retained evidence

`explain_evaluation_output` explains one result directly after typed
evaluation. Its concise mode lists the executed primitive, focus,
substitution, and iteration operations. Expanded mode also shows evaluation
classes, exact optimization scores, seed paths, and package evidence fields.

Persisted results use `TransformTraceIndex`. The index maps each concrete
output entity to every trace step that produced it, rejects duplicate trace
identities, and reports an unknown entity explicitly. `explain_entity` then
returns either:

- a concise derivation summary and owning package; or
- an expanded account containing trace, request, and context identities,
  source and target entities, the typed signature, effect profile, context
  requirements, complete term structure, and evidence-field names.

The explanation is deliberately derived from immutable trace carriers rather
than recomputing a likely story. Two outputs that happen to render alike remain
distinguishable when their operations, packages, contexts, or evidence differ.
The command-line `inspect` presentation is a consumer of this API; it does not
own a second explanation model.

## Transform terms and effect handling

`neume-effect::Term<R>` represents sequential effect requests and
continuations. `neume-transform::TransformTerm` represents typed musical
transformation syntax. They solve different problems.

`TransformRegistry::evaluate` is the direct interpreter. When evaluation is
part of a larger effect program, `typed_transform_effect_term` serializes the
typed request into the existing `EffectFamily::Transform` request and
`TransformEffectHandler` resolves it through the same registry. Handler chains
therefore do not introduce a second transform dispatch.

A pure caller can use the direct interpreter; it need not route through an
effect handler merely because one exists. The transform profile still
determines which execution resources are required.

The effect term's monad laws are tested observationally over bounded generated
programs. Those tests do not prove laws for `TransformTerm`; the two carriers
must not borrow one another's evidence.

## Generic families do not impose a universal carrier

`GenericTransformFamily` gives stable typed-registry keys to:

- transpose;
- invert;
- restrict;
- repeat;
- map;
- overlay;
- temporal shift; and
- hierarchical substitution.

These are family names, not universal implementations. A package opts in with
an exact source/target signature, evaluation class, context requirements,
finite bound, and evaluator. For example, transpose can be a total group
action in one model and a partial bounded-instrument operation in another.

`neume-pattern-transform` demonstrates the adapter boundary. Its typed
registry reuses the established implementations for transpose, repeat, delay,
and channel mapping. It registers them respectively as generic transpose,
repeat, temporal shift, and an explicitly named `midi-channel` pointwise map.
It does not copy their algorithms or present MIDI channel mapping as a
universal musical operation.

## Implemented boundary

Implemented now:

- qualified atomic, tensor, and focused sorts;
- signatures, profiles, context requirements, and optional category evidence;
- generic transform expressions and validation;
- canonical identities and Serde reconstruction;
- explicit stochastic seed bindings;
- a bounded typed runtime for sequential, parallel, choice, focus,
  substitution, and iteration evaluation;
- separate class-specific resource and cardinality enforcement;
- deterministic relation and optimizing-result selection;
- direct and free-effect-handler execution through one registry;
- stable generic-family declarations;
- adapters reusing suitable existing pattern operations;
- context-bound, tamper-evident trace and realization carriers;
- concise and expanded explanations for evaluated and persisted results;
- entity-to-trace indexing with explicit lookup diagnostics;
- command-line abstract, analysis, candidate, selected-path, cost,
  provenance, and entity-level explanation views;
- strict Panproto schemas and round-trip codecs for transform declarations,
  expressions, terms, and traces; and
- structural diffs through realization requests.

Integrated:

- lawful generic graph and tradition-specific structural optics with explicit
  complements;
- carrier-specific evaluators for the generic transform-family keys;
- package primitive registration across the shipped package slices;
- scheduler consumption through typed registries and structural realization
  boundaries; and
- end-to-end term evaluation into provenance-bearing materialization plans.

## See also

- [Effect terms and handlers](./effect-monad.md)
- [Correspondence and changing cardinality](./correspondences-and-cardinality.md)
- [Realization: feasibility, preference, and materialization](./realization-boundary.md)
- [Verification scopes and claim boundaries](./verification-limits.md)
