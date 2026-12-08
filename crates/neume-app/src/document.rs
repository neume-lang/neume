//! Revisioned source state shared by application hosts.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use neume_dsl::diagnostic::Diagnostic;

/// Maximum byte length of a source document.
pub const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum number of retained source snapshots.
pub const SOURCE_HISTORY_CAPACITY: usize = 32;
const MAX_HISTORY_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of replacements accepted in one edit batch.
pub const MAX_SOURCE_EDITS: usize = 4096;

/// Monotonic identity of one source document revision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct DocumentRevision(u64);

impl DocumentRevision {
    /// Numeric value for host diagnostics and revision tags.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Receipt for source that passed application compilation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledRevision(DocumentRevision);

impl CompiledRevision {
    /// Document revision retained by the compiler.
    #[must_use]
    pub const fn document(self) -> DocumentRevision {
        self.0
    }
}

/// Replacement of a UTF-8 byte range in the base revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentEdit<'text> {
    /// Half-open UTF-8 byte range in the unmodified document.
    pub range: Range<usize>,
    /// Text inserted in place of the range.
    pub replacement: &'text str,
}

/// Disposition of a source change reported by the host filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskChange {
    /// The observation matched the previous disk content.
    Unchanged,
    /// Unsaved editor text and the last valid runtime revision were retained.
    Conflict,
    /// The editor loaded the external contents and needs to compile them.
    Reloaded(DocumentRevision),
}

/// Failure to edit or advance the document without violating its state.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DocumentError {
    /// The caller prepared its operation against an older document.
    #[error("stale source revision {expected:?}; current revision is {actual:?}")]
    Stale {
        /// Revision supplied by the caller.
        expected: DocumentRevision,
        /// Current document revision.
        actual: DocumentRevision,
    },
    /// The edit would exceed the supported source size.
    #[error("source exceeds {MAX_SOURCE_BYTES} bytes")]
    SourceTooLarge,
    /// One batch has too many edits.
    #[error("source edit batch exceeds {MAX_SOURCE_EDITS} entries")]
    TooManyEdits,
    /// An edit references a range outside the source or across a code point.
    #[error("invalid UTF-8 source byte range {start}..{end}")]
    InvalidRange {
        /// First byte position.
        start: usize,
        /// Exclusive end byte position.
        end: usize,
    },
    /// Two edits would attempt to replace the same byte or insertion point.
    #[error("source edits overlap at byte {0}")]
    OverlappingEdits(usize),
    /// All representable revision numbers have been used.
    #[error("source revision space exhausted")]
    RevisionExhausted,
}

/// Saved source contents and an editor-facing label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceCheckpoint {
    /// Why the host saved this source snapshot.
    pub label: String,
    /// Exact source text.
    pub text: Arc<str>,
}

/// Bounded, deduplicated source history shared by authoring hosts.
#[derive(Debug, Default)]
pub struct SourceHistory {
    items: VecDeque<SourceCheckpoint>,
    bytes: usize,
}

impl SourceHistory {
    /// Borrow the retained snapshots from oldest to newest.
    #[must_use]
    pub const fn items(&self) -> &VecDeque<SourceCheckpoint> {
        &self.items
    }

    /// Retain an exact source snapshot unless it matches the newest item.
    pub fn checkpoint(&mut self, label: impl Into<String>, text: Arc<str>) {
        let label = label.into();
        let size = label.len().saturating_add(text.len());
        if size > MAX_HISTORY_BYTES || self.items.back().is_some_and(|item| item.text == text) {
            return;
        }
        while self.items.len() >= SOURCE_HISTORY_CAPACITY || self.bytes + size > MAX_HISTORY_BYTES {
            let oldest = self
                .items
                .pop_front()
                .expect("a nonempty history exceeds its budget");
            self.bytes -= oldest.label.len() + oldest.text.len();
        }
        self.bytes += size;
        self.items.push_back(SourceCheckpoint { label, text });
    }

    /// Remove and return the newest snapshot so a host can restore it.
    pub fn pop(&mut self) -> Option<SourceCheckpoint> {
        let checkpoint = self.items.pop_back()?;
        self.bytes -= checkpoint.label.len() + checkpoint.text.len();
        Some(checkpoint)
    }
}

/// Source, accepted compilation, and sounding identities for one editor session.
///
/// Hosts own the editor and the filesystem or browser storage. They submit
/// exact text or byte edits and notify the session only after their operation
/// succeeds. If a compile fails, the previous accepted and sounding revisions
/// remain in place while the current source stays editable.
#[derive(Debug, Default)]
pub struct DocumentSession {
    source: Arc<str>,
    revision: DocumentRevision,
    compiled: Option<CompiledRevision>,
    sounding: Option<DocumentRevision>,
    pending_compile: Option<DocumentRevision>,
    diagnostic: Option<Diagnostic>,
    seen_disk: Option<[u8; 32]>,
    modified: bool,
    conflict: bool,
    history: SourceHistory,
}

impl DocumentSession {
    /// Current source, including any uncompiled edits.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Retain the exact text of this revision without copying it.
    #[must_use]
    pub fn source_handle(&self) -> Arc<str> {
        Arc::clone(&self.source)
    }

    /// Identity of the current source text.
    #[must_use]
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Newest revision whose compiled representation was retained.
    #[must_use]
    pub const fn compiled_revision(&self) -> Option<CompiledRevision> {
        self.compiled
    }

    /// Diagnostic for the current source, if its last compilation failed.
    #[must_use]
    pub const fn diagnostic(&self) -> Option<&Diagnostic> {
        self.diagnostic.as_ref()
    }

    /// Replace the projection of a compile diagnostic for the current source.
    pub fn set_diagnostic(&mut self, revision: DocumentRevision, diagnostic: Option<Diagnostic>) {
        if revision == self.revision {
            self.diagnostic = diagnostic;
        }
    }

    /// Last-notified revision committed by the renderer.
    #[must_use]
    pub const fn sounding_revision(&self) -> Option<DocumentRevision> {
        self.sounding
    }

    /// Whether the source has been edited since the last load or save.
    #[must_use]
    pub const fn modified(&self) -> bool {
        self.modified
    }

    /// Whether an external write conflicts with unsaved source.
    #[must_use]
    pub const fn has_disk_conflict(&self) -> bool {
        self.conflict
    }

    /// Install source loaded by the host and establish the optional disk baseline.
    pub fn load(
        &mut self,
        text: impl Into<Arc<str>>,
        disk_source: Option<&str>,
    ) -> Result<DocumentRevision, DocumentError> {
        let revision = self.install(text.into(), false)?;
        self.seen_disk = disk_source.map(Self::fingerprint);
        self.conflict = false;
        Ok(revision)
    }

    /// Atomically replace the source against an explicit revision.
    pub fn replace(
        &mut self,
        expected: DocumentRevision,
        text: impl Into<Arc<str>>,
    ) -> Result<DocumentRevision, DocumentError> {
        self.check_revision(expected)?;
        let text = text.into();
        if self.source == text {
            return Ok(self.revision);
        }
        self.install(text, true)
    }

    /// Apply non-overlapping byte edits relative to the same base revision.
    pub fn apply_edits(
        &mut self,
        expected: DocumentRevision,
        edits: &[DocumentEdit<'_>],
    ) -> Result<DocumentRevision, DocumentError> {
        self.check_revision(expected)?;
        if edits.len() > MAX_SOURCE_EDITS {
            return Err(DocumentError::TooManyEdits);
        }
        if edits.is_empty() {
            return Ok(self.revision);
        }
        let mut ordered: Vec<_> = edits.iter().collect();
        ordered.sort_by_key(|edit| edit.range.start);
        let mut previous: Option<&Range<usize>> = None;
        let mut removed = 0_usize;
        let mut inserted = 0_usize;
        for edit in &ordered {
            let range = &edit.range;
            if self.source.get(range.clone()).is_none() {
                return Err(DocumentError::InvalidRange {
                    start: range.start,
                    end: range.end,
                });
            }
            if previous.is_some_and(|last| range.start < last.end || range.start == last.start) {
                return Err(DocumentError::OverlappingEdits(range.start));
            }
            removed += range.len();
            inserted = inserted.saturating_add(edit.replacement.len());
            previous = Some(range);
        }
        let result_len = (self.source.len() - removed).saturating_add(inserted);
        if result_len > MAX_SOURCE_BYTES {
            return Err(DocumentError::SourceTooLarge);
        }
        let mut result = String::with_capacity(result_len);
        let mut cursor = 0;
        for edit in ordered {
            result.push_str(&self.source[cursor..edit.range.start]);
            result.push_str(edit.replacement);
            cursor = edit.range.end;
        }
        result.push_str(&self.source[cursor..]);
        self.replace(expected, result)
    }

    /// Request the latest source for compilation and supersede any prior request.
    pub fn request_compile(&mut self) -> DocumentRevision {
        self.pending_compile = Some(self.revision);
        self.revision
    }

    /// Accept a compile result only if it still belongs to the requested source.
    ///
    /// Pass false after a compile error to retain the last valid revision.
    pub fn finish_compile(
        &mut self,
        revision: DocumentRevision,
        succeeded: bool,
    ) -> Option<CompiledRevision> {
        if !self.is_compile_pending(revision) {
            return None;
        }
        self.pending_compile = None;
        if !succeeded {
            return None;
        }
        let compiled = CompiledRevision(revision);
        self.compiled = Some(compiled);
        self.diagnostic = None;
        Some(compiled)
    }

    pub(crate) fn is_compile_pending(&self, revision: DocumentRevision) -> bool {
        self.pending_compile == Some(revision) && self.revision == revision
    }

    /// Record a renderer commit once it reaches the sounding transport.
    pub fn mark_sounding(&mut self, compiled_revision: CompiledRevision) -> bool {
        let revision = compiled_revision.document();
        if self
            .compiled
            .is_none_or(|compiled| revision > compiled.document())
            || self.sounding.is_some_and(|sounding| revision < sounding)
        {
            return false;
        }
        self.sounding = Some(revision);
        true
    }

    /// Remove the sounding projection when the renderer shuts down.
    pub fn clear_sounding(&mut self) {
        self.sounding = None;
    }

    /// Establish the initial disk fingerprint when enabling a file watcher.
    pub fn watch_baseline(&mut self, disk_source: &str) {
        self.seen_disk
            .get_or_insert_with(|| Self::fingerprint(disk_source));
    }

    /// Whether a disk fingerprint is already available.
    #[must_use]
    pub const fn has_disk_baseline(&self) -> bool {
        self.seen_disk.is_some()
    }

    /// Clear the conflict while leaving source and sound intact.
    pub fn clear_disk_conflict(&mut self) {
        self.conflict = false;
    }

    /// Compare an exact disk observation with the retained fingerprint.
    ///
    /// The host supplies the text it shows in the editor. For example, a
    /// line-based editor can normalize line endings while tracking the exact
    /// bytes it saw on disk.
    pub fn observe_disk(
        &mut self,
        source: &str,
        editor_text: impl Into<Arc<str>>,
    ) -> Result<DiskChange, DocumentError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(DocumentError::SourceTooLarge);
        }
        let fingerprint = Self::fingerprint(source);
        if self.seen_disk == Some(fingerprint) {
            return Ok(DiskChange::Unchanged);
        }
        if self.modified {
            self.seen_disk = Some(fingerprint);
            self.conflict = true;
            return Ok(DiskChange::Conflict);
        }
        let revision = self.install(editor_text.into(), false)?;
        self.seen_disk = Some(fingerprint);
        self.conflict = false;
        Ok(DiskChange::Reloaded(revision))
    }

    /// Mark the current revision saved after the host writes its exact bytes.
    pub fn mark_saved(&mut self, written: DocumentRevision) -> Result<(), DocumentError> {
        self.check_revision(written)?;
        self.seen_disk = Some(Self::fingerprint(&self.source));
        self.modified = false;
        self.conflict = false;
        Ok(())
    }

    /// Borrow the retained checkpoints.
    #[must_use]
    pub const fn history(&self) -> &SourceHistory {
        &self.history
    }

    /// Store a checkpoint of the current source.
    pub fn checkpoint(&mut self, label: impl Into<String>) {
        self.history.checkpoint(label, Arc::clone(&self.source));
    }

    /// Restore the most recent checkpoint as an unsaved revision.
    pub fn restore_checkpoint(&mut self) -> Result<Option<SourceCheckpoint>, DocumentError> {
        let Some(checkpoint) = self.history.items().back() else {
            return Ok(None);
        };
        self.install(Arc::clone(&checkpoint.text), true)?;
        Ok(self.history.pop())
    }

    fn check_revision(&self, expected: DocumentRevision) -> Result<(), DocumentError> {
        if expected != self.revision {
            return Err(DocumentError::Stale {
                expected,
                actual: self.revision,
            });
        }
        Ok(())
    }

    fn install(
        &mut self,
        text: Arc<str>,
        modified: bool,
    ) -> Result<DocumentRevision, DocumentError> {
        if text.len() > MAX_SOURCE_BYTES {
            return Err(DocumentError::SourceTooLarge);
        }
        self.revision = DocumentRevision(
            self.revision
                .get()
                .checked_add(1)
                .ok_or(DocumentError::RevisionExhausted)?,
        );
        self.source = text;
        self.modified = modified;
        self.pending_compile = None;
        self.diagnostic = None;
        Ok(self.revision)
    }

    fn fingerprint(source: &str) -> [u8; 32] {
        Sha256::digest(source.as_bytes()).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_are_relative_to_one_utf8_revision() {
        let mut session = DocumentSession::default();
        let base = session.load("aé b", None).unwrap();
        let good = [
            DocumentEdit {
                range: 4..5,
                replacement: "🦋",
            },
            DocumentEdit {
                range: 1..3,
                replacement: "ø",
            },
        ];
        let revision = session.apply_edits(base, &good).unwrap();
        assert_eq!(session.source(), "aø 🦋");
        assert!(session.modified());
        assert!(matches!(
            session.apply_edits(base, &good),
            Err(DocumentError::Stale { .. })
        ));

        let bad = [DocumentEdit {
            range: 2..3,
            replacement: "e",
        }];
        assert!(matches!(
            session.apply_edits(revision, &bad),
            Err(DocumentError::InvalidRange { .. })
        ));
        let overlap = [
            DocumentEdit {
                range: 0..3,
                replacement: "a",
            },
            DocumentEdit {
                range: 1..3,
                replacement: "b",
            },
        ];
        assert!(matches!(
            session.apply_edits(revision, &overlap),
            Err(DocumentError::OverlappingEdits(1))
        ));
        assert_eq!(session.source(), "aø 🦋");
        assert_eq!(session.revision(), revision);
    }

    #[test]
    fn invalid_revision_keeps_the_previous_compilation_and_sound() {
        let mut session = DocumentSession::default();
        let good = session.load("voice lead = \"60\"", None).unwrap();
        assert_eq!(session.request_compile(), good);
        let compiled = session.finish_compile(good, true).unwrap();
        assert!(session.mark_sounding(compiled));
        let obsolete = session.replace(good, "voice lead = ").unwrap();
        assert_eq!(session.request_compile(), obsolete);
        let current = session.replace(obsolete, "voice lead = [").unwrap();
        assert!(session.finish_compile(obsolete, true).is_none());
        assert_eq!(session.request_compile(), current);
        assert!(session.finish_compile(current, false).is_none());
        assert_eq!(session.compiled_revision(), Some(compiled));
        assert_eq!(session.sounding_revision(), Some(good));
    }

    #[test]
    fn rejected_typed_edit_keeps_the_sounding_revision() {
        let guarded = include_str!("../../../examples/small/voices/guarded_scan.neu");
        let typed = include_str!("../../../examples/small/structure/typed_variations.neu");
        let choices = include_str!("../../../examples/small/structure/phrase_choices.neu");
        let axes = include_str!("../../../examples/small/structure/indexed_tuning.neu");
        let ready = |session: &DocumentSession| {
            neume_dsl::parse(session.source())
                .is_ok_and(|program| neume_dsl::schedule(&program).is_ok())
        };
        for (source, rejected) in [
            (guarded, guarded.replace("level >= 3", "level")),
            (
                typed,
                typed.replace("short_set = 2", "short_set = (?count: Integer)"),
            ),
            (
                choices,
                choices.replace("variant :lift(5)", "variant :lift('fifth')"),
            ),
            (
                axes,
                axes.replacen("Choice.home, :gap", "Choice.home, :ghost", 1),
            ),
        ] {
            assert_ne!(source, rejected, "the fixture edit must change the source");
            let mut session = DocumentSession::default();
            let good = session.load(source, None).unwrap();
            assert_eq!(session.request_compile(), good);
            let compiled = session.finish_compile(good, ready(&session)).unwrap();
            assert!(session.mark_sounding(compiled));

            let bad = session.replace(good, rejected).unwrap();
            assert_eq!(session.request_compile(), bad);
            assert!(!ready(&session));
            assert!(session.finish_compile(bad, false).is_none());
            assert_eq!(session.sounding_revision(), Some(good));
        }
    }

    #[test]
    fn disk_conflict_and_save_keep_the_editor_revision_coherent() {
        let mut session = DocumentSession::default();
        let base = session.load("loaded", Some("loaded")).unwrap();
        session.checkpoint("load");
        let edited = session.replace(base, "local edit").unwrap();
        assert_eq!(
            session.observe_disk("external edit", "external edit"),
            Ok(DiskChange::Conflict)
        );
        assert_eq!(
            session.observe_disk("external edit", "external edit"),
            Ok(DiskChange::Unchanged)
        );
        assert!(session.has_disk_conflict());
        assert_eq!(session.source(), "local edit");
        assert!(session.mark_saved(base).is_err());
        session.mark_saved(edited).unwrap();
        assert!(!session.has_disk_conflict());
        assert!(!session.modified());
        assert!(matches!(
            session.observe_disk("new", "new"),
            Ok(DiskChange::Reloaded(_))
        ));
        assert_eq!(session.source(), "new");
        assert_eq!(session.restore_checkpoint().unwrap().unwrap().label, "load");
        assert_eq!(session.source(), "loaded");
        assert!(session.modified());
    }

    #[test]
    fn an_oversized_edit_or_history_entry_stays_bounded() {
        let mut session = DocumentSession::default();
        let revision = session.load("test", None).unwrap();
        let oversized = "x".repeat(MAX_SOURCE_BYTES + 1);
        let edit = [DocumentEdit {
            range: 0..0,
            replacement: &oversized,
        }];
        assert_eq!(
            session.apply_edits(revision, &edit),
            Err(DocumentError::SourceTooLarge)
        );
        assert_eq!(session.source(), "test");
        assert_eq!(session.revision(), revision);
        let mut history = SourceHistory::default();
        for index in 0..(SOURCE_HISTORY_CAPACITY + 7) {
            history.checkpoint("checkpoint", Arc::from(index.to_string()));
        }
        assert_eq!(history.items().len(), SOURCE_HISTORY_CAPACITY);
        assert_eq!(history.items().front().unwrap().text.as_ref(), "7");
    }
}
