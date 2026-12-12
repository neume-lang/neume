//! Bounded source reads and UTF-8 edits for application clients.

use std::sync::Arc;

use neume_dsl::diagnostic::Diagnostic;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::document::{
    CompiledRevision, DocumentEdit, DocumentError, DocumentRevision, DocumentSession,
    MAX_SOURCE_EDITS,
};

/// Maximum source text returned by one document query.
pub const MAX_DOCUMENT_READ_BYTES: usize = 64 * 1024;
/// Maximum UTF-8 byte length of a source label.
pub const MAX_SOURCE_LABEL_BYTES: usize = 4096;

/// One replacement relative to an unmodified UTF-8 source revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationSourceEdit {
    /// Start byte, inclusive.
    pub start: usize,
    /// End byte, exclusive. Identical offsets insert at this position.
    pub end: usize,
    /// Text inserted in place of the range.
    pub replacement: String,
}

/// Which retained source text a client wants to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationSourceKind {
    /// Current editor source, including edits that failed to compile.
    Draft,
    /// Latest successfully compiled source.
    Compiled,
    /// Last source accepted at a runtime callback boundary.
    Sounding,
}

/// Metadata for one exact source text held by the application.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationSourceVersion {
    /// Monotonic document revision independent of application commands.
    pub document_revision: u64,
    /// Source path or editor label.
    pub label: String,
    /// SHA-256 of the exact UTF-8 bytes.
    pub source_sha256: String,
    /// Length of the source in UTF-8 bytes.
    pub byte_len: usize,
}

/// Source-local compile diagnostic coordinates for the current draft.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationDraftDiagnostic {
    /// Stable diagnostic code from the compiler.
    pub code: String,
    /// Source byte position when known.
    pub byte: Option<usize>,
    /// One-based line when known.
    pub row: Option<usize>,
    /// One-based byte column when known.
    pub col: Option<usize>,
}

/// Bounded view of the source identities the application currently retains.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationDocumentSnapshot {
    /// Application revision for subsequent command envelopes.
    pub revision: u64,
    /// Current editable source.
    pub draft: Option<ApplicationSourceVersion>,
    /// Last source that passed compilation, including an admitted candidate.
    pub compiled: Option<ApplicationSourceVersion>,
    /// Last source the runtime committed.
    pub sounding: Option<ApplicationSourceVersion>,
    /// Callback-reported runtime revision for the sounding source.
    pub sounding_runtime_revision: Option<u64>,
    /// Whether the current draft changed after the last explicit load.
    pub modified: bool,
    /// Current source diagnostic location, when the compiler supplied one.
    pub diagnostic: Option<ApplicationDraftDiagnostic>,
}

/// Read an exact slice of one retained source version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationDocumentRead {
    /// Retained source to read.
    pub source: ApplicationSourceKind,
    /// Exact document revision from the document snapshot.
    pub document_revision: u64,
    /// Requested starting byte, which must be a UTF-8 boundary.
    pub offset: usize,
    /// Maximum bytes to return, from 4 through [`MAX_DOCUMENT_READ_BYTES`].
    pub limit_bytes: usize,
}

/// Bounded UTF-8 response for one pinned source read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationDocumentChunk {
    /// Retained source that was read.
    pub source: ApplicationSourceKind,
    /// Exact revision used by this read.
    pub document_revision: u64,
    /// Starting byte of `text`.
    pub offset: usize,
    /// Continuation byte, absent at end of source.
    pub next_offset: Option<usize>,
    /// Exact UTF-8 source text in this chunk.
    pub text: String,
}

/// Revisioned draft, compiled text, and callback-confirmed sounding text.
#[derive(Debug, Default)]
pub struct ApplicationDocument {
    session: DocumentSession,
    draft: Option<Arc<RetainedSource>>,
    compiled: Option<Arc<RetainedSource>>,
    queued_playback: Option<(CompiledRevision, Arc<RetainedSource>)>,
    sounding: Option<(Arc<RetainedSource>, u64)>,
}

/// The exact UTF-8 source submitted for compilation.
#[derive(Debug)]
pub struct RetainedSource {
    label: Arc<str>,
    text: Arc<str>,
    digest: String,
    revision: DocumentRevision,
}

impl RetainedSource {
    /// Source label used for diagnostics and imports.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Exact source text of this revision.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// SHA-256 of the exact source bytes.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    fn project(&self) -> ApplicationSourceVersion {
        ApplicationSourceVersion {
            document_revision: self.revision.get(),
            label: self.label.to_string(),
            source_sha256: self.digest.clone(),
            byte_len: self.text.len(),
        }
    }
}

/// Command payloads accepted by the source document owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum DocumentCommand {
    /// Open and compile a complete source document.
    Open {
        /// Source path or editor label used for diagnostics and imports.
        label: String,
        /// Complete UTF-8 source.
        source: String,
    },
    /// Replace the current source draft and compile it.
    Replace {
        /// Exact draft revision that this replacement supersedes.
        expected_document_revision: u64,
        /// Complete UTF-8 source.
        source: String,
    },
    /// Apply a nonoverlapping byte-edit list to one exact draft revision.
    ApplyEdits {
        /// Revision used to prepare every byte range.
        expected_document_revision: u64,
        /// Ranges relative to the unmodified draft.
        edits: Vec<ApplicationSourceEdit>,
    },
}

impl ApplicationDocument {
    /// Apply a source command and start compilation of the resulting revision.
    /// A batch with no changes returns no work.
    pub fn start_compile(
        &mut self,
        change: DocumentCommand,
    ) -> Result<Option<Arc<RetainedSource>>, ApplicationDocumentError> {
        let label = match change {
            DocumentCommand::Open { label, source } => {
                if label.len() > MAX_SOURCE_LABEL_BYTES
                    || label.trim().is_empty()
                    || label.chars().any(char::is_control)
                {
                    return Err(ApplicationDocumentError::InvalidSourceLabel);
                }
                self.session.load(source, None)?;
                Arc::from(label)
            }
            DocumentCommand::Replace {
                expected_document_revision,
                source,
            } => {
                let label = self.draft_label()?;
                let base = self.session.revision();
                check_document_revision(expected_document_revision, base)?;
                self.session.replace(base, source)?;
                label
            }
            DocumentCommand::ApplyEdits {
                expected_document_revision,
                edits,
            } => {
                let label = self.draft_label()?;
                let base = self.session.revision();
                check_document_revision(expected_document_revision, base)?;
                if edits.len() > MAX_SOURCE_EDITS {
                    return Err(DocumentError::TooManyEdits.into());
                }
                let edits = edits
                    .iter()
                    .map(|edit| DocumentEdit {
                        range: edit.start..edit.end,
                        replacement: &edit.replacement,
                    })
                    .collect::<Vec<_>>();
                if self.session.apply_edits(base, &edits)? == base {
                    return Ok(None);
                }
                label
            }
        };
        let revision = self.session.request_compile();
        let text = self.session.source_handle();
        let draft = Arc::new(RetainedSource {
            label,
            digest: sha256(text.as_bytes()),
            text,
            revision,
        });
        self.draft = Some(Arc::clone(&draft));
        Ok(Some(draft))
    }

    fn draft_label(&self) -> Result<Arc<str>, ApplicationDocumentError> {
        self.draft
            .as_ref()
            .map(|draft| Arc::clone(&draft.label))
            .ok_or(ApplicationDocumentError::NoLoadedComposition)
    }

    /// Keep the last compiled and sounding revisions after a failed compilation.
    pub fn reject_compile(&mut self, source: &Arc<RetainedSource>, diagnostic: Option<Diagnostic>) {
        if self.is_current_compile(source) {
            self.session.finish_compile(source.revision, false);
            self.session.set_diagnostic(source.revision, diagnostic);
        }
    }

    /// Retain a successful compilation if it belongs to the pending draft.
    pub fn retain_compiled(
        &mut self,
        source: Arc<RetainedSource>,
    ) -> Result<CompiledRevision, ApplicationDocumentError> {
        if !self.is_current_compile(&source) {
            return Err(ApplicationDocumentError::StateUnavailable);
        }
        let compiled = self
            .session
            .finish_compile(source.revision, true)
            .ok_or(ApplicationDocumentError::StateUnavailable)?;
        self.compiled = Some(source);
        Ok(compiled)
    }

    fn is_current_compile(&self, source: &Arc<RetainedSource>) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| Arc::ptr_eq(draft, source))
            && self.session.is_compile_pending(source.revision)
    }

    /// Record the runtime receipt for the retained compiled source.
    pub fn mark_sounding(
        &mut self,
        compiled: CompiledRevision,
        runtime_revision: u64,
    ) -> Result<(), ApplicationDocumentError> {
        let source = self.compiled_source(compiled)?;
        self.record_sounding(compiled, source, runtime_revision)
    }

    /// Retain the checked source scheduled for a future launch, even if a
    /// different draft is checked before that launch.
    pub fn queue_playback(
        &mut self,
        compiled: CompiledRevision,
    ) -> Result<(), ApplicationDocumentError> {
        self.queued_playback = Some((compiled, self.compiled_source(compiled)?));
        Ok(())
    }

    /// Confirm the queued source only when its scheduled audio starts.
    pub fn confirm_playback(&mut self, revision: u64) -> Result<(), ApplicationDocumentError> {
        let (compiled, source) = self
            .queued_playback
            .as_ref()
            .filter(|(compiled, _)| compiled.document().get() == revision)
            .ok_or(ApplicationDocumentError::StateUnavailable)?;
        self.record_sounding(*compiled, Arc::clone(source), revision)?;
        self.queued_playback = None;
        Ok(())
    }

    /// Clear both the scheduled launch and the currently sounding source.
    pub fn stop_playback(&mut self) {
        self.queued_playback = None;
        self.sounding = None;
        self.session.clear_sounding();
    }

    fn compiled_source(
        &self,
        compiled: CompiledRevision,
    ) -> Result<Arc<RetainedSource>, ApplicationDocumentError> {
        self.compiled
            .as_ref()
            .filter(|source| source.revision == compiled.document())
            .cloned()
            .ok_or(ApplicationDocumentError::StateUnavailable)
    }

    fn record_sounding(
        &mut self,
        compiled: CompiledRevision,
        source: Arc<RetainedSource>,
        runtime_revision: u64,
    ) -> Result<(), ApplicationDocumentError> {
        if !self.session.mark_sounding(compiled) {
            return Err(ApplicationDocumentError::StateUnavailable);
        }
        self.sounding = Some((source, runtime_revision));
        Ok(())
    }

    /// Project the retained source identities and current draft diagnostic.
    #[must_use]
    pub fn snapshot(&self, revision: u64) -> ApplicationDocumentSnapshot {
        ApplicationDocumentSnapshot {
            revision,
            draft: self.draft.as_deref().map(RetainedSource::project),
            compiled: self.compiled.as_deref().map(RetainedSource::project),
            sounding: self.sounding.as_ref().map(|(source, _)| source.project()),
            sounding_runtime_revision: self.sounding.as_ref().map(|(_, runtime)| *runtime),
            modified: self.session.modified(),
            diagnostic: self
                .session
                .diagnostic()
                .map(|diagnostic| ApplicationDraftDiagnostic {
                    code: diagnostic.code.0.to_owned(),
                    byte: diagnostic.byte,
                    row: diagnostic.row,
                    col: diagnostic.col,
                }),
        }
    }

    /// Document revision confirmed by the runtime.
    #[must_use]
    pub fn sounding_revision(&self) -> Option<u64> {
        self.session.sounding_revision().map(DocumentRevision::get)
    }

    /// Read a bounded UTF-8 chunk pinned to one exact retained revision.
    pub fn read(
        &self,
        request: ApplicationDocumentRead,
    ) -> Result<ApplicationDocumentChunk, ApplicationDocumentError> {
        if !(4..=MAX_DOCUMENT_READ_BYTES).contains(&request.limit_bytes) {
            return Err(ApplicationDocumentError::InvalidDocumentReadSize);
        }
        let source = match request.source {
            ApplicationSourceKind::Draft => self.draft.as_ref(),
            ApplicationSourceKind::Compiled => self.compiled.as_ref(),
            ApplicationSourceKind::Sounding => self.sounding.as_ref().map(|(source, _)| source),
        }
        .ok_or(ApplicationDocumentError::SourceVersionUnavailable(
            request.source,
        ))?;
        check_document_revision(request.document_revision, source.revision)?;
        if !source.text.is_char_boundary(request.offset) {
            return Err(DocumentError::InvalidRange {
                start: request.offset,
                end: request.offset,
            }
            .into());
        }
        let mut end = (request.offset + request.limit_bytes).min(source.text.len());
        while !source.text.is_char_boundary(end) {
            end -= 1;
        }
        Ok(ApplicationDocumentChunk {
            source: request.source,
            document_revision: request.document_revision,
            offset: request.offset,
            next_offset: (end < source.text.len()).then_some(end),
            text: source.text[request.offset..end].to_owned(),
        })
    }
}

fn check_document_revision(
    expected: u64,
    current: DocumentRevision,
) -> Result<(), ApplicationDocumentError> {
    if current.get() != expected {
        return Err(ApplicationDocumentError::StaleDocumentRevision {
            expected,
            current: current.get(),
        });
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

/// Failure to mutate, compile, or read the application document.
#[derive(Debug, thiserror::Error)]
pub enum ApplicationDocumentError {
    /// Edit requires a source draft identity.
    #[error("no composition is loaded")]
    NoLoadedComposition,
    /// Labels must be bounded and printable for diagnostic and import use.
    #[error(
        "source label must be nonempty, free of control characters, and at most {MAX_SOURCE_LABEL_BYTES} bytes"
    )]
    InvalidSourceLabel,
    /// An edit or pinned text read refers to a different source revision.
    #[error("stale document revision {expected}; retained document revision is {current}")]
    StaleDocumentRevision {
        /// Source revision supplied by the caller.
        expected: u64,
        /// Source revision currently retained for the requested view.
        current: u64,
    },
    /// The shared source owner rejected a document mutation or range.
    #[error(transparent)]
    Document(#[from] DocumentError),
    /// The requested source has not reached the selected lifecycle phase.
    #[error("no source is retained for document view {0:?}")]
    SourceVersionUnavailable(ApplicationSourceKind),
    /// UTF-8 source text reads use a small bounded response.
    #[error("document read limit must be within 4..={MAX_DOCUMENT_READ_BYTES} bytes")]
    InvalidDocumentReadSize,
    /// The requested compile or runtime receipt is no longer current.
    #[error("application state is unavailable")]
    StateUnavailable,
}
