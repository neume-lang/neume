//! Spivak ologs as panproto Schemas.
//!
//! An olog (David Spivak's ontology log) can present a finite
//! category. This crate stores its generating data as a labelled
//! directed multigraph: vertices are concepts (noun-phrases) and
//! edges are relations (verb-phrases). The representation does not
//! materialise identity arrows, composite paths, or path equations,
//! so [`Olog`] is the finite presentation graph rather than a checked
//! category implementation.
//!
//! This crate exposes an [`Olog`] newtype around a `Schema` and the
//! two structural operations that make ologs a useful workspace
//! façade:
//!
//! 1. **Structural union**: merge two presentation graphs by gluing
//!    shared concept names. Concepts with the same name and same kind
//!    unify; concepts with the same name and different kinds are a
//!    conflict that the caller must resolve. Tests check the
//!    idempotent commutative-monoid laws on an explicit bounded,
//!    closed carrier of compatible concept/relation views.
//!
//! 2. **Reachability projection**: given a vertex `v`, extract the
//!    presentation subgraph containing concepts reachable from `v`
//!    by following directed edges.
//!
//! The crate is intentionally small: an olog is just a Schema with
//! linguistic discipline, and these two operations plus a handful of
//! inspection helpers are all the workspace needs.

#![doc(html_root_url = "https://docs.rs/neume-olog/0.3.0")]

mod architecture;
mod instance;

pub use architecture::{
    ArchitectureOlogError, ArchitectureQuery, architecture_olog, architecture_query_path,
};
pub use instance::{
    CompetingAnalysisRegion, DoublingExplanation, InstanceQueryError, competing_analysis_regions,
    explain_doubling, hierarchy_dag_olog, introducing_transform, operation_packages,
    realizing_entities,
};

use std::collections::{HashMap, HashSet, VecDeque};

use panproto_gat::{Name, Theory};
use panproto_schema::{Constraint, Edge, Schema, SchemaDeclarations, Vertex};
use std::collections::BTreeMap;
use thiserror::Error;

/// Protocol name carried by every Olog Schema. All ologs share a
/// single protocol so structural unions across crate boundaries do
/// not need protocol reconciliation.
pub const OLOG_PROTOCOL: &str = "olog";

/// Errors raised when ologs are combined or projected.
#[derive(Debug, Error)]
pub enum OlogError {
    /// Two ologs assign different vertex kinds to the same concept.
    /// The caller must rename one side or coerce the kinds.
    #[error("vertex `{name}` has conflicting kinds: `{left}` vs `{right}`")]
    ConflictingVertex {
        /// The shared vertex id.
        name: String,
        /// Kind in the left olog.
        left: String,
        /// Kind in the right olog.
        right: String,
    },

    /// The concept does not appear as a vertex in the olog.
    #[error("concept `{name}` is not present in this olog")]
    UnknownConcept {
        /// The missing vertex id.
        name: String,
    },
}

/// Result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, OlogError>;

/// The finite presentation graph of an olog, stored as a panproto
/// Schema with the [`OLOG_PROTOCOL`] protocol tag.
#[derive(Clone, Debug)]
pub struct Olog {
    schema: Schema,
}

fn rebuild_indices(schema: &mut Schema) {
    schema.outgoing.clear();
    schema.incoming.clear();
    schema.between.clear();

    for edge in schema.edges.keys() {
        schema
            .outgoing
            .entry(edge.src.clone())
            .or_default()
            .push(edge.clone());
        schema
            .incoming
            .entry(edge.tgt.clone())
            .or_default()
            .push(edge.clone());
        schema
            .between
            .entry((edge.src.clone(), edge.tgt.clone()))
            .or_default()
            .push(edge.clone());
    }
}

impl Olog {
    /// Construct the empty olog (no concepts, no relations).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            schema: Schema {
                protocol: OLOG_PROTOCOL.to_owned(),
                vertices: HashMap::new(),
                edges: HashMap::new(),
                hyper_edges: HashMap::new(),
                constraints: HashMap::new(),
                required: HashMap::new(),
                nsids: HashMap::new(),
                entries: Vec::new(),
                variants: HashMap::new(),
                orderings: HashMap::new(),
                recursion_points: HashMap::new(),
                spans: HashMap::new(),
                usage_modes: HashMap::new(),
                nominal: HashMap::new(),
                coercions: HashMap::new(),
                mergers: HashMap::new(),
                defaults: HashMap::new(),
                policies: HashMap::new(),
                declarations: SchemaDeclarations::default(),
                outgoing: HashMap::new(),
                incoming: HashMap::new(),
                between: HashMap::new(),
            },
        }
    }

    /// Project a `panproto_gat::Theory` into an olog.
    ///
    /// Vertices are the theory's sorts (kind `"sort"`). For every
    /// operation, one edge is emitted per input parameter, going
    /// from the input sort to the output sort, with edge-kind set
    /// to the operation name and edge-label set to the parameter
    /// name. Nullary operations contribute no edges (they have no
    /// inputs); their existence is recorded only through whatever
    /// output-sort vertex they pin down.
    ///
    /// This is deliberately a lossy structural projection: sorts
    /// become concept vertices and operation parameters become
    /// relation edges. Equations, nullary operations, composition,
    /// and identity structure are not represented.
    pub fn from_theory(theory: &Theory) -> Olog {
        let mut out = Self::empty().schema;
        let sort_kind = Name::from("sort");
        for sort in &theory.sorts {
            let id = Name::from(sort.name.as_ref());
            out.vertices.insert(
                id.clone(),
                Vertex {
                    id,
                    kind: sort_kind.clone(),
                    nsid: None,
                },
            );
        }
        for op in &theory.ops {
            let tgt = Name::from(op.output.head().as_ref());
            for (param_name, input_sort_expr, _implicit) in &op.inputs {
                let src = Name::from(input_sort_expr.head().as_ref());
                // Skip edges whose endpoint is not a declared sort
                // vertex (e.g., when a theory references a sort
                // from a parent that isn't in this theory's own
                // sorts list).
                if !out.vertices.contains_key(&src) || !out.vertices.contains_key(&tgt) {
                    continue;
                }
                let edge = Edge {
                    src,
                    tgt: tgt.clone(),
                    kind: Name::from(op.name.as_ref()),
                    name: Some(Name::from(param_name.as_ref())),
                };
                out.edges
                    .entry(edge)
                    .or_insert_with(|| Name::from(op.name.as_ref()));
            }
        }
        OLOG_PROTOCOL.clone_into(&mut out.protocol);
        rebuild_indices(&mut out);
        Olog { schema: out }
    }

    /// Wrap an existing Schema as an olog. The protocol field is
    /// rewritten to `OLOG_PROTOCOL`; everything else is preserved.
    pub fn from_schema(mut schema: Schema) -> Self {
        OLOG_PROTOCOL.clone_into(&mut schema.protocol);
        rebuild_indices(&mut schema);
        Self { schema }
    }

    /// Borrow the underlying Schema. Useful for downstream code that
    /// wants to feed an olog into a panproto pipeline.
    #[must_use]
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// Consume the olog and yield its Schema.
    #[must_use]
    pub fn into_schema(self) -> Schema {
        self.schema
    }

    /// Number of concepts (vertices) in the olog.
    #[must_use]
    pub fn concept_count(&self) -> usize {
        self.schema.vertices.len()
    }

    /// Number of relations (edges) in the olog.
    #[must_use]
    pub fn relation_count(&self) -> usize {
        self.schema.edges.len()
    }

    /// `true` iff the olog contains a concept with the given id.
    #[must_use]
    pub fn contains_concept(&self, name: &str) -> bool {
        self.schema.vertices.contains_key(&Name::from(name))
    }

    /// Iterate over the olog's concepts (vertices). Order is the
    /// underlying HashMap's iteration order; do not rely on it.
    pub fn concepts(&self) -> impl Iterator<Item = &Vertex> {
        self.schema.vertices.values()
    }

    /// Iterate over the olog's relations (edges) and their kinds.
    pub fn relations(&self) -> impl Iterator<Item = (&Edge, &Name)> {
        self.schema.edges.iter()
    }

    /// Number of directed edges whose source is `name`.
    pub fn out_degree(&self, name: &str) -> usize {
        let n = Name::from(name);
        self.schema.edges.keys().filter(|e| e.src == n).count()
    }

    /// Number of directed edges whose target is `name`.
    pub fn in_degree(&self, name: &str) -> usize {
        let n = Name::from(name);
        self.schema.edges.keys().filter(|e| e.tgt == n).count()
    }

    /// Structural union with name gluing. Vertices with the same id
    /// and same kind unify; vertices with the same id and a
    /// different kind raise [`OlogError::ConflictingVertex`].
    ///
    /// `tests/laws.rs` checks the following equations on a declared
    /// bounded, closed carrier of compatible concept/relation views:
    ///
    /// - left identity: `Olog::empty().union(o) == o`
    /// - right identity: `o.union(Olog::empty()) == o`
    /// - associativity: `(a.union(b)).union(c) == a.union(b.union(c))`
    /// - commutativity: `a.union(b) == b.union(a)`
    /// - idempotence: `a.union(a) == a`
    ///
    /// This is not a global total-monoid claim: kind conflicts return
    /// an error, and Schema enrichments outside the concept/relation
    /// view are not part of that law check.
    pub fn union(self, other: Olog) -> Result<Olog> {
        let mut out = self.schema;
        for (id, v) in other.schema.vertices {
            if let Some(existing) = out.vertices.get(&id) {
                if existing.kind != v.kind {
                    return Err(OlogError::ConflictingVertex {
                        name: id.as_str().to_owned(),
                        left: existing.kind.as_str().to_owned(),
                        right: v.kind.as_str().to_owned(),
                    });
                }
            } else {
                out.vertices.insert(id, v);
            }
        }
        for (edge, kind) in other.schema.edges {
            out.edges.entry(edge).or_insert(kind);
        }
        for (vid, mut cs) in other.schema.constraints {
            let entry = out.constraints.entry(vid).or_default();
            for c in cs.drain(..) {
                if !entry
                    .iter()
                    .any(|existing| existing.sort == c.sort && existing.value == c.value)
                {
                    entry.push(c);
                }
            }
        }
        for (vid, edges) in other.schema.required {
            let entry = out.required.entry(vid).or_default();
            for e in edges {
                if !entry.contains(&e) {
                    entry.push(e);
                }
            }
        }
        for (vid, nsid) in other.schema.nsids {
            out.nsids.entry(vid).or_insert(nsid);
        }
        OLOG_PROTOCOL.clone_into(&mut out.protocol);
        rebuild_indices(&mut out);
        Ok(Olog { schema: out })
    }

    /// Apply a vertex-id renaming to every structural reference
    /// (vertex ids, edge src/tgt, constraint keys, required-edge
    /// keys, NSID keys). The renaming is a partial function: ids
    /// missing from `f` are left unchanged.
    ///
    /// Rejects with [`OlogError::ConflictingVertex`] when two
    /// distinct ids in the source olog would map to the same id
    /// with different kinds in the renamed olog.
    ///
    /// Composition-law witnesses live in `tests/laws.rs`:
    ///
    /// - identity: `rename(id) == self` (on the concept set)
    /// - composition: `rename(f).rename(g) == rename(g ∘ f)`
    ///
    pub fn rename(self, f: &BTreeMap<Name, Name>) -> Result<Olog> {
        let apply = |n: &Name| -> Name { f.get(n).cloned().unwrap_or_else(|| n.clone()) };
        let mut out = Self::empty().schema;

        for (id, v) in &self.schema.vertices {
            let new_id = apply(id);
            let new_vertex = Vertex {
                id: new_id.clone(),
                kind: v.kind.clone(),
                nsid: v.nsid.clone(),
            };
            if let Some(existing) = out.vertices.get(&new_id) {
                if existing.kind != new_vertex.kind {
                    return Err(OlogError::ConflictingVertex {
                        name: new_id.as_str().to_owned(),
                        left: existing.kind.as_str().to_owned(),
                        right: new_vertex.kind.as_str().to_owned(),
                    });
                }
            } else {
                out.vertices.insert(new_id, new_vertex);
            }
        }

        for (edge, kind) in &self.schema.edges {
            let new_edge = Edge {
                src: apply(&edge.src),
                tgt: apply(&edge.tgt),
                kind: edge.kind.clone(),
                name: edge.name.clone(),
            };
            out.edges.entry(new_edge).or_insert_with(|| kind.clone());
        }

        for (vid, cs) in &self.schema.constraints {
            let new_vid = apply(vid);
            let entry = out.constraints.entry(new_vid).or_default();
            for c in cs {
                if !entry.iter().any(|existing: &Constraint| {
                    existing.sort == c.sort && existing.value == c.value
                }) {
                    entry.push(c.clone());
                }
            }
        }

        for (vid, req) in &self.schema.required {
            let new_vid = apply(vid);
            let entry = out.required.entry(new_vid).or_default();
            for e in req {
                let new_e = Edge {
                    src: apply(&e.src),
                    tgt: apply(&e.tgt),
                    kind: e.kind.clone(),
                    name: e.name.clone(),
                };
                if !entry.contains(&new_e) {
                    entry.push(new_e);
                }
            }
        }

        for (vid, nsid) in &self.schema.nsids {
            let new_vid = apply(vid);
            out.nsids.entry(new_vid).or_insert_with(|| nsid.clone());
        }

        OLOG_PROTOCOL.clone_into(&mut out.protocol);
        rebuild_indices(&mut out);
        Ok(Olog { schema: out })
    }

    /// Structural intersection: retain concepts present with the
    /// same kind in both inputs and relations present in both.
    /// Constraints, NSIDs, and required-edge declarations are
    /// intersected analogously.
    ///
    /// Properties witnessed on the projected concept sets in
    /// `tests/laws.rs`:
    ///
    /// - idempotency: `a.intersect(a) == a` (on the concept set)
    /// - commutativity: `a.intersect(b) == b.intersect(a)`
    /// - associativity: `(a.intersect(b)).intersect(c) == a.intersect(b.intersect(c))`
    /// - absorption: `a.union(a.intersect(b)) == a` and
    ///   `a.intersect(a.union(b)) == a`
    /// - distributivity: `a.intersect(b.union(c)) == (a.intersect(b)).union(a.intersect(c))`
    ///
    /// Conflicting-kind vertices (same id, different kinds) are
    /// excluded entirely from the intersection, since by definition
    /// no concept satisfies both kinds.
    pub fn intersect(self, other: Olog) -> Olog {
        let lhs = self.schema;
        let rhs = other.schema;
        let mut out = Self::empty().schema;
        for (id, v) in &lhs.vertices {
            if let Some(rv) = rhs.vertices.get(id)
                && rv.kind == v.kind
            {
                out.vertices.insert(id.clone(), v.clone());
            }
        }
        for (edge, kind) in &lhs.edges {
            if rhs.edges.contains_key(edge)
                && out.vertices.contains_key(&edge.src)
                && out.vertices.contains_key(&edge.tgt)
            {
                out.edges.insert(edge.clone(), kind.clone());
            }
        }
        for (vid, lcs) in &lhs.constraints {
            if !out.vertices.contains_key(vid) {
                continue;
            }
            let Some(rcs) = rhs.constraints.get(vid) else {
                continue;
            };
            let kept: Vec<panproto_schema::Constraint> = lcs
                .iter()
                .filter(|c| {
                    rcs.iter()
                        .any(|rc| rc.sort == c.sort && rc.value == c.value)
                })
                .cloned()
                .collect();
            if !kept.is_empty() {
                out.constraints.insert(vid.clone(), kept);
            }
        }
        for (vid, lreq) in &lhs.required {
            if !out.vertices.contains_key(vid) {
                continue;
            }
            let Some(rreq) = rhs.required.get(vid) else {
                continue;
            };
            let kept: Vec<panproto_schema::Edge> = lreq
                .iter()
                .filter(|e| rreq.iter().any(|re| re == *e))
                .cloned()
                .collect();
            if !kept.is_empty() {
                out.required.insert(vid.clone(), kept);
            }
        }
        for (vid, nsid) in &lhs.nsids {
            if !out.vertices.contains_key(vid) {
                continue;
            }
            if rhs.nsids.get(vid).is_some_and(|r| r == nsid) {
                out.nsids.insert(vid.clone(), nsid.clone());
            }
        }
        OLOG_PROTOCOL.clone_into(&mut out.protocol);
        rebuild_indices(&mut out);
        Olog { schema: out }
    }

    /// Extract the sub-olog reachable from `concept` by following
    /// directed edges. The returned olog contains exactly the
    /// vertices on a directed path from `concept`, the edges between
    /// those vertices, and the constraints attached to those
    /// vertices.
    ///
    /// Soundness law (witnessed in `tests/laws.rs`):
    /// for every concept `c` in `self.rooted_at(v)`, there exists a
    /// directed path `v -> ... -> c` in `self`.
    ///
    /// Identity law: rooting at a concept always includes that
    /// concept itself.
    pub fn rooted_at(&self, concept: &str) -> Result<Olog> {
        let root = Name::from(concept);
        if !self.schema.vertices.contains_key(&root) {
            return Err(OlogError::UnknownConcept {
                name: concept.to_owned(),
            });
        }

        let mut reachable: HashSet<Name> = HashSet::new();
        reachable.insert(root.clone());
        let mut frontier: VecDeque<Name> = VecDeque::new();
        frontier.push_back(root);
        while let Some(node) = frontier.pop_front() {
            for edge in self.schema.edges.keys() {
                if edge.src == node && !reachable.contains(&edge.tgt) {
                    reachable.insert(edge.tgt.clone());
                    frontier.push_back(edge.tgt.clone());
                }
            }
        }

        let mut out = Self::empty().schema;
        for id in &reachable {
            if let Some(v) = self.schema.vertices.get(id) {
                out.vertices.insert(id.clone(), v.clone());
            }
            if let Some(cs) = self.schema.constraints.get(id) {
                out.constraints.insert(id.clone(), cs.clone());
            }
            if let Some(req) = self.schema.required.get(id) {
                out.required.insert(id.clone(), req.clone());
            }
            if let Some(nsid) = self.schema.nsids.get(id) {
                out.nsids.insert(id.clone(), nsid.clone());
            }
        }
        for (edge, kind) in &self.schema.edges {
            if reachable.contains(&edge.src) && reachable.contains(&edge.tgt) {
                out.edges.insert(edge.clone(), kind.clone());
            }
        }
        rebuild_indices(&mut out);
        Ok(Olog { schema: out })
    }
}

impl Olog {
    /// Reverse every edge while preserving every other piece of
    /// stored structure.
    ///
    /// Properties witnessed in `tests/laws.rs`:
    ///
    /// - involution: `o.reverse().reverse() == o` (on the
    ///   underlying edge set)
    /// - vertex preservation: `o.reverse().concepts() == o.concepts()`
    /// - reachability dual: `v` reaches `w` in `o` iff `w` reaches
    ///   `v` in `o.reverse()`
    pub fn reverse(self) -> Olog {
        let mut out = self.schema.clone();
        out.edges.clear();
        for (edge, kind) in &self.schema.edges {
            let flipped = Edge {
                src: edge.tgt.clone(),
                tgt: edge.src.clone(),
                kind: edge.kind.clone(),
                name: edge.name.clone(),
            };
            out.edges.insert(flipped, kind.clone());
        }
        out.required.clear();
        for (vid, reqs) in &self.schema.required {
            let flipped: Vec<Edge> = reqs
                .iter()
                .map(|e| Edge {
                    src: e.tgt.clone(),
                    tgt: e.src.clone(),
                    kind: e.kind.clone(),
                    name: e.name.clone(),
                })
                .collect();
            out.required.insert(vid.clone(), flipped);
        }
        OLOG_PROTOCOL.clone_into(&mut out.protocol);
        rebuild_indices(&mut out);
        Olog { schema: out }
    }

    /// Transitive closure of the olog: for every pair of distinct
    /// concepts `(v, w)` with `w` reachable from `v` by a directed
    /// path in `self`, the result contains an edge `v -> w` with
    /// kind `"reachable"`. Original edges are preserved. Vertices,
    /// constraints, and NSIDs are unchanged.
    ///
    /// Properties witnessed in `tests/laws.rs`:
    ///
    /// - extensiveness: every edge of `o` survives in `tc(o)`
    /// - idempotency: `tc(tc(o)).edge_set() == tc(o).edge_set()` on
    ///   the reachable-edge subset
    /// - reachability equivalence: `o.has_directed_path(v, w)` iff
    ///   either `v == w` or `tc(o)` has a direct edge `v -> w`
    pub fn transitive_closure(self) -> Olog {
        let original = self;
        let mut out = original.schema.clone();
        let reachable_kind = Name::from("reachable");
        let vertex_ids: Vec<Name> = original.schema.vertices.keys().cloned().collect();
        for v in &vertex_ids {
            for w in &vertex_ids {
                if v == w {
                    continue;
                }
                if original.has_directed_path(v.as_str(), w.as_str()) {
                    let edge = Edge {
                        src: v.clone(),
                        tgt: w.clone(),
                        kind: reachable_kind.clone(),
                        name: None,
                    };
                    out.edges
                        .entry(edge)
                        .or_insert_with(|| reachable_kind.clone());
                }
            }
        }
        OLOG_PROTOCOL.clone_into(&mut out.protocol);
        rebuild_indices(&mut out);
        Olog { schema: out }
    }

    /// `true` iff there is a directed path of edges from `src` to
    /// `tgt`. Reflexive: `has_directed_path(v, v)` is `true` for any
    /// concept `v` present in the olog.
    ///
    /// Properties witnessed in `tests/laws.rs`:
    ///
    /// - reflexivity: `has_directed_path(v, v) == true`
    /// - edge-witness: every direct edge `src -> tgt` implies a path
    /// - transitivity: paths compose
    pub fn has_directed_path(&self, src: &str, tgt: &str) -> bool {
        self.shortest_directed_path(src, tgt).is_some()
    }

    /// Shortest directed path from `src` to `tgt` as a sequence of
    /// concept ids (inclusive of both endpoints), or `None` if no
    /// such path exists.
    ///
    /// Returns `Some(vec![src])` when `src == tgt` and `src` is a
    /// concept in the olog.
    pub fn shortest_directed_path(&self, src: &str, tgt: &str) -> Option<Vec<Name>> {
        let src_n = Name::from(src);
        let tgt_n = Name::from(tgt);
        if !self.schema.vertices.contains_key(&src_n) || !self.schema.vertices.contains_key(&tgt_n)
        {
            return None;
        }
        if src_n == tgt_n {
            return Some(vec![src_n]);
        }
        let mut parent: std::collections::HashMap<Name, Name> = std::collections::HashMap::new();
        parent.insert(src_n.clone(), src_n.clone());
        let mut frontier: VecDeque<Name> = VecDeque::new();
        frontier.push_back(src_n.clone());
        while let Some(node) = frontier.pop_front() {
            for edge in self.schema.edges.keys() {
                if edge.src == node && !parent.contains_key(&edge.tgt) {
                    parent.insert(edge.tgt.clone(), node.clone());
                    if edge.tgt == tgt_n {
                        // Reconstruct path.
                        let mut path = vec![tgt_n.clone()];
                        let mut cursor = tgt_n.clone();
                        while cursor != src_n {
                            cursor = parent[&cursor].clone();
                            path.push(cursor.clone());
                        }
                        path.reverse();
                        return Some(path);
                    }
                    frontier.push_back(edge.tgt.clone());
                }
            }
        }
        None
    }
}

/// Deterministic Graphviz DOT rendering of an olog.
///
/// Vertices are emitted in lexicographic order on their id; edges
/// are emitted in lexicographic order on `(src, tgt, kind, name)`.
/// Identifiers are double-quoted, with embedded backslashes and
/// double-quotes backslash-escaped. The resulting string is
/// idempotent under repeated calls on the same olog.
#[must_use]
pub fn to_dot(olog: &Olog) -> String {
    let mut out = String::new();
    out.push_str("digraph olog {\n");

    let mut vertex_ids: Vec<&Name> = olog.schema.vertices.keys().collect();
    vertex_ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    for id in &vertex_ids {
        let v = &olog.schema.vertices[*id];
        out.push_str("  ");
        push_quoted(&mut out, id.as_str());
        out.push_str(" [label=");
        let label = format!("{}\\n({})", id.as_str(), v.kind.as_str());
        push_quoted(&mut out, &label);
        out.push_str("];\n");
    }

    let mut edges: Vec<(&Edge, &Name)> = olog.schema.edges.iter().collect();
    edges.sort_by(|(a, _), (b, _)| {
        (
            a.src.as_str(),
            a.tgt.as_str(),
            a.kind.as_str(),
            a.name.as_ref().map(Name::as_str),
        )
            .cmp(&(
                b.src.as_str(),
                b.tgt.as_str(),
                b.kind.as_str(),
                b.name.as_ref().map(Name::as_str),
            ))
    });
    for (e, kind) in edges {
        out.push_str("  ");
        push_quoted(&mut out, e.src.as_str());
        out.push_str(" -> ");
        push_quoted(&mut out, e.tgt.as_str());
        out.push_str(" [label=");
        let label = match &e.name {
            Some(n) => format!("{}:{}", kind.as_str(), n.as_str()),
            None => kind.as_str().to_owned(),
        };
        push_quoted(&mut out, &label);
        out.push_str("];\n");
    }

    out.push('}');
    out.push('\n');
    out
}

fn push_quoted(buf: &mut String, s: &str) {
    buf.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => buf.push_str("\\\\"),
            '"' => buf.push_str("\\\""),
            _ => buf.push(ch),
        }
    }
    buf.push('"');
}

/// Aggregate a collection of Schemas into a single olog by repeated
/// union. Returns an error on the first vertex-kind conflict.
pub fn olog_union(schemas: impl IntoIterator<Item = Schema>) -> Result<Olog> {
    let mut acc = Olog::empty();
    for schema in schemas {
        acc = acc.union(Olog::from_schema(schema))?;
    }
    Ok(acc)
}

/// Attach a constraint to a concept in the olog. Mutates in place
/// to keep the API ergonomic for olog assembly.
pub fn annotate(olog: &mut Olog, concept: &str, sort: &str, value: &str) -> Result<()> {
    let id = Name::from(concept);
    if !olog.schema.vertices.contains_key(&id) {
        return Err(OlogError::UnknownConcept {
            name: concept.to_owned(),
        });
    }
    let entry = olog.schema.constraints.entry(id).or_default();
    let c = Constraint {
        sort: Name::from(sort),
        value: value.to_owned(),
    };
    if !entry
        .iter()
        .any(|existing| existing.sort == c.sort && existing.value == c.value)
    {
        entry.push(c);
    }
    Ok(())
}
