# Semantic glossary

These terms describe the shared architecture. Packages can define
more specific objects, such as a tonal chord with membership, spelling,
and voicing. A region selects a part of a diagram using its declared
domain, such as a time interval.
[Musical structure and realization](generalized-musical-architecture.md)

## Theory, model, and context

A *theory* is a versioned presentation of sorts, typed operations, and
any equations or other laws that constrain them. A theory of cyclic
pitch classes can give transposition a signature and state how
successive transpositions compose.

A *model* interprets a theory by giving its sorts carriers and its
operations implementations. A model declares the domain and coverage
of its law evidence. Several models can interpret one theory with
different carriers or domains of application.

A *context* records the choices needed to use a model in a particular
musical situation. It can resolve tuning, tempo and cycle, ensemble
capabilities, analytical frame, or a seed path. You can use two
different contexts with the same diagram.

## Diagram, entity, relation, region, and analysis

A *diagram* is a finite arrangement of typed entities and relations
with stable identities, interpreted under a theory, model, and context.
It can organize abstract material, concrete material, or both when the
layers are identified.

An *entity* is an identified element of the diagram. Equal values can
belong to two different entities. For instance, two parts can sound the
same pitch and still have separate identities in a correspondence.

A *relation* describes admissible tuples over entities or values.
It has a stated arity and may be many-to-many. A relation can represent
hierarchy, overlap, or constraint incidence.

A *region* selects support in a diagram. The support can be an interval,
a phase range, a subtree, or a discontinuous selection. An *analysis*
makes a typed, provenance-bearing assertion about such support.
Analyses can coexist and disagree while their shared subject keeps its
identity.

## Transform, morphism, and action

A *transform* derives musical data from typed musical inputs. Its
signature records the source, target, and requirements. Neume
distinguishes transform classes such as deterministic, partial,
relational, and stochastic.

A *morphism* has source and target objects in a named category. The category
supplies identities and associative composition. An algebraic *action* has
an acting monoid or group, a carrier it acts on, and laws for identity and
composition. Report the claim supported by the chosen carrier and checker.
[Mathematical contracts](categorical-claims-audit.md)

## Correspondence, realization, derivation, and solver

A *correspondence* tracks matches between entities across structures
or stages. It can record one-to-one continuations, splits, merges,
entries, and exits.

A *realization* selects or constructs concrete material from abstract
structure under a stated target, context, constraints, and policy.
It can return the correspondence, derived material, and the evidence
for the choices that produced it.

A *derivation* records how an output was obtained from identified
inputs. It can relate a concrete note to a transform path, an abstract
entity, and a realization decision. A *solver* searches a declared
candidate space under hard constraints. A supplied policy can rank the
feasible results. [Realization boundary](../../book/src/explanation/realization-boundary.md)

## Package

A *package* contributes versioned domain objects and implementations
through a checked registry contract. It can supply theories, models,
constructors, notation, transforms, analyses, policies, realizers,
diagnostics, and views. A package declares the scope of the practice
it models and the evidence for that scope. [Representing musical traditions](../../book/src/explanation/representing-traditions.md)

## View, lens, and migration

A *view* presents semantic structure for a stated purpose, such as
inspection, notation, or editing. An editable view describes how it
validates edits and handles information outside the presented domain.

A *lens* supplies an operation that reads a focus and an operation that
puts a changed focus back. Its declared domain and test carrier matter.
GetPut tests putting back the view you just obtained. PutGet tests
reading the edit back. PutPut tests which edit survives two updates.
An explicit *complement* can retain information outside the focus.
[Optics and round-trip evidence](../../book/src/explanation/semantics/06-transforms-and-optics.md)

A *migration* takes data from a named schema version to another named
version. It declares its preconditions, defaults, and losses, including
effects on identities and other references.

## Chord and scale

A *chord* is defined by a theory of chordal structure and may have
properties such as spelling, voicing, inversion, root, or function.
A *scale* is a pitch resource defined within a package. A package can
specify its order, period, degree relationships, and how its scale relates
to a tuning or a directional melodic frame. Shared carriers use terms
that describe the actual relationship, such as simultaneous support
or pitch collection.
