//! Transport-independent live application command, query, and subscription port.
//!
//! The application owns orchestration and optimistic revision preconditions.
//! The composition root, schedule, realization projections, session, endpoint
//! namespace, and runtime snapshot remain values from their existing owners.

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use neume_app::ApplicationCompositionRoot;
use neume_app::document::{CompiledRevision, DocumentError, MAX_SOURCE_BYTES, MAX_SOURCE_EDITS};
use neume_bus::{EndpointNamespace, EndpointPath, EndpointValue};
use neume_core::Ticks;
use neume_dsl::diagnostic::Diagnostic;
use neume_dsl::lifecycle::{HookPhase, HookPlan};
use neume_dsl::{Program, Schedule};
use neume_live::{
    EndpointOwnerFacts, EndpointPublication, EndpointPublicationError, LivePlugins, LiveRuntime,
    NamedTypedBus, PluginParameterOwner, ResolvedDeviceOwner, RuntimeSnapshot, Session,
    SessionLoadReceipt, SessionLoadStatus, from_program_with_scheduler, project_endpoint_namespace,
    write_endpoint_in_namespace,
};
use neume_realize::{
    DerivationInspectionProjection, OutputProvenance, RealizationResultInspectionProjection,
    project_derivation,
};
use neume_rt::AudioDeviceCatalog;
use neume_structure::{DiagramId, RealizationId};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::protocol::{
    APPLICATION_PROTOCOL_VERSION, ApplicationAudio, ApplicationCapabilities,
    ApplicationChangeRequest, ApplicationChanges, ApplicationCommand, ApplicationCommandEnvelope,
    ApplicationCommandOutcome, ApplicationEventChannel, ApplicationIdentity,
    ApplicationNegotiation, ApplicationPage, ApplicationPageRequest, ApplicationQuery,
    ApplicationQueryEnvelope, ApplicationQueryResult, ApplicationRealization,
    ApplicationSubscriptionRequest, ApplicationSubscriptionUpdate, ApplicationTransport,
    EndpointCommand, MAX_APPLICATION_PAGE_BYTES, MAX_APPLICATION_PAGE_ITEMS, MAX_PROTOCOL_OFFERS,
    ProtocolVersion, RealizationDetailKind, TransportCommand,
};
use neume_app::source_document::{
    ApplicationDocument, ApplicationDocumentError, ApplicationSourceKind, DocumentCommand,
    MAX_DOCUMENT_READ_BYTES, MAX_SOURCE_LABEL_BYTES, RetainedSource,
};

/// Maximum accepted in-memory source size.
pub const MAX_APPLICATION_SOURCE_BYTES: usize = MAX_SOURCE_BYTES;

/// Bounded retention and subscriber configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApplicationPortConfig {
    /// Maximum queued deltas retained independently for each subscriber.
    pub subscription_capacity: usize,
    /// Maximum recent deltas retained for catch-up queries.
    pub retained_delta_capacity: usize,
    /// Maximum simultaneously registered subscribers.
    pub maximum_subscribers: usize,
}

impl Default for ApplicationPortConfig {
    fn default() -> Self {
        Self {
            subscription_capacity: 64,
            retained_delta_capacity: 256,
            maximum_subscribers: 64,
        }
    }
}

impl ApplicationPortConfig {
    fn validate(self) -> Result<Self, ApplicationError> {
        if self.subscription_capacity == 0
            || self.retained_delta_capacity == 0
            || self.maximum_subscribers == 0
        {
            return Err(ApplicationError::InvalidConfiguration);
        }
        Ok(self)
    }
}

/// Diagnostic severity retained by the application query surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationDiagnosticSeverity {
    /// A committed lifecycle hook reported information.
    Info,
    /// Load completed with a non-fatal warning.
    Warning,
    /// The attempted revision was rejected and last-known-good state remains.
    Error,
}

/// One visible application diagnostic.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationDiagnostic {
    /// Diagnostic severity.
    pub severity: ApplicationDiagnosticSeverity,
    /// Owner or adapter explanation.
    pub message: String,
}

/// Owner-backed inspection of one scheduled structural segment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScheduledOwnerProjection {
    /// Source binding that owns the materialized plan.
    pub binding: String,
    /// Canonical position within that binding.
    pub position: usize,
    /// Binding-relative placement in owner ticks.
    pub offset_ticks: Ticks,
    /// Stable materialization-plan identity.
    pub plan_id: RealizationId,
    /// Existing selected-result projection consumed by CLI and TUI views.
    pub realization: RealizationResultInspectionProjection,
    /// Existing immutable derivation projection in owner order.
    pub derivation: Vec<DerivationInspectionProjection>,
    /// Exact output provenance retained by the owner plan.
    pub output_provenance: Vec<OutputProvenance>,
}

impl ScheduledOwnerProjection {
    /// Canonical selected concrete diagram, also the selected candidate
    /// identity exposed by the existing inspection surfaces.
    #[must_use]
    pub const fn candidate_diagram_id(&self) -> DiagramId {
        self.realization.diagram_id
    }
}

/// Reason one application revision differs from its predecessor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ApplicationDeltaKind {
    /// A complete source loaded and committed.
    SourceLoaded {
        /// Exact document revision accepted by the callback.
        document_revision: u64,
        /// Digest of the active source.
        source_sha256: String,
    },
    /// An edit compiled and committed over the active source.
    SourceEdited {
        /// Exact document revision accepted by the callback.
        document_revision: u64,
        /// Digest of the active source.
        source_sha256: String,
    },
    /// Transport play was admitted.
    Play,
    /// Transport stop was admitted.
    Stop,
    /// One canonical mapped endpoint write was admitted.
    EndpointWritten {
        /// Owner-derived endpoint identity.
        path: EndpointPath,
    },
    /// Diagnostics changed while last-known-good sound remained active.
    DiagnosticsChanged,
    /// A prepared source was rejected by the runtime before publication.
    SourceCommitRejected {
        /// Exact compiled document rejected by the runtime.
        document_revision: u64,
    },
}

/// Compact version delta retained and delivered to subscribers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationDelta {
    /// Revision required before this change.
    pub previous_revision: u64,
    /// Revision after this change.
    pub revision: u64,
    /// Change classification.
    pub change: ApplicationDeltaKind,
}

/// Observable status of a runtime-owned full reload receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeLoadStatus {
    /// The callback has not reached the commit boundary.
    Pending,
    /// The candidate committed atomically.
    Committed {
        /// Runtime session revision after commit.
        runtime_revision: u64,
    },
    /// The candidate did not become active.
    Rejected {
        /// Stable operator-facing reason.
        reason: String,
    },
}

/// Consumer-owned boundary from the application port into a live runtime.
///
/// `LiveRuntime` is the production implementation. Tests can supply a
/// deterministic implementation without constructing an audio device. The
/// trait exposes high-level operations only and never exposes or serializes
/// the callback command enum.
pub trait ApplicationRuntimeBoundary {
    /// Runtime-owned correlated full-reload receipt.
    type LoadReceipt;

    /// Exact runtime health owner projection.
    fn snapshot(&self) -> RuntimeSnapshot;
    /// Admit transport play without blocking.
    fn try_play(&self) -> bool;
    /// Admit transport stop without blocking.
    fn try_stop(&self) -> bool;
    /// Validate and lower one endpoint write through existing owner methods.
    fn write_endpoint(
        &self,
        namespace: &EndpointNamespace,
        path: &EndpointPath,
        value: &EndpointValue,
    ) -> Result<(), String>;
    /// Prepare and admit one complete session replacement.
    fn admit_session_load(
        &self,
        session: Session,
        plugins: LivePlugins,
    ) -> Result<Self::LoadReceipt, String>;
    /// Poll the runtime-owned load receipt.
    fn load_status(&self, receipt: &Self::LoadReceipt) -> RuntimeLoadStatus;
}

impl ApplicationRuntimeBoundary for LiveRuntime {
    type LoadReceipt = SessionLoadReceipt;

    fn snapshot(&self) -> RuntimeSnapshot {
        self.snapshot()
    }

    fn try_play(&self) -> bool {
        self.try_play()
    }

    fn try_stop(&self) -> bool {
        self.try_stop()
    }

    fn write_endpoint(
        &self,
        namespace: &EndpointNamespace,
        path: &EndpointPath,
        value: &EndpointValue,
    ) -> Result<(), String> {
        write_endpoint_in_namespace(self, namespace, path, value).map_err(|error| error.to_string())
    }

    fn admit_session_load(
        &self,
        session: Session,
        plugins: LivePlugins,
    ) -> Result<Self::LoadReceipt, String> {
        let prepared = self
            .prepare_session_load(session, plugins, None)
            .map_err(|error| error.to_string())?;
        self.commit_session_load(prepared)
            .map_err(|error| error.to_string())
    }

    fn load_status(&self, receipt: &Self::LoadReceipt) -> RuntimeLoadStatus {
        match receipt.status() {
            SessionLoadStatus::Pending => RuntimeLoadStatus::Pending,
            SessionLoadStatus::Committed => RuntimeLoadStatus::Committed {
                runtime_revision: receipt.committed_revision().unwrap_or(0),
            },
            status => RuntimeLoadStatus::Rejected {
                reason: format!("runtime session load ended with {status:?}"),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceChangeKind {
    Load,
    Edit,
}

struct CandidateComposition {
    change: SourceChangeKind,
    source_sha256: String,
    inspection: Vec<ScheduledOwnerProjection>,
    namespace: EndpointNamespace,
    session: Session,
    plugins: LivePlugins,
    diagnostics: Vec<ApplicationDiagnostic>,
    hooks: HookPlan,
}

enum CandidateError {
    Diagnostic(Box<Diagnostic>),
    Other(String),
}

impl CandidateError {
    fn diagnostic(diagnostic: Diagnostic) -> Self {
        Self::Diagnostic(Box::new(diagnostic))
    }
}

struct PendingComposition<L> {
    change: SourceChangeKind,
    source_sha256: String,
    inspection: Vec<ScheduledOwnerProjection>,
    namespace: EndpointNamespace,
    diagnostics: Vec<ApplicationDiagnostic>,
    hooks: HookPlan,
    compiled: CompiledRevision,
    receipt: L,
}

struct ApplicationState<L> {
    revision: u64,
    document: ApplicationDocument,
    inspection: Vec<ScheduledOwnerProjection>,
    diagnostics: Vec<ApplicationDiagnostic>,
    pending: Option<PendingComposition<L>>,
    deltas: VecDeque<ApplicationDelta>,
}

struct SubscriberState {
    sender: SyncSender<ApplicationDelta>,
    report: Arc<SubscriptionReportState>,
}

type SubscriberRegistry = Mutex<BTreeMap<u64, SubscriberState>>;

#[derive(Default)]
struct SubscriptionReportState {
    dropped_updates: AtomicU64,
    disconnected: AtomicBool,
}

/// Bounded subscription health report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubscriptionReport {
    /// Deltas dropped because this subscriber's finite queue was full.
    pub dropped_updates: u64,
    /// Whether the application observed the receiver as disconnected.
    pub disconnected: bool,
}

/// Pull handle for one bounded application subscription.
pub struct ApplicationSubscription {
    id: u64,
    receiver: Receiver<ApplicationDelta>,
    report: Arc<SubscriptionReportState>,
    registry: Weak<SubscriberRegistry>,
}

impl ApplicationSubscription {
    /// Stable process-local subscription identity.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Poll one change without blocking or continuing after a detected gap.
    pub fn next_update(&self) -> ApplicationSubscriptionUpdate {
        let report = self.report();
        if report.dropped_updates > 0 || report.disconnected {
            return ApplicationSubscriptionUpdate::ResyncRequired {
                dropped_updates: report.dropped_updates,
            };
        }
        match self.receiver.try_recv() {
            Ok(delta) => ApplicationSubscriptionUpdate::Change { delta },
            Err(TryRecvError::Empty) => ApplicationSubscriptionUpdate::Pending {},
            Err(TryRecvError::Disconnected) => {
                ApplicationSubscriptionUpdate::ResyncRequired { dropped_updates: 0 }
            }
        }
    }

    /// Observe bounded-queue drops and disconnect detection.
    #[must_use]
    pub fn report(&self) -> SubscriptionReport {
        SubscriptionReport {
            dropped_updates: self.report.dropped_updates.load(Ordering::Acquire),
            disconnected: self.report.disconnected.load(Ordering::Acquire),
        }
    }
}

impl Drop for ApplicationSubscription {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.upgrade()
            && let Ok(mut subscribers) = registry.lock()
        {
            subscribers.remove(&self.id);
        }
    }
}

/// The single in-process live application command, query, and subscription
/// boundary.
pub struct LiveApplicationPort<R: ApplicationRuntimeBoundary> {
    composition: Arc<ApplicationCompositionRoot>,
    runtime: R,
    audio_catalog: AudioDeviceCatalog,
    endpoint_publication: Arc<EndpointPublication>,
    config: ApplicationPortConfig,
    command_gate: Mutex<()>,
    state: Mutex<ApplicationState<R::LoadReceipt>>,
    subscribers: Arc<SubscriberRegistry>,
    next_subscriber_id: AtomicU64,
}

impl<R: ApplicationRuntimeBoundary> LiveApplicationPort<R> {
    /// Attach the application port to one runtime and one endpoint
    /// publication. The runtime is expected to begin in an idle session; the
    /// first document open command installs the first composition.
    pub fn new(
        composition: Arc<ApplicationCompositionRoot>,
        runtime: R,
        audio_catalog: AudioDeviceCatalog,
        endpoint_publication: Arc<EndpointPublication>,
        config: ApplicationPortConfig,
    ) -> Result<Self, ApplicationError> {
        let config = config.validate()?;
        Ok(Self {
            composition,
            runtime,
            audio_catalog,
            endpoint_publication,
            config,
            command_gate: Mutex::new(()),
            state: Mutex::new(ApplicationState {
                revision: 0,
                document: ApplicationDocument::default(),
                inspection: Vec::new(),
                diagnostics: Vec::new(),
                pending: None,
                deltas: VecDeque::with_capacity(config.retained_delta_capacity),
            }),
            subscribers: Arc::new(Mutex::new(BTreeMap::new())),
            next_subscriber_id: AtomicU64::new(1),
        })
    }

    /// Borrow the concrete runtime boundary selected by the host.
    #[must_use]
    pub const fn runtime(&self) -> &R {
        &self.runtime
    }

    /// Negotiate the highest supported offered version and report its capabilities.
    pub fn negotiate(
        &self,
        offered: &[ProtocolVersion],
    ) -> Result<ApplicationNegotiation, ApplicationError> {
        if offered.len() > MAX_PROTOCOL_OFFERS {
            return Err(ApplicationError::InvalidNegotiationOffer);
        }
        if !offered.contains(&APPLICATION_PROTOCOL_VERSION) {
            return Err(ApplicationError::UnsupportedProtocolVersion);
        }
        Ok(ApplicationNegotiation {
            version: APPLICATION_PROTOCOL_VERSION,
            capabilities: self.capabilities(),
        })
    }

    /// Report actual user-facing operations and finite queue limits.
    #[must_use]
    pub fn capabilities(&self) -> ApplicationCapabilities {
        ApplicationCapabilities {
            families: crate::protocol::capability_families(),
            channels: vec![ApplicationEventChannel::Application],
            subscription_capacity: self.config.subscription_capacity,
            retained_delta_capacity: self.config.retained_delta_capacity,
            maximum_page_items: MAX_APPLICATION_PAGE_ITEMS,
            maximum_page_bytes: MAX_APPLICATION_PAGE_BYTES,
            maximum_source_bytes: MAX_SOURCE_BYTES,
            maximum_source_edits: MAX_SOURCE_EDITS,
            maximum_document_read_bytes: MAX_DOCUMENT_READ_BYTES,
        }
    }

    /// Execute one revision-checked command against its owning subsystem.
    pub fn execute(
        &self,
        envelope: ApplicationCommandEnvelope,
    ) -> Result<ApplicationCommandOutcome, ApplicationError> {
        Self::require_version(envelope.version)?;
        let _gate = self.lock_gate()?;
        self.refresh_pending_locked()?;
        {
            let state = self.lock_state()?;
            if envelope.expected_application_revision != state.revision {
                return Err(ApplicationError::StaleRevision {
                    expected: envelope.expected_application_revision,
                    current: state.revision,
                });
            }
            if state.pending.is_some() {
                return Err(ApplicationError::LoadPending {
                    revision: state.revision,
                });
            }
            next_revision(state.revision)?;
        }

        let change = match envelope.command {
            ApplicationCommand::Document(command) => return self.admit_source(command),
            ApplicationCommand::Transport(TransportCommand::Play {}) => {
                if !self.runtime.try_play() {
                    return Err(ApplicationError::RuntimeSaturated);
                }
                ApplicationDeltaKind::Play
            }
            ApplicationCommand::Transport(TransportCommand::Stop {}) => {
                if !self.runtime.try_stop() {
                    return Err(ApplicationError::RuntimeSaturated);
                }
                ApplicationDeltaKind::Stop
            }
            ApplicationCommand::Endpoint(EndpointCommand::Write {
                expected_endpoint_revision,
                path,
                value,
            }) => {
                let publication = self.endpoint_publication.snapshot();
                check_endpoint_revision(expected_endpoint_revision, publication.revision())?;
                check_page_item(&path)?;
                self.runtime
                    .write_endpoint(publication.namespace(), &path, &value)
                    .map_err(ApplicationError::Runtime)?;
                ApplicationDeltaKind::EndpointWritten { path }
            }
        };
        let revision = self.commit_delta(change)?;
        Ok(ApplicationCommandOutcome::Applied { revision })
    }

    /// Poll a pending runtime receipt and publish a terminal application
    /// revision if the callback has completed it.
    pub fn refresh(&self) -> Result<Option<ApplicationDelta>, ApplicationError> {
        let _gate = self.lock_gate()?;
        self.refresh_pending_locked()
    }

    /// Read one bounded projection at the selected owner's revision.
    pub fn query(
        &self,
        envelope: ApplicationQueryEnvelope,
    ) -> Result<ApplicationQueryResult, ApplicationError> {
        Self::require_version(envelope.version)?;
        let _gate = self.lock_gate()?;
        self.refresh_pending_locked()?;
        let state = self.lock_state()?;
        match envelope.query {
            ApplicationQuery::Application => {
                let packages = self.composition.packages();
                Ok(ApplicationQueryResult::Application(ApplicationIdentity {
                    revision: state.revision,
                    endpoint_revision: self.endpoint_publication.snapshot().revision(),
                    registry: packages.id().as_str().to_owned(),
                    registry_revision: packages.revision(),
                }))
            }
            ApplicationQuery::Document => Ok(ApplicationQueryResult::Document(Box::new(
                state.document.snapshot(state.revision),
            ))),
            ApplicationQuery::DocumentText(read) => Ok(ApplicationQueryResult::DocumentText(
                state.document.read(read)?,
            )),
            ApplicationQuery::Transport => {
                let snapshot = self.runtime.snapshot();
                Ok(ApplicationQueryResult::Transport(ApplicationTransport {
                    revision: state.revision,
                    playing: snapshot.playing,
                    tick: snapshot.transport_tick,
                    bpm: snapshot.bpm.is_finite().then_some(snapshot.bpm),
                }))
            }
            ApplicationQuery::Audio => {
                let snapshot = self.runtime.snapshot();
                Ok(ApplicationQueryResult::Audio(ApplicationAudio {
                    block_count: snapshot.block_count,
                    dropouts: snapshot.audio_dropouts,
                    stereo_peak: [snapshot.peak_l, snapshot.peak_r]
                        .map(|peak| peak.is_finite().then_some(peak)),
                    cpu_load: snapshot
                        .audio_cpu_load
                        .is_finite()
                        .then_some(snapshot.audio_cpu_load),
                }))
            }
            ApplicationQuery::Endpoints(page) => {
                let publication = self.endpoint_publication.snapshot();
                check_endpoint_revision(page.expected_revision, publication.revision())?;
                Ok(ApplicationQueryResult::Endpoints(owner_page(
                    publication.namespace().endpoints(),
                    page,
                    Clone::clone,
                )?))
            }
            ApplicationQuery::Diagnostics(page) => {
                if page.expected_revision != state.revision {
                    return Err(ApplicationError::StaleRevision {
                        expected: page.expected_revision,
                        current: state.revision,
                    });
                }
                Ok(ApplicationQueryResult::Diagnostics(owner_page(
                    &state.diagnostics,
                    page,
                    Clone::clone,
                )?))
            }
            ApplicationQuery::Realizations(page) => {
                check_sounding_revision(&state.document, page.expected_revision)?;
                Ok(ApplicationQueryResult::Realizations(owner_page(
                    &state.inspection,
                    page,
                    |item| ApplicationRealization {
                        binding: item.binding.clone(),
                        position: item.position,
                        offset_ticks: item.offset_ticks,
                        plan_id: item.plan_id,
                        realization: item.realization.clone(),
                    },
                )?))
            }
            ApplicationQuery::RealizationDetails(request) => {
                check_sounding_revision(&state.document, request.page.expected_revision)?;
                let item = state.inspection.get(request.realization_index).ok_or(
                    ApplicationError::UnknownRealization(request.realization_index),
                )?;
                match request.kind {
                    RealizationDetailKind::Derivation => {
                        Ok(ApplicationQueryResult::RealizationDerivation(owner_page(
                            &item.derivation,
                            request.page,
                            Clone::clone,
                        )?))
                    }
                    RealizationDetailKind::Provenance => {
                        Ok(ApplicationQueryResult::RealizationProvenance(owner_page(
                            &item.output_provenance,
                            request.page,
                            Clone::clone,
                        )?))
                    }
                }
            }
            ApplicationQuery::Changes(request) => Ok(ApplicationQueryResult::Changes(
                read_changes(&state, request)?,
            )),
        }
    }

    /// Register one bounded subscriber and seed it with retained deltas.
    pub fn subscribe(
        &self,
        request: ApplicationSubscriptionRequest,
    ) -> Result<ApplicationSubscription, ApplicationError> {
        Self::require_version(request.version)?;
        let _gate = self.lock_gate()?;
        self.refresh_pending_locked()?;
        let retained = {
            let state = self.lock_state()?;
            match request.channel {
                ApplicationEventChannel::Application => {
                    retained_deltas_after(&state, request.after_revision)?
                }
            }
        };
        if retained.len() > self.config.subscription_capacity {
            return Err(ApplicationError::SubscriptionBacklogTooLarge {
                available: retained.len(),
                capacity: self.config.subscription_capacity,
            });
        }
        let mut subscribers = self
            .subscribers
            .lock()
            .map_err(|_| ApplicationError::StateUnavailable)?;
        if subscribers.len() >= self.config.maximum_subscribers {
            return Err(ApplicationError::SubscriberLimit {
                limit: self.config.maximum_subscribers,
            });
        }
        let id = self
            .next_subscriber_id
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| ApplicationError::RevisionExhausted)?;
        let (sender, receiver) = sync_channel(self.config.subscription_capacity);
        for delta in retained {
            sender
                .try_send(delta)
                .expect("retained count was checked against subscriber capacity");
        }
        let report = Arc::new(SubscriptionReportState::default());
        subscribers.insert(
            id,
            SubscriberState {
                sender,
                report: Arc::clone(&report),
            },
        );
        Ok(ApplicationSubscription {
            id,
            receiver,
            report,
            registry: Arc::downgrade(&self.subscribers),
        })
    }

    /// Remove one process-local subscriber and release its bounded queue slot.
    pub fn unsubscribe(
        &self,
        request: crate::ApplicationSubscriptionId,
    ) -> Result<bool, ApplicationError> {
        Self::require_version(request.version)?;
        Ok(self
            .subscribers
            .lock()
            .map_err(|_| ApplicationError::StateUnavailable)?
            .remove(&request.subscription_id)
            .is_some())
    }

    fn admit_source(
        &self,
        command: DocumentCommand,
    ) -> Result<ApplicationCommandOutcome, ApplicationError> {
        let change = if matches!(&command, DocumentCommand::Open { .. }) {
            SourceChangeKind::Load
        } else {
            SourceChangeKind::Edit
        };
        let whole_source = !matches!(&command, DocumentCommand::ApplyEdits { .. });
        let draft = self
            .lock_state()?
            .document
            .start_compile(command)
            .map_err(ApplicationError::from);
        let draft = match draft {
            Ok(Some(draft)) => draft,
            Ok(None) => {
                return Ok(ApplicationCommandOutcome::Applied {
                    revision: self.lock_state()?.revision,
                });
            }
            Err(
                error @ (ApplicationError::InvalidSourceLabel
                | ApplicationError::Document(DocumentError::SourceTooLarge)),
            ) if whole_source => {
                let diagnostic = error.to_string();
                let revision = self.publish_diagnostic(
                    ApplicationDiagnosticSeverity::Error,
                    diagnostic.clone(),
                    ApplicationDeltaKind::DiagnosticsChanged,
                )?;
                return Err(ApplicationError::SourceRejected {
                    revision,
                    diagnostic,
                });
            }
            Err(error) => return Err(error),
        };
        let candidate = match self.compile_candidate(change, &draft) {
            Ok(candidate) => candidate,
            Err(error) => {
                let (message, source_diagnostic) = match error {
                    CandidateError::Diagnostic(diagnostic) => {
                        (diagnostic.render(), Some(*diagnostic))
                    }
                    CandidateError::Other(message) => (message, None),
                };
                self.lock_state()?
                    .document
                    .reject_compile(&draft, source_diagnostic);
                let revision = self.publish_diagnostic(
                    ApplicationDiagnosticSeverity::Error,
                    message.clone(),
                    ApplicationDeltaKind::DiagnosticsChanged,
                )?;
                return Err(ApplicationError::SourceRejected {
                    revision,
                    diagnostic: message,
                });
            }
        };
        let compiled = self.lock_state()?.document.retain_compiled(draft)?;
        let receipt = match self
            .runtime
            .admit_session_load(candidate.session, candidate.plugins)
        {
            Ok(receipt) => receipt,
            Err(reason) => {
                let revision = self.publish_diagnostic(
                    ApplicationDiagnosticSeverity::Error,
                    reason.clone(),
                    ApplicationDeltaKind::SourceCommitRejected {
                        document_revision: compiled.document().get(),
                    },
                )?;
                return Err(ApplicationError::SourceRejected {
                    revision,
                    diagnostic: reason,
                });
            }
        };
        {
            let mut state = self.lock_state()?;
            state.pending = Some(PendingComposition {
                change: candidate.change,
                source_sha256: candidate.source_sha256,
                inspection: candidate.inspection,
                namespace: candidate.namespace,
                diagnostics: candidate.diagnostics,
                hooks: candidate.hooks,
                compiled,
                receipt,
            });
        }
        if let Some(delta) = self.refresh_pending_locked()? {
            Ok(ApplicationCommandOutcome::Applied {
                revision: delta.revision,
            })
        } else {
            Ok(ApplicationCommandOutcome::Pending {
                revision: self.lock_state()?.revision,
                document_revision: compiled.document().get(),
            })
        }
    }

    fn compile_candidate(
        &self,
        change: SourceChangeKind,
        draft: &RetainedSource,
    ) -> Result<CandidateComposition, CandidateError> {
        let label = draft.label();
        let source = draft.text();
        let parsed = neume_dsl::parse(source).map_err(|error| {
            CandidateError::diagnostic(Diagnostic::from_walk_error(&error, source, label))
        })?;
        let base = Path::new(label).parent().unwrap_or_else(|| Path::new("."));
        let program = neume_dsl::resolver::resolve_imports(&parsed, base)
            .map_err(|error| CandidateError::Other(format!("import resolution failed: {error}")))?;
        let traced = self
            .composition
            .schedule_traced(&program)
            .map_err(|error| {
                CandidateError::diagnostic(Diagnostic::from_schedule_error(
                    &error,
                    Some(&program),
                    source,
                    label,
                ))
            })?;
        let schedule = traced.schedule;
        let mut session = from_program_with_scheduler(&program, label, |_| Ok(schedule.clone()))
            .map_err(|error| CandidateError::Other(error.to_string()))?;
        let phases = match change {
            SourceChangeKind::Load => &[HookPhase::Compile, HookPhase::Load][..],
            SourceChangeKind::Edit => &[HookPhase::Compile][..],
        };
        let hooks = HookPlan::stage(&program, phases).map_err(|error| {
            CandidateError::diagnostic(Diagnostic::from_hook_error(&error, source, label))
        })?;
        let plugins = neume_live::live_plugins::from_program(&program, &mut session);
        let diagnostics = plugins
            .diagnostics
            .iter()
            .map(|diagnostic| ApplicationDiagnostic {
                severity: ApplicationDiagnosticSeverity::Warning,
                message: diagnostic.summary(),
            })
            .collect();
        let namespace =
            project_candidate_namespace(&session, &plugins, &program, &self.audio_catalog)
                .map_err(|error| CandidateError::Other(error.to_string()))?;
        let inspection = project_schedule(&schedule);
        Ok(CandidateComposition {
            change,
            source_sha256: draft.digest().to_owned(),
            inspection,
            namespace,
            session,
            plugins,
            diagnostics,
            hooks,
        })
    }

    fn refresh_pending_locked(&self) -> Result<Option<ApplicationDelta>, ApplicationError> {
        let status = {
            let state = self.lock_state()?;
            state
                .pending
                .as_ref()
                .map(|pending| self.runtime.load_status(&pending.receipt))
        };
        let Some(status) = status else {
            return Ok(None);
        };
        match status {
            RuntimeLoadStatus::Pending => Ok(None),
            RuntimeLoadStatus::Committed { runtime_revision } => {
                let (delta, namespace) = {
                    let mut state = self.lock_state()?;
                    let pending = state
                        .pending
                        .take()
                        .expect("polled pending receipt remains installed");
                    let previous_revision = state.revision;
                    let revision = next_revision(state.revision)?;
                    state
                        .document
                        .mark_sounding(pending.compiled, runtime_revision)?;
                    state.revision = revision;
                    let document_revision = pending.compiled.document().get();
                    let change = match pending.change {
                        SourceChangeKind::Load => ApplicationDeltaKind::SourceLoaded {
                            document_revision,
                            source_sha256: pending.source_sha256,
                        },
                        SourceChangeKind::Edit => ApplicationDeltaKind::SourceEdited {
                            document_revision,
                            source_sha256: pending.source_sha256,
                        },
                    };
                    state.inspection = pending.inspection;
                    state.diagnostics = pending.diagnostics;
                    pending.hooks.emit(|phase, message| {
                        state.diagnostics.push(ApplicationDiagnostic {
                            severity: ApplicationDiagnosticSeverity::Info,
                            message: format!("{phase}: {message}"),
                        });
                    });
                    let delta = ApplicationDelta {
                        previous_revision,
                        revision: state.revision,
                        change,
                    };
                    retain_delta(&mut state.deltas, delta.clone(), self.config);
                    (delta, pending.namespace)
                };
                let endpoint_revision =
                    next_revision(self.endpoint_publication.snapshot().revision())?;
                self.endpoint_publication
                    .publish(endpoint_revision, namespace)
                    .map_err(ApplicationError::EndpointPublication)?;
                self.broadcast(&delta)?;
                Ok(Some(delta))
            }
            RuntimeLoadStatus::Rejected { reason } => {
                let pending = self
                    .lock_state()?
                    .pending
                    .take()
                    .expect("polled pending receipt remains installed");
                let revision = self.publish_diagnostic(
                    ApplicationDiagnosticSeverity::Error,
                    reason,
                    ApplicationDeltaKind::SourceCommitRejected {
                        document_revision: pending.compiled.document().get(),
                    },
                )?;
                let delta = self
                    .lock_state()?
                    .deltas
                    .back()
                    .cloned()
                    .expect("diagnostic publication retains its delta");
                debug_assert_eq!(revision, delta.revision);
                Ok(Some(delta))
            }
        }
    }

    fn publish_diagnostic(
        &self,
        severity: ApplicationDiagnosticSeverity,
        message: String,
        change: ApplicationDeltaKind,
    ) -> Result<u64, ApplicationError> {
        let delta = {
            let mut state = self.lock_state()?;
            let previous_revision = state.revision;
            state.revision = next_revision(state.revision)?;
            state.diagnostics = vec![ApplicationDiagnostic { severity, message }];
            let delta = ApplicationDelta {
                previous_revision,
                revision: state.revision,
                change,
            };
            retain_delta(&mut state.deltas, delta.clone(), self.config);
            delta
        };
        self.broadcast(&delta)?;
        Ok(delta.revision)
    }

    fn commit_delta(&self, change: ApplicationDeltaKind) -> Result<u64, ApplicationError> {
        let delta = {
            let mut state = self.lock_state()?;
            let previous_revision = state.revision;
            state.revision = next_revision(state.revision)?;
            let delta = ApplicationDelta {
                previous_revision,
                revision: state.revision,
                change,
            };
            retain_delta(&mut state.deltas, delta.clone(), self.config);
            delta
        };
        self.broadcast(&delta)?;
        Ok(delta.revision)
    }

    fn broadcast(&self, delta: &ApplicationDelta) -> Result<(), ApplicationError> {
        let mut subscribers = self
            .subscribers
            .lock()
            .map_err(|_| ApplicationError::StateUnavailable)?;
        subscribers.retain(
            |_, subscriber| match subscriber.sender.try_send(delta.clone()) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) => {
                    subscriber
                        .report
                        .dropped_updates
                        .fetch_add(1, Ordering::Relaxed);
                    true
                }
                Err(TrySendError::Disconnected(_)) => {
                    subscriber
                        .report
                        .disconnected
                        .store(true, Ordering::Release);
                    false
                }
            },
        );
        Ok(())
    }

    pub(crate) fn require_version(version: ProtocolVersion) -> Result<(), ApplicationError> {
        if version == APPLICATION_PROTOCOL_VERSION {
            Ok(())
        } else {
            Err(ApplicationError::UnsupportedProtocolVersion)
        }
    }

    fn lock_gate(&self) -> Result<MutexGuard<'_, ()>, ApplicationError> {
        self.command_gate
            .lock()
            .map_err(|_| ApplicationError::StateUnavailable)
    }

    fn lock_state(
        &self,
    ) -> Result<MutexGuard<'_, ApplicationState<R::LoadReceipt>>, ApplicationError> {
        self.state
            .lock()
            .map_err(|_| ApplicationError::StateUnavailable)
    }
}

fn project_candidate_namespace(
    session: &Session,
    plugins: &LivePlugins,
    program: &Program,
    audio_catalog: &AudioDeviceCatalog,
) -> Result<EndpointNamespace, neume_live::EndpointProjectionError> {
    let parameter_storage = plugins
        .instruments
        .iter()
        .enumerate()
        .filter_map(|(index, plugin)| {
            plugin.as_ref().and_then(|plugin| {
                session
                    .tracks
                    .get(index)
                    .map(|track| (track.name.clone(), plugin.params()))
            })
        })
        .collect::<Vec<_>>();
    let plugin_parameters = parameter_storage
        .iter()
        .map(|(track_name, parameters)| PluginParameterOwner {
            track_name,
            parameters,
        })
        .collect::<Vec<_>>();
    let typed_buses: [NamedTypedBus<'_>; 0] = [];
    let resolved_devices: [ResolvedDeviceOwner<'_>; 0] = [];
    project_endpoint_namespace(&EndpointOwnerFacts {
        session,
        typed_buses: &typed_buses,
        plugin_parameters: &plugin_parameters,
        resolved_devices: &resolved_devices,
        program,
        audio_catalog,
    })
}

/// Project exact owner-backed identities from a package-aware schedule.
#[must_use]
pub fn project_schedule(schedule: &Schedule) -> Vec<ScheduledOwnerProjection> {
    schedule
        .materializations
        .iter()
        .flat_map(|(binding, materialization)| {
            materialization
                .segments()
                .iter()
                .enumerate()
                .map(move |(position, segment)| {
                    let plan = segment.plan();
                    let realization = plan.realization();
                    ScheduledOwnerProjection {
                        binding: binding.clone(),
                        position,
                        offset_ticks: segment.offset_ticks(),
                        plan_id: plan.id(),
                        realization: RealizationResultInspectionProjection::from(realization),
                        derivation: project_derivation(realization),
                        output_provenance: plan.provenance().to_vec(),
                    }
                })
        })
        .collect()
}

fn retained_deltas_after<L>(
    state: &ApplicationState<L>,
    after_revision: u64,
) -> Result<Vec<ApplicationDelta>, ApplicationError> {
    check_change_predecessor(state, after_revision)?;
    Ok(state
        .deltas
        .iter()
        .filter(|delta| delta.revision > after_revision)
        .cloned()
        .collect())
}

fn check_change_predecessor<L>(
    state: &ApplicationState<L>,
    after_revision: u64,
) -> Result<(), ApplicationError> {
    if after_revision > state.revision {
        return Err(ApplicationError::FutureRevision {
            requested: after_revision,
            current: state.revision,
        });
    }
    if let Some(oldest) = state.deltas.front()
        && after_revision < oldest.previous_revision
    {
        return Err(ApplicationError::DeltaGap {
            requested: after_revision,
            oldest_available: oldest.previous_revision,
            current: state.revision,
        });
    }
    Ok(())
}

fn read_changes<L>(
    state: &ApplicationState<L>,
    request: ApplicationChangeRequest,
) -> Result<ApplicationChanges, ApplicationError> {
    check_page_limit(request.limit)?;
    match request.channel {
        ApplicationEventChannel::Application => {}
    }
    match check_change_predecessor(state, request.after_revision) {
        Err(ApplicationError::DeltaGap {
            oldest_available,
            current,
            ..
        }) => Ok(ApplicationChanges::ResyncRequired {
            current_revision: current,
            oldest_available,
        }),
        Err(error) => Err(error),
        Ok(()) => Ok(ApplicationChanges::Available {
            current_revision: state.revision,
            changes: bounded_records(
                state
                    .deltas
                    .iter()
                    .filter(|delta| delta.revision > request.after_revision)
                    .cloned(),
                request.limit,
            )?,
        }),
    }
}

fn check_endpoint_revision(expected: u64, current: u64) -> Result<(), ApplicationError> {
    if expected != current {
        return Err(ApplicationError::StaleEndpointRevision { expected, current });
    }
    Ok(())
}

fn check_sounding_revision(
    document: &ApplicationDocument,
    expected: u64,
) -> Result<(), ApplicationError> {
    let current =
        document
            .sounding_revision()
            .ok_or(ApplicationError::SourceVersionUnavailable(
                ApplicationSourceKind::Sounding,
            ))?;
    if expected != current {
        return Err(ApplicationError::StaleDocumentRevision { expected, current });
    }
    Ok(())
}

fn owner_page<S, T: Serialize>(
    entries: &[S],
    request: ApplicationPageRequest,
    project: impl Fn(&S) -> T,
) -> Result<ApplicationPage<T>, ApplicationError> {
    check_page_limit(request.limit)?;
    let remaining = entries
        .get(request.offset..)
        .ok_or(ApplicationError::InvalidPageOffset {
            offset: request.offset,
            length: entries.len(),
        })?;
    let items = bounded_records(remaining.iter().map(project), request.limit)?;
    let end = request.offset + items.len();
    Ok(ApplicationPage {
        revision: request.expected_revision,
        offset: request.offset,
        next_offset: (end < entries.len()).then_some(end),
        items,
    })
}

fn check_page_limit(limit: usize) -> Result<(), ApplicationError> {
    if !(1..=MAX_APPLICATION_PAGE_ITEMS).contains(&limit) {
        return Err(ApplicationError::InvalidPageLimit);
    }
    Ok(())
}

fn check_page_item<T: Serialize>(record: &T) -> Result<(), ApplicationError> {
    // Leave space for the fixed delta metadata around the endpoint path.
    if record_size(record, MAX_APPLICATION_PAGE_BYTES - 128)?.is_none() {
        return Err(ApplicationError::ProjectionItemTooLarge);
    }
    Ok(())
}

fn bounded_records<T: Serialize>(
    records: impl Iterator<Item = T>,
    limit: usize,
) -> Result<Vec<T>, ApplicationError> {
    let mut result = Vec::new();
    let mut remaining = MAX_APPLICATION_PAGE_BYTES - 2;
    for record in records.take(limit) {
        let separator = usize::from(!result.is_empty());
        let Some(size) = record_size(&record, remaining.saturating_sub(separator))? else {
            if result.is_empty() {
                return Err(ApplicationError::ProjectionItemTooLarge);
            }
            break;
        };
        remaining -= size + separator;
        result.push(record);
    }
    Ok(result)
}

fn record_size<T: Serialize>(record: &T, limit: usize) -> Result<Option<usize>, ApplicationError> {
    let mut budget = EncodedRecordBudget { remaining: limit };
    match serde_json::to_writer(&mut budget, record) {
        Ok(()) => Ok(Some(limit - budget.remaining)),
        Err(error) if error.is_io() => Ok(None),
        Err(_) => Err(ApplicationError::ProjectionEncoding),
    }
}

struct EncodedRecordBudget {
    remaining: usize,
}

impl Write for EncodedRecordBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(io::Error::other(
                "application record exceeds the query byte budget",
            ));
        }
        self.remaining -= bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn retain_delta(
    deltas: &mut VecDeque<ApplicationDelta>,
    delta: ApplicationDelta,
    config: ApplicationPortConfig,
) {
    if deltas.len() == config.retained_delta_capacity {
        deltas.pop_front();
    }
    deltas.push_back(delta);
}

fn next_revision(revision: u64) -> Result<u64, ApplicationError> {
    revision
        .checked_add(1)
        .ok_or(ApplicationError::RevisionExhausted)
}

/// Application boundary failure.
#[derive(Debug, Error)]
pub enum ApplicationError {
    /// A configured finite bound was zero.
    #[error("application port capacities must be greater than zero")]
    InvalidConfiguration,
    /// Client and server have no compatible protocol version.
    #[error("unsupported live application protocol version")]
    UnsupportedProtocolVersion,
    /// A negotiation offer exceeded the finite protocol limit.
    #[error("protocol negotiation accepts at most {MAX_PROTOCOL_OFFERS} offered versions")]
    InvalidNegotiationOffer,
    /// The client wrote against an obsolete application revision.
    #[error("stale application revision {expected}; current revision is {current}")]
    StaleRevision {
        /// Client precondition.
        expected: u64,
        /// Current application revision.
        current: u64,
    },
    /// Another full source replacement is awaiting its callback receipt.
    #[error("a source load is already pending at application revision {revision}")]
    LoadPending {
        /// Current application revision.
        revision: u64,
    },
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
    /// The endpoint namespace changed after the client read its descriptors.
    #[error("stale endpoint revision {expected}; current endpoint revision is {current}")]
    StaleEndpointRevision {
        /// Endpoint revision supplied by the client.
        expected: u64,
        /// Currently published endpoint revision.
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
    /// A record page request exceeded the negotiated limit.
    #[error("page limit must be within 1..={MAX_APPLICATION_PAGE_ITEMS} records")]
    InvalidPageLimit,
    /// The requested index was outside the owner's records.
    #[error("page offset {offset} exceeds the owner length {length}")]
    InvalidPageOffset {
        /// Starting offset supplied by the client.
        offset: usize,
        /// Number of available records.
        length: usize,
    },
    /// A single owner record cannot fit within the bounded query response.
    #[error("a projection record exceeds the {MAX_APPLICATION_PAGE_BYTES}-byte page budget")]
    ProjectionItemTooLarge,
    /// An owner projection could not be encoded for the protocol.
    #[error("owner projection failed to encode")]
    ProjectionEncoding,
    /// The requested realization index is unavailable in the sounding document.
    #[error("no sounding realization at index {0}")]
    UnknownRealization(usize),
    /// Parse, import, schedule, session, plugin, or endpoint preparation failed.
    #[error("source revision {revision} was rejected: {diagnostic}")]
    SourceRejected {
        /// New diagnostic publication revision.
        revision: u64,
        /// Complete diagnostic text.
        diagnostic: String,
    },
    /// The runtime's finite command queue rejected an ordinary mutation.
    #[error("live runtime command queue is saturated")]
    RuntimeSaturated,
    /// The typed runtime boundary rejected an operation.
    #[error("live runtime rejected application operation: {0}")]
    Runtime(String),
    /// A catch-up query requested a revision already evicted from retention.
    #[error(
        "revision {requested} is older than the oldest retained predecessor {oldest_available}"
    )]
    DeltaGap {
        /// Requested predecessor.
        requested: u64,
        /// Oldest predecessor still retained.
        oldest_available: u64,
        /// Current application revision for resynchronization.
        current: u64,
    },
    /// A query named a revision newer than the application.
    #[error("revision {requested} is newer than current revision {current}")]
    FutureRevision {
        /// Requested revision.
        requested: u64,
        /// Current application revision.
        current: u64,
    },
    /// Initial catch-up data would overflow a new subscriber immediately.
    #[error("subscription backlog has {available} deltas, exceeding capacity {capacity}")]
    SubscriptionBacklogTooLarge {
        /// Retained deltas needing delivery.
        available: usize,
        /// Per-subscriber queue capacity.
        capacity: usize,
    },
    /// Subscriber registry is full.
    #[error("application subscriber limit {limit} reached")]
    SubscriberLimit {
        /// Configured maximum.
        limit: usize,
    },
    /// Endpoint projection publication failed.
    #[error(transparent)]
    EndpointPublication(EndpointPublicationError),
    /// A monotonic application counter exhausted `u64`.
    #[error("application revision space is exhausted")]
    RevisionExhausted,
    /// A control-side synchronization primitive was poisoned.
    #[error("live application state is unavailable")]
    StateUnavailable,
}

impl From<ApplicationDocumentError> for ApplicationError {
    fn from(error: ApplicationDocumentError) -> Self {
        match error {
            ApplicationDocumentError::NoLoadedComposition => Self::NoLoadedComposition,
            ApplicationDocumentError::InvalidSourceLabel => Self::InvalidSourceLabel,
            ApplicationDocumentError::StaleDocumentRevision { expected, current } => {
                Self::StaleDocumentRevision { expected, current }
            }
            ApplicationDocumentError::Document(error) => Self::Document(error),
            ApplicationDocumentError::SourceVersionUnavailable(kind) => {
                Self::SourceVersionUnavailable(kind)
            }
            ApplicationDocumentError::InvalidDocumentReadSize => Self::InvalidDocumentReadSize,
            ApplicationDocumentError::StateUnavailable => Self::StateUnavailable,
        }
    }
}

impl ApplicationError {
    /// Stable machine-readable kind used by protocol adapters.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::InvalidConfiguration => "invalid_configuration",
            Self::UnsupportedProtocolVersion => "unsupported_protocol_version",
            Self::InvalidNegotiationOffer => "invalid_negotiation_offer",
            Self::StaleRevision { .. } => "stale_application_revision",
            Self::StaleEndpointRevision { .. } => "stale_endpoint_revision",
            Self::StaleDocumentRevision { .. } | Self::Document(DocumentError::Stale { .. }) => {
                "stale_document_revision"
            }
            Self::LoadPending { .. } => "load_pending",
            Self::NoLoadedComposition => "no_document",
            Self::InvalidSourceLabel => "invalid_source_label",
            Self::Document(DocumentError::TooManyEdits) => "too_many_source_edits",
            Self::Document(DocumentError::SourceTooLarge) => "source_too_large",
            Self::Document(DocumentError::InvalidRange { .. }) => "invalid_source_range",
            Self::Document(DocumentError::OverlappingEdits(_)) => "overlapping_source_edits",
            Self::Document(DocumentError::RevisionExhausted) | Self::RevisionExhausted => {
                "revision_exhausted"
            }
            Self::SourceVersionUnavailable(_) => "source_version_unavailable",
            Self::InvalidDocumentReadSize => "invalid_document_read_size",
            Self::InvalidPageLimit => "invalid_page_limit",
            Self::InvalidPageOffset { .. } => "invalid_page_offset",
            Self::ProjectionItemTooLarge => "projection_item_too_large",
            Self::ProjectionEncoding => "projection_encoding_failed",
            Self::UnknownRealization(_) => "unknown_realization",
            Self::SourceRejected { .. } => "source_rejected",
            Self::RuntimeSaturated => "runtime_saturated",
            Self::Runtime(_) => "runtime_rejected",
            Self::DeltaGap { .. } => "resync_required",
            Self::FutureRevision { .. } => "future_application_revision",
            Self::SubscriptionBacklogTooLarge { .. } => "subscription_backlog_too_large",
            Self::SubscriberLimit { .. } => "subscriber_limit",
            Self::EndpointPublication(_) => "endpoint_publication_failed",
            Self::StateUnavailable => "state_unavailable",
        }
    }

    /// Current endpoint owner revision carried by a stale endpoint error.
    #[must_use]
    pub const fn current_endpoint_revision(&self) -> Option<u64> {
        match self {
            Self::StaleEndpointRevision { current, .. } => Some(*current),
            _ => None,
        }
    }

    /// Current retained source revision carried by stale document errors.
    #[must_use]
    pub const fn current_document_revision(&self) -> Option<u64> {
        match self {
            Self::StaleDocumentRevision { current, .. } => Some(*current),
            Self::Document(DocumentError::Stale { actual, .. }) => Some(actual.get()),
            _ => None,
        }
    }

    /// Current application revision carried by errors that publish or compare
    /// a revision.
    #[must_use]
    pub const fn current_revision(&self) -> Option<u64> {
        match self {
            Self::StaleRevision { current, .. }
            | Self::FutureRevision { current, .. }
            | Self::DeltaGap { current, .. } => Some(*current),
            Self::LoadPending { revision } | Self::SourceRejected { revision, .. } => {
                Some(*revision)
            }
            _ => None,
        }
    }
}
