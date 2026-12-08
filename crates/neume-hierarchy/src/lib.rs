//! # neume-hierarchy
//!
//! Free hierarchies over musical events: a recursive tree
//! [`FreeHierarchy<E>`] whose leaves are individual events and whose
//! internal nodes carry a string label and an ordered list of
//! sub-hierarchies. Any function on the leaves extends uniquely to a fold
//! over the whole tree.
//!
//! This initial-algebra carrier is not itself an operad: its event leaves are
//! closed values, not open substitution sites. Operadic grafting uses the
//! distinct [`HierarchyOperation<E>`] carrier, whose explicit
//! [`Hole`](HierarchyOperation::Hole) constructor supplies the arity-one
//! identity required by [`neume_cat::Operad`]. Closed hierarchy operations
//! convert losslessly to and from [`FreeHierarchy`].
//!
//! ## Mathematical content
//!
//! For a fixed event type `E`, the carrier `FreeHierarchy<E>` is the
//! initial algebra of the endofunctor
//!
//! ```text
//! F(X) = E + (Label × [X])
//! ```
//!
//! (sum of leaf and labelled-list-of-subtrees). The catamorphism
//!
//! ```text
//! fold : (E → R, Label × [R] → R) → FreeHierarchy<E> → R
//! ```
//!
//! is the unique homomorphism from the initial algebra to any other
//! `F`-algebra over `R`. Reductions (level-collapse, depth-prune,
//! events-only projection) are instances of this fold.
//!
//! ## Reductions shipped in this crate
//!
//! 1. **`events`**: `fold(leaf = singleton, node = concat)`: project
//!    a hierarchy to its leaf event sequence in source order.
//! 2. **`leaf_count`**: `fold(leaf = 1, node = sum)`: count leaves.
//! 3. **`depth`**: `fold(leaf = 0, node = 1 + max_child)`: depth of
//!    the deepest leaf.
//! 4. **`prune_to_depth(d)`**: replace any sub-hierarchy at depth
//!    `≥ d` with a synthetic leaf containing only its first event;
//!    if the sub-hierarchy contains no events, replace with a node
//!    carrying its leftover label and an empty child list.
//! 5. **`collapse_unary_chains`**: repeatedly fuse any node whose
//!    child list has length 1: `Node(l, [Node(m, cs)]) → Node(l ++ "/" ++ m, cs)`.
//!    Idempotent and event-preserving.
//!
//! Each reduction is a one-way `FreeHierarchy<E> → R` transformation
//! that satisfies a clearly
//! stated law (proved by the tests).
//!
//! ## Foreign-DSL mapping
//!
//! Lilypond `\score { \new Staff { ... } }` and MusicXML `<part>` /
//! `<measure>` nesting both map directly to `FreeHierarchy`. The
//! same data structure carries GTTM time-span trees, Schenkerian
//! prolongation graphs (cycle-checked first), and Narmour
//! implication-realisation lists: the analytical models are
//! separate modules under `analytical::` that consume `FreeHierarchy<E>`
//! via the fold; this crate ships the foundational data and the
//! structurally-clean reductions.
//!
//! ## Integration status
//!
//! `neume-analysis` consumes these folds through `SkeletonProfile`.
//! `TimeTree` is the other production consumer of the same hierarchy and
//! reduction abstractions.

#![doc(html_root_url = "https://docs.rs/neume-hierarchy/0.2.0")]
#![warn(missing_docs)]
#![forbid(unsafe_code)]

pub mod analytical;
pub mod dag;
pub mod free;
pub mod operad;
pub mod reductions;
pub mod theory;
pub mod timed;
pub mod timed_theory;

pub use analytical::{
    NarmourCategory, classify_narmour, gttm_prolongational, gttm_time_span, metric_weight, narmour,
    nested_cyclic, schenker,
};
pub use dag::{HierarchyNodeId, SharedHierarchyDag, SharedHierarchyError, SharedHierarchyNode};
pub use free::FreeHierarchy;
pub use operad::{ColoredHierarchyOperad, HierarchyOperad, HierarchyOperation, OpenHierarchyError};
pub use reductions::{
    ReductionError, collapse_unary_chains, depth, events, leaf_count, prune_to_depth,
};
pub use theory::{
    free_hierarchy_schema, free_hierarchy_theory, neume_hierarchy_protocol,
    shared_hierarchy_dag_schema,
};
pub use timed::{
    TimeTree, TimeTreeError, TimeTreeNode, allocate_weighted_spans, graft, quantize, realise,
    skeleton, try_graft,
};
pub use timed_theory::time_tree_theory;
