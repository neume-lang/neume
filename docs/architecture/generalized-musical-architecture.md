# Musical structure and realization

A voice playing `^3` selects the third degree of its melodic frame. A
new tuning can change the sounding pitch while preserving that degree
sequence. The compiler retains the structural description for inspection,
editing, and realization.
[Yaman in teental score](../../examples/book/hindustani/04-yaman-in-teental.neu) ·
[Theory-indexed structure](../../book/src/explanation/generalized-musical-structure.md)

## The values at each boundary

1. A *theory* declares sorts and operations. A *model* gives them an
   interpretation. A *context* records the tuning, time frame, target
   capabilities, and other choices under which an operation runs.
2. A *diagram* gives entities and their typed relations stable identities.
   A *region* denotes selected support, for instance a part of a cycle
   or a subtree. An *analysis* attaches an interpretation to a diagram or
   region. Competing analyses can coexist on the same support.
3. A typed *transform* derives new structure. Its signature records the
   source, target, and requirements. For instance, a stochastic transform
   uses a seed path, and a structural optic retains the complement needed
   to put an edit back.
4. A *realization* selects concrete material for a particular target.
   A package supplies the candidates, hard constraints, and preferences
   appropriate to its musical model. The generic realizer can search
   across several positions, retain the selected path, and report
   infeasibility or bounded completion.
5. A *materialization plan* carries events or signals into scheduling along
   with their identities and derivation. A correspondence can connect an
   abstract entity to several concrete entities, as when a voicing
   doubles a part. Retaining that relation lets inspection, playback,
   and export refer to the same choice.

The shared carriers admit tonal sonorities, ordered pitch-class rows,
ratio and spectral models, directional melodic structures, and cyclic
ensemble relationships. Packages give those domains their own
vocabulary and supply the implementations behind it. The compiler uses
an immutable registry snapshot, so resolution and evidence refer to the
same package revisions throughout compilation. [Semantic glossary](generalized-musical-glossary.md) ·
[Representing musical traditions](../../book/src/explanation/representing-traditions.md) ·
[Realization boundary](../../book/src/explanation/realization-boundary.md)

## Laws and scope of evidence

A transform registered as an arrow declares the category in which it
composes. Projection from concrete to abstract structure has its own
functor checker. The realization lift checkers distinguish existence,
a chosen lift, and a cocartesian witness. Each level makes a separate
claim about a supplied carrier.

A law can depend on which inputs are admissible. For instance,
`TimelineMeter` combines piecewise-constant meter and tempo
segments by disjoint union. Overlapping ranges are rejected by the
carrier. Sequence and parallel pattern composition have their own
monoid laws, and interchange depends on the spans of the patterns
or the supplied padding. An operation
can preserve sequence under a particular realization without thereby
certifying every other operation on the model. See the
[mathematical contracts](categorical-claims-audit.md) and the
[timeline carrier](../../crates/neume-core/src/timeline.rs).

## Persistence and execution

Neume uses native Rust values in its compiler and a versioned Panproto
projection for structural interchange. The program and materialization
codecs retain the package-resolved structure, exact events or controls,
and provenance. Source denotation also provides a graph for inspection
and history. Layout, display labels, and source positions supply useful
metadata while stable semantic IDs track the entities.

Parsing, projection, and candidate search run on the control side.
The engine consumes prepared events and plans at bounded runtime
interfaces. This lets a compiler or integration work with the richer
structural values while a renderer works with the admitted portion of
the frame timeline. [Panproto in Neume](../../book/src/explanation/why-panproto.md) ·
[Scheduling and real-time safety](../../book/src/explanation/scheduling-and-rt-safety.md) ·
[Crate boundaries](generalized-musical-crate-boundaries.md)

## Checking a structural change

If you're changing a modal phrase, you can check the named frame and
tuning, the direction of its degree contour, and the return to the
tonic. Use an independent law check when the change alters an algebraic
claim, and the end-to-end fixture when it alters how the score reaches
playback, export, or inspection.
[Behavior baselines](generalized-musical-behavior-baselines.md) ·
[Cross-theory acceptance fixture](../../crates/neume-cli/tests/fixtures/cross_theory_acceptance.json)
