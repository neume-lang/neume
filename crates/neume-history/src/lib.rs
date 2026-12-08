//! Composition history facade over `panproto-vcs`.
//!
//! Composition revisions are commits, alternative arrangements are
//! branches, collaborative integrations are three-way Schema merges,
//! and schema-element provenance is recovered by blame walking the
//! commit DAG.
//!
//! The underlying storage is `panproto_vcs::Repository` (FsStore on
//! disk); this crate adds neume-shaped vocabulary (`Revision`,
//! `RevisionRecord`, `MergeOutcome`, `Attribution`) so downstream
//! crates do not import the panproto-vcs types directly.
//!
//! # Mathematical structure
//!
//! Revisions form a directed acyclic graph: each commit has zero or
//! more parents. The graph is content-addressed (each `Revision` is
//! the SHA-256 of the CommitObject), so equal-content revisions are
//! the same revision. Branches are named pointers (refs) into this
//! DAG; merging two branches forms a three-way Schema merge with the
//! merge base as the common ancestor.

#![doc(html_root_url = "https://docs.rs/neume-history/0.3.0")]

pub mod derivation;
pub mod semantic;
pub mod session;

use std::path::Path;

use neume_olog::{Olog, olog_union};
use panproto_check::classify::{CompatReport, classify as schema_classify};
use panproto_check::diff::{SchemaDiff, diff as schema_diff};
use panproto_schema::{Edge, Schema};
use panproto_vcs::{
    CommitObject, ObjectId, Repository, Store, bisect as vcs_bisect, blame as vcs_blame,
    dag as vcs_dag, object::Object, refs as vcs_refs, tree as vcs_tree,
};
use thiserror::Error;

/// Errors raised by the history facade. All variants carry the
/// originating `panproto_vcs::VcsError` for downstream diagnostics.
#[derive(Debug, Error)]
pub enum HistoryError {
    /// A panproto-vcs operation failed.
    #[error("vcs error: {0}")]
    Vcs(#[from] panproto_vcs::VcsError),
    /// A derivation could not be validated or converted to a Schema.
    #[error(transparent)]
    Derivation(#[from] derivation::DerivationError),
}

/// Result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, HistoryError>;

/// A content-addressed pointer to a single revision.
///
/// Two revisions are equal iff their underlying `CommitObject`s
/// hash identically; equality is the DAG-node identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision(ObjectId);

impl Revision {
    /// Construct a `Revision` from a raw `panproto-vcs` object id.
    #[must_use]
    pub const fn from_object_id(id: ObjectId) -> Self {
        Self(id)
    }

    /// Return the underlying `panproto-vcs` object id.
    #[must_use]
    pub const fn object_id(self) -> ObjectId {
        self.0
    }
}

/// One revision in the log: a structural snapshot of the commit.
#[derive(Debug, Clone)]
pub struct RevisionRecord {
    /// Content-addressed identifier of this revision.
    pub revision: Revision,
    /// Author string supplied at commit time.
    pub author: String,
    /// Commit message supplied at commit time.
    pub message: String,
    /// Unix timestamp (seconds) recorded at commit time.
    pub timestamp: u64,
    /// Parent revisions. Genesis commits have zero parents; ordinary
    /// commits have one; merge commits have two or more.
    pub parents: Vec<Revision>,
}

impl RevisionRecord {
    fn from_commit(id: ObjectId, commit: &CommitObject) -> Self {
        Self {
            revision: Revision(id),
            author: commit.author.clone(),
            message: commit.message.clone(),
            timestamp: commit.timestamp,
            parents: commit.parents.iter().copied().map(Revision).collect(),
        }
    }

    /// `true` iff this revision is a merge commit (>= 2 parents).
    #[must_use]
    pub fn is_merge(&self) -> bool {
        self.parents.len() >= 2
    }

    /// `true` iff this revision is a genesis commit (no parents).
    #[must_use]
    pub fn is_genesis(&self) -> bool {
        self.parents.is_empty()
    }
}

/// Outcome of a `History::merge` call.
#[derive(Debug, Clone)]
pub struct MergeOutcome {
    /// The Schema produced by the three-way merge. For a fast-forward
    /// merge this is the target branch's tip schema; for a true
    /// three-way merge it is the structural result returned by
    /// `panproto-vcs` after reconciling both divergent schemas
    /// against the merge base.
    pub merged_schema: Schema,
    /// Conflicts surfaced by the three-way merge. Empty for
    /// conflict-free merges, including fast-forwards.
    pub conflicts: Vec<panproto_vcs::merge::MergeConflict>,
    /// Conflicts indexed by exact musical-semantic node identity.
    pub semantic_conflicts: Vec<semantic::SemanticMergeConflict>,
}

impl MergeOutcome {
    /// `true` iff the merge resolved cleanly with no conflicts.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// Attribution metadata returned by the blame APIs.
#[derive(Debug, Clone)]
pub struct Attribution {
    /// The revision in which the schema element was introduced or
    /// last modified along the first-parent chain.
    pub revision: Revision,
    /// Author of that revision.
    pub author: String,
    /// Commit message of that revision.
    pub message: String,
    /// Unix timestamp (seconds) of that revision.
    pub timestamp: u64,
}

impl Attribution {
    fn from_entry(entry: vcs_blame::BlameEntry) -> Self {
        Self {
            revision: Revision(entry.commit_id),
            author: entry.author,
            message: entry.message,
            timestamp: entry.timestamp,
        }
    }
}

/// A neume composition history.
///
/// Wraps `panproto_vcs::Repository`; the on-disk format is the
/// panproto-vcs FsStore, so multiple processes (or the same process
/// across restarts) can re-open the same history by path.
pub struct History {
    repo: Repository,
}

impl History {
    /// Initialise a fresh history at `path` (the directory must
    /// either not exist or be empty; panproto-vcs creates the
    /// `.panproto/` layout on first call).
    pub fn init(path: &Path) -> Result<Self> {
        let repo = Repository::init(path)?;
        Ok(Self { repo })
    }

    /// Open an existing history at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        let repo = Repository::open(path)?;
        Ok(Self { repo })
    }

    /// Return the revision currently named by HEAD.
    pub fn head(&self) -> Result<Option<Revision>> {
        Ok(panproto_vcs::store::resolve_head(self.repo.store())?.map(Revision))
    }

    /// Stage a Schema and commit it to the active branch.
    pub fn commit_schema(
        &mut self,
        schema: &Schema,
        message: &str,
        author: &str,
    ) -> Result<Revision> {
        self.repo.add(schema)?;
        let id = self.repo.commit(message, author)?;
        Ok(Revision(id))
    }

    /// Convert and commit a render derivation.
    ///
    /// If `HEAD` already stores the same semantic Schema, return its revision
    /// instead of asking panproto-vcs to create a rejected no-op commit.
    pub fn commit_derivation(
        &mut self,
        derivation: &derivation::Derivation,
        message: &str,
        author: &str,
    ) -> Result<Revision> {
        let schema = derivation.to_schema()?;
        if let Some(head) = self.head()? {
            let current = self.schema_at(head)?;
            if schema_diff(&current, &schema).is_empty() {
                return Ok(head);
            }
        }
        self.commit_schema(&schema, message, author)
    }

    /// Create a branch named `name` pointing at `at`.
    ///
    /// HEAD is not moved; the caller must `checkout` to switch.
    pub fn branch(&mut self, name: &str, at: Revision) -> Result<()> {
        vcs_refs::create_branch(self.repo.store_mut(), name, at.0)?;
        Ok(())
    }

    /// Move HEAD to the named branch.
    pub fn checkout(&mut self, branch: &str) -> Result<()> {
        vcs_refs::checkout_branch(self.repo.store_mut(), branch)?;
        Ok(())
    }

    /// Merge `branch` into the currently-checked-out branch using a
    /// three-way Schema merge with the merge base as the common
    /// ancestor.
    pub fn merge(&mut self, branch: &str, author: &str) -> Result<MergeOutcome> {
        let result = self.repo.merge(branch, author)?;
        let semantic_conflicts = result
            .conflicts
            .iter()
            .map(|conflict| semantic::SemanticMergeConflict::new(conflict, &result.merged_schema))
            .collect();
        Ok(MergeOutcome {
            merged_schema: result.merged_schema,
            conflicts: result.conflicts,
            semantic_conflicts,
        })
    }

    /// Return the revisions reachable from HEAD in
    /// reverse-chronological order (HEAD first, genesis last).
    ///
    /// Walks the commit DAG from HEAD breadth-first across all
    /// parents, sorting by commit timestamp descending so merge
    /// commits and their ancestors interleave correctly.
    pub fn revisions(&self) -> Result<Vec<RevisionRecord>> {
        let Some(head) = panproto_vcs::store::resolve_head(self.repo.store())? else {
            return Ok(Vec::new());
        };

        let mut records: Vec<RevisionRecord> = Vec::new();
        let mut visited = std::collections::HashSet::new();
        let mut frontier = vec![head];
        while let Some(id) = frontier.pop() {
            if !visited.insert(id) {
                continue;
            }
            let obj = self.repo.store().get(&id)?;
            if let panproto_vcs::object::Object::Commit(c) = obj {
                for &p in &c.parents {
                    if !visited.contains(&p) {
                        frontier.push(p);
                    }
                }
                records.push(RevisionRecord::from_commit(id, &c));
            }
        }
        records.sort_by_key(|record| std::cmp::Reverse(record.timestamp));
        Ok(records)
    }

    /// Load the Schema committed at `rev`.
    pub fn schema_at(&self, rev: Revision) -> Result<Schema> {
        let commit = self.load_commit(rev)?;
        Ok(vcs_tree::resolve_commit_schema_dyn(
            self.repo.store(),
            &commit,
        )?)
    }

    fn load_commit(&self, rev: Revision) -> Result<CommitObject> {
        match self.repo.store().get(&rev.0)? {
            Object::Commit(commit) => Ok(commit),
            other => Err(panproto_vcs::VcsError::WrongObjectType {
                expected: "commit",
                found: other.type_name(),
            }
            .into()),
        }
    }

    /// The olog of the Schema committed at `rev`.
    ///
    /// Composition of [`Self::schema_at`] with `Olog::from_schema`.
    pub fn olog_at(&self, rev: Revision) -> Result<Olog> {
        let schema = self.schema_at(rev)?;
        Ok(Olog::from_schema(schema))
    }

    /// The olog formed by unioning the Schemas at every revision
    /// reachable from HEAD.
    ///
    /// This is a structural fold over the reachable snapshots in
    /// reverse-chronological order. Shared compatible names glue;
    /// conflicting vertex kinds return an error. Revision arrows are
    /// not retained in the result.
    ///
    /// Returns `Olog::empty()` when HEAD has no revisions.
    pub fn olog_of_all_revisions(&self) -> Result<Olog> {
        let revs = self.revisions()?;
        let mut schemas: Vec<panproto_schema::Schema> = Vec::with_capacity(revs.len());
        for r in &revs {
            schemas.push(self.schema_at(r.revision)?);
        }
        olog_union(schemas).map_err(|e| {
            HistoryError::Vcs(panproto_vcs::VcsError::Other(format!(
                "olog union failed: {e}"
            )))
        })
    }

    /// Schema-level diff between two revisions, classifying every
    /// added/removed/modified vertex, edge, constraint, hyper-edge,
    /// variant, recursion point, span, and enrichment-map entry.
    ///
    /// Properties witnessed in `tests/diff.rs`:
    ///
    /// - identity: `diff(r, r)` is empty on every field
    /// - antisymmetry on add/remove: `diff(a, b).added_vertices`
    ///   equals `diff(b, a).removed_vertices` (and similarly for
    ///   edges, hyper-edges, variants, recursion points, spans)
    pub fn diff(&self, from: Revision, to: Revision) -> Result<SchemaDiff> {
        let old = self.schema_at(from)?;
        let new = self.schema_at(to)?;
        Ok(schema_diff(&old, &new))
    }

    /// Musical-semantic classification of the complete structural diff.
    pub fn semantic_diff(&self, from: Revision, to: Revision) -> Result<semantic::SemanticDiff> {
        let old = self.schema_at(from)?;
        let new = self.schema_at(to)?;
        Ok(semantic::semantic_diff(&old, &new))
    }

    /// Blame one exact node while retaining its musical-semantic family.
    pub fn blame_semantic(
        &self,
        at: Revision,
        node_id: &str,
    ) -> Result<semantic::SemanticAttribution> {
        let schema = self.schema_at(at)?;
        let attribution = self.blame_vertex(at, node_id)?;
        let values = schema
            .constraints
            .get(node_id)
            .into_iter()
            .flatten()
            .map(|constraint| {
                Ok(semantic::SemanticValueAttribution {
                    sort: constraint.sort.to_string(),
                    attribution: self.blame_constraint_value(
                        at,
                        node_id,
                        constraint.sort.as_str(),
                    )?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(semantic::SemanticAttribution {
            node_id: node_id.to_owned(),
            kind: semantic::semantic_kind_at(&schema, node_id),
            attribution,
            values,
        })
    }

    /// Classify a Schema-level diff as breaking vs non-breaking
    /// changes under the schema's protocol. Composes
    /// [`Self::diff`] with `panproto_check::classify`.
    ///
    /// Properties witnessed in `tests/diff.rs`:
    ///
    /// - identity: `classify(r, r).compatible` is `true` and both
    ///   change lists are empty
    /// - removal-is-breaking: removing a vertex produces a
    ///   `RemovedVertex` entry under `breaking`
    pub fn classify(&self, from: Revision, to: Revision) -> Result<CompatReport> {
        let d = self.diff(from, to)?;
        let proto = vcs_tree::project_coproduct_protocol();
        Ok(schema_classify(&d, &proto))
    }

    /// `true` iff revision `ancestor` is reachable from `descendant`
    /// by following the parent links of the commit DAG (including
    /// the reflexive case `a == b`).
    ///
    /// Equivalent to: a fast-forward merge of `ancestor` into
    /// `descendant` is a no-op.
    pub fn is_ancestor(&self, ancestor: Revision, descendant: Revision) -> Result<bool> {
        Ok(vcs_dag::is_ancestor(
            self.repo.store(),
            ancestor.0,
            descendant.0,
        )?)
    }

    /// Binary-search the commit DAG between `good` (where
    /// `predicate` is `false`) and `bad` (where `predicate` is
    /// `true`) to find the revision that *introduced* the property
    /// the predicate detects.
    ///
    /// The predicate is evaluated on the Schema reconstructed at
    /// each test commit. Convergence is `O(log n)` steps where `n`
    /// is the length of the DAG path from `good` to `bad`.
    ///
    /// # Mathematical content
    ///
    /// Bisect realises the minimum element of the upward-closed set
    /// `{r : predicate(schema_at(r))}` restricted to the unique
    /// DAG path from `good` to `bad`. The path restriction makes
    /// the set a totally-ordered chain, so binary search applies
    /// and returns the minimum.
    ///
    /// Properties witnessed in `tests/bisect.rs`:
    ///
    /// - soundness: `predicate(schema_at(result)) == true`
    /// - minimality: the result's parent on the bisect path does
    ///   *not* satisfy the predicate (it is the *introducing*
    ///   commit, not merely a commit where the property happens
    ///   to hold)
    /// - log-time: the number of predicate evaluations is at most
    ///   `ceil(log2(path_length)) + 1`
    pub fn bisect<P>(&self, good: Revision, bad: Revision, mut predicate: P) -> Result<Revision>
    where
        P: FnMut(&Schema) -> bool,
    {
        let (mut state, mut step) = vcs_bisect::bisect_start(self.repo.store(), good.0, bad.0)?;
        loop {
            match step {
                vcs_bisect::BisectStep::Found(id) => return Ok(Revision(id)),
                vcs_bisect::BisectStep::Test(id) => {
                    let schema = {
                        let proto = vcs_tree::project_coproduct_protocol();
                        let obj = self.repo.store().get(&id)?;
                        let commit = match obj {
                            Object::Commit(c) => c,
                            other => {
                                return Err(HistoryError::Vcs(
                                    panproto_vcs::VcsError::WrongObjectType {
                                        expected: "commit",
                                        found: other.type_name(),
                                    },
                                ));
                            }
                        };
                        vcs_tree::assemble_schema_dyn(self.repo.store(), &commit.schema_id, &proto)?
                    };
                    // is_good == predicate is false on this commit's
                    // schema (the property hasn't been introduced yet).
                    let is_good = !predicate(&schema);
                    step = vcs_bisect::bisect_step(&mut state, is_good);
                }
            }
        }
    }

    /// Find a directed path through the commit DAG from `from` (an
    /// ancestor) to `to` (a descendant), in chronological order
    /// (`from` first, `to` last).
    ///
    /// Returns an error if no path exists (the two revisions are on
    /// disjoint histories or in the wrong order).
    ///
    /// Linear histories have one such path; in DAGs with merges BFS
    /// picks one path deterministically.
    pub fn path(&self, from: Revision, to: Revision) -> Result<Vec<Revision>> {
        let ids = vcs_dag::find_path(self.repo.store(), from.0, to.0)?;
        Ok(ids.into_iter().map(Revision).collect())
    }

    /// One-step Schema diffs along the path from `from` to `to`.
    ///
    /// Returns `path.len() - 1` diffs: the i-th diff is
    /// `diff(path[i], path[i+1])`. The path is computed via
    /// [`Self::path`].
    ///
    /// Witnessed in `tests/diff.rs`:
    ///
    /// - the first path element is `from`; the last is `to`
    /// - every vertex added by `diff(from, to)` is added by at
    ///   least one step diff in the decomposition (modulo additions
    ///   later cancelled by removals further along the path)
    pub fn path_diffs(&self, from: Revision, to: Revision) -> Result<Vec<SchemaDiff>> {
        let path = self.path(from, to)?;
        if path.len() < 2 {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(path.len() - 1);
        for window in path.windows(2) {
            out.push(self.diff(window[0], window[1])?);
        }
        Ok(out)
    }

    /// Lowest common ancestor of two revisions in the commit DAG:
    /// the merge base used by three-way merges.
    ///
    /// Returns `None` iff the two revisions have disjoint histories
    /// (no shared ancestor).
    ///
    /// Properties witnessed in `tests/diff.rs`:
    ///
    /// - idempotency: `merge_base(a, a) == Some(a)`
    /// - symmetry: `merge_base(a, b) == merge_base(b, a)`
    pub fn merge_base(&self, a: Revision, b: Revision) -> Result<Option<Revision>> {
        Ok(vcs_dag::merge_base(self.repo.store(), a.0, b.0)?.map(Revision))
    }

    /// Find where an exact vertex ID entered the first-parent chain at `head`.
    pub fn blame_vertex(&self, head: Revision, vertex_id: &str) -> Result<Attribution> {
        let mut revision = head;
        let mut introduction = None;
        loop {
            let commit = self.load_commit(revision)?;
            let schema = vcs_tree::resolve_commit_schema_dyn(self.repo.store(), &commit)?;
            if !schema.vertices.contains_key(vertex_id) {
                return introduction.ok_or_else(|| {
                    panproto_vcs::VcsError::RefNotFound {
                        name: format!("element not found in commit {}", head.0.short()),
                    }
                    .into()
                });
            }
            let attribution = Attribution {
                revision,
                author: commit.author,
                message: commit.message,
                timestamp: commit.timestamp,
            };
            let Some(&parent) = commit.parents.first() else {
                return Ok(attribution);
            };
            introduction = Some(attribution);
            revision = Revision(parent);
        }
    }

    /// Attribute the introduction of an edge.
    pub fn blame_edge(&self, head: Revision, edge: &Edge) -> Result<Attribution> {
        let entry = vcs_blame::blame_edge(self.repo.store(), head.0, edge)?;
        Ok(Attribution::from_entry(entry))
    }

    /// Attribute the introduction (or last modification) of a
    /// constraint on a vertex.
    pub fn blame_constraint(
        &self,
        head: Revision,
        vertex_id: &str,
        sort: &str,
    ) -> Result<Attribution> {
        let entry = vcs_blame::blame_constraint(self.repo.store(), head.0, vertex_id, sort)?;
        Ok(Attribution::from_entry(entry))
    }

    fn blame_constraint_value(
        &self,
        head: Revision,
        vertex_id: &str,
        sort: &str,
    ) -> Result<Attribution> {
        let mut current = head.0;
        loop {
            let commit = match self.repo.store().get(&current)? {
                Object::Commit(commit) => commit,
                other => {
                    return Err(HistoryError::Vcs(panproto_vcs::VcsError::WrongObjectType {
                        expected: "commit",
                        found: other.type_name(),
                    }));
                }
            };
            let schema = vcs_tree::resolve_commit_schema_dyn(self.repo.store(), &commit)?;
            let current_value = constraint_value(&schema, vertex_id, sort);
            let Some(parent_id) = commit.parents.first().copied() else {
                return Ok(Attribution {
                    revision: Revision(current),
                    author: commit.author,
                    message: commit.message,
                    timestamp: commit.timestamp,
                });
            };
            let parent = match self.repo.store().get(&parent_id)? {
                Object::Commit(parent) => parent,
                other => {
                    return Err(HistoryError::Vcs(panproto_vcs::VcsError::WrongObjectType {
                        expected: "commit",
                        found: other.type_name(),
                    }));
                }
            };
            let parent_schema = vcs_tree::resolve_commit_schema_dyn(self.repo.store(), &parent)?;
            if current_value != constraint_value(&parent_schema, vertex_id, sort) {
                return Ok(Attribution {
                    revision: Revision(current),
                    author: commit.author,
                    message: commit.message,
                    timestamp: commit.timestamp,
                });
            }
            current = parent_id;
        }
    }

    /// Escape hatch: borrow the underlying `panproto_vcs::Repository`
    /// for advanced operations outside this facade. Use
    /// sparingly: direct vcs calls bypass the neume vocabulary.
    pub fn repository(&self) -> &Repository {
        &self.repo
    }

    /// Mutable escape hatch. See `repository`.
    pub fn repository_mut(&mut self) -> &mut Repository {
        &mut self.repo
    }
}

fn constraint_value(schema: &Schema, vertex_id: &str, sort: &str) -> Option<Vec<String>> {
    let values = schema
        .constraints
        .get(vertex_id)?
        .iter()
        .filter(|constraint| constraint.sort == sort)
        .map(|constraint| constraint.value.clone())
        .collect::<Vec<_>>();
    (!values.is_empty()).then_some(values)
}
