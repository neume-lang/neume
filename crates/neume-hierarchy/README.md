# neume-hierarchy

`neume-hierarchy` represents labelled event groupings, timed hierarchies,
and graphs with shared subtrees.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

A `FreeHierarchy<E>` is a tree. A leaf contains one event, and an internal
node names a group of children. For instance, a phrase node can group
several notes. A *fold* assigns a value to each leaf, then combines those
values up the tree.

## Highlights

- Generic `FreeHierarchy<E>` leaf and branch carrier.
- Catamorphic folds and deterministic traversal.
- GTTM, Schenkerian, Narmour, and nested-cyclic reductions.
- Explicit distinction between closed hierarchy values and open operadic
  substitution.

## Use

To count the leaves of a phrase, assign one to each note and sum the child
counts at each group.

```rust
use neume_hierarchy::FreeHierarchy;

let phrase = FreeHierarchy::node("answer", vec![
    FreeHierarchy::leaf(60),
    FreeHierarchy::leaf(67),
]);
let count = phrase.fold(&|_| 1_u32, &|_, counts| counts.into_iter().sum());
assert_eq!(count, 2);
```

`neume-hierarchy` is part of the public foundational library set.
[Tree and fold tests](https://github.com/neume-lang/neume/blob/main/crates/neume-hierarchy/src/free.rs)

## Boundaries

Use `SharedHierarchyDag` when two parents need to refer to a shared node.
Use the open operad for a labelled grouping whose holes are still to be
filled. The free hierarchy above is a closed tree.

## Documentation

See [Free hierarchy and reductions](https://github.com/neume-lang/neume/blob/main/book/src/explanation/free-hierarchy.md)
and [Analysis is not material](https://github.com/neume-lang/neume/blob/main/book/src/explanation/analysis-and-material.md).

[MIT license](https://github.com/neume-lang/neume/blob/main/LICENSE)
