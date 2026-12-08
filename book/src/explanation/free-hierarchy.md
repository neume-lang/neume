# Free hierarchy and reductions

A `FreeHierarchy<E>` value is either a leaf carrying an event or a node
carrying a label and an ordered list of children. It is the initial
algebra of $F(X) = E + (\mathsf{Label} \times [X])$. The hierarchy crate
uses it for GTTM time-span trees, Schenkerian prolongation graphs, and
Narmour implication-realisation forests.
[Hierarchy crate](https://github.com/neume-lang/neume/tree/main/crates/neume-hierarchy)

## In plain terms

Music has structure at many scales. A phrase contains beats; a section contains phrases; a movement contains sections. The free hierarchy type lets you express this nesting once and use it everywhere: reductions that collapse a deep structure into its top-level skeleton are *catamorphisms* (folds) over the same type.

## The free hierarchy type

```rust
pub enum FreeHierarchy<E> {
    Leaf(E),
    Node {
        label: String,
        children: Vec<FreeHierarchy<E>>,
    },
}
```

That is the whole definition (modulo the lifetime / type-class plumbing). The recursion is direct; a `FreeHierarchy<E>` is either an event or a labelled list of `FreeHierarchy<E>` children.

The categorical name: this is the *initial algebra* of the functor $F(X) = E + (\mathsf{Label} \times [X])$ on the category of types. Initial-algebra recursion gives us *catamorphism* (fold) and *anamorphism* (unfold) for free.

## Building a hierarchy

The schedule pass does not produce a `FreeHierarchy`; it produces a flat `Pattern<MidiEvent>` per voice. The hierarchy lives at the analysis layer: given a flat pattern, an *analytical reduction* builds a hierarchy by grouping events into named structural units.

Five reductions ship in [`crates/neume-hierarchy/src/analytical.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-hierarchy/src/analytical.rs):

| Reduction | Source | What it groups by |
| --- | --- | --- |
| `nested_cyclic(pattern, cycle_lengths)` | rominimal / loop-based | Nested cycles (every 4 bars, every 16 bars, every 32 bars). |
| `gttm_time_span(pattern, meter)` | @lerdahl1983generative | Metrically-weighted head selection. The result is a GTTM time-span tree. |
| `gttm_prolongational(pattern, meter)` | @lerdahl1983generative | An objective stand-in for Lerdahl's prolongational graph (the original is judgement-based). |
| `schenker(pattern, key)` | @schenker1979free | Iterative passing-tone elimination producing the Schenkerian background-line skeleton. |
| `narmour(pattern)` | @narmour1990analysis | Implication-realisation classification: every event triple labelled per Narmour's eight categories. |

Each reduction produces a `FreeHierarchy<MidiEvent>` whose leaves are the original events and whose nodes are the analytic categories.

## Catamorphisms

A *catamorphism* is the unique homomorphism out of the initial algebra: given a function on each constructor, it folds the whole structure:

```rust,ignore
pub fn fold<F, A>(h: &FreeHierarchy<E>, leaf: impl Fn(&E) -> A, node: impl Fn(&str, &[A]) -> A) -> A;
```

Reductions of reductions are catamorphisms: the "what is the harmonic skeleton of this prolongation tree?" question is a fold that maps each Schenkerian leaf to its scale degree and each node to a concatenated scale-degree string.

The categorical claim is that catamorphisms compose: `fold(g) ∘ fold(f) = fold(g ∘ f)` for compatible algebra structures. The implementation enforces this on the bundled reductions; future reductions added to the registry follow the same discipline.

## Narmour implication-realisation

The Narmour walker is the most fine-grained reduction. It classifies every event triple in the pattern into one of eight implication-realisation categories:

| Category | What it means |
| --- | --- |
| `Process` | Small interval → small interval, same direction. |
| `IntervallicProcess` | Same interval magnitude, possibly different direction. |
| `Duplication` | Same interval, same direction (i.e. repetition). |
| `IntervallicDuplication` | Same interval magnitude, different sign. |
| `Reversal` | Large interval, large interval, different direction. |
| `IntervallicReversal` | Large interval, large interval, same direction. |
| `RegistralProcess` | Small register change. |
| `RegistralReversal` | Large register change. |

The classifier at [`crates/neume-hierarchy/src/analytical.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-hierarchy/src/analytical.rs) implements the decision table from Narmour 1990. The output is a labelled hierarchy whose leaves are events and whose intermediate labels are the I-R categories.

## Schenkerian prolongation

Schenkerian analysis [@schenker1979free, @schenker1935freie] views a piece as the *prolongation* of a deeper background structure. The neume-hierarchy `schenker` walker implements iterative passing-tone elimination:

1. Start with the flat melodic line.
2. Identify and remove passing tones (notes that move stepwise between two structural notes).
3. Identify and remove neighbour tones (notes that depart and return).
4. Repeat until a stable skeleton remains.

The result is a hierarchy whose deepest layer is the Schenkerian *Urlinie* (the underlying linear structure) and whose outer layers are the prolongations. The labels distinguish background, middle-ground, and foreground.

## GTTM time-span and prolongational reductions

The Lerdahl-Jackendoff generative theory @lerdahl1983generative defines two hierarchical reductions:

- **Time-span reduction**: groups events into metric units (beat, bar, phrase) and selects a single "head" event per group based on metric weight.
- **Prolongational reduction**: groups events into harmonic-tension units, distinguishing departures and returns.

The neume walkers at `gttm_time_span` and `gttm_prolongational` implement the time-span reduction by the rule TSRPR 1 (prefer the head with higher metric weight) and the prolongational reduction by an objective stand-in for Lerdahl's judgement-based prolongational graph. Both produce `FreeHierarchy<MidiEvent>` with leaves at the bottom and analytic labels rising up.

## Why a free hierarchy

The choice of *initial algebra* rather than *fixed schema* matters:

- New reductions plug in by writing a function `Pattern -> FreeHierarchy<MidiEvent>`. They reuse the type, the fold machinery, and the rendering.
- Reductions of reductions compose: the catamorphism algebra inherits associativity and identity from the initial-algebra structure.
- Visualisation is uniform: every reduction renders the same way (indented tree, or DOT graph), because the underlying type is the same.

Each occurrence in the tree has one parent. Suppose you want two phrases to
share the same Schenkerian background tone. In this representation, the
tone occurs once under each phrase. A graph representation can give both
phrases an edge to a single tone.

## Implementation

| Concept | Source |
| --- | --- |
| `FreeHierarchy<E>` type | [`crates/neume-hierarchy/src/free.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-hierarchy/src/free.rs) |
| Catamorphism / fold helpers | [`crates/neume-hierarchy/src/reductions.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-hierarchy/src/reductions.rs) |
| Five analytical reductions | [`crates/neume-hierarchy/src/analytical.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-hierarchy/src/analytical.rs) |
| Theory (`free_hierarchy_theory`) | [`crates/neume-hierarchy/src/theory.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-hierarchy/src/theory.rs) |

## See also

- @lerdahl1983generative for GTTM.
- @schenker1979free / @schenker1935freie for Schenkerian analysis.
- @narmour1990analysis for the implication-realisation model.
- [Explanation: semantics: patterns and events](./semantics/05-patterns.md) for the formal pattern type.
