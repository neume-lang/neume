//! Generation-2 application protocol and its bounded owner projections.

use neume_app::actions::TransportAction;
use neume_bus::{EndpointDescriptor, EndpointPath, EndpointValue};
use neume_core::Ticks;
use neume_realize::{
    DerivationInspectionProjection, OutputProvenance, RealizationResultInspectionProjection,
};
use neume_structure::RealizationId;
use serde::{Deserialize, Serialize};

use crate::{
    ApplicationDelta, ApplicationDiagnostic, ApplicationDocumentChunk, ApplicationDocumentRead,
    ApplicationDocumentSnapshot, DocumentCommand,
};

/// The only supported application protocol generation.
pub const APPLICATION_PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion { major: 2, minor: 0 };
/// Maximum records in one owner page or catch-up response.
pub const MAX_APPLICATION_PAGE_ITEMS: usize = 64;
/// Maximum encoded UTF-8 bytes occupied by the records in one page.
pub const MAX_APPLICATION_PAGE_BYTES: usize = 256 * 1024;
/// Maximum protocol versions accepted in one negotiation offer.
pub const MAX_PROTOCOL_OFFERS: usize = 16;

/// A negotiated major and minor protocol version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolVersion {
    /// Breaking protocol generation.
    pub major: u16,
    /// Additive revision within a major generation.
    pub minor: u16,
}

/// Capability family identifiers advertised before issuing commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationFamily {
    /// Application identity, diagnostics, and change tracking.
    Application,
    /// Source loading, editing, and bounded reads.
    Document,
    /// Runtime transport.
    Transport,
    /// Mapped endpoints.
    Endpoint,
    /// Sessions, tracks, and clip launch.
    Session,
    /// Mixer state and operations.
    Mixer,
    /// Realization inspection and later interactive operations.
    Realization,
    /// Built-in synthesizer authoring.
    BuiltInSynth,
    /// Native plugin management.
    Plugin,
    /// MIDI device and routing management.
    Midi,
    /// In-browser musical input.
    BrowserInput,
    /// Audio metrics and later device operations.
    Audio,
    /// Recording operations.
    Recording,
    /// Persisted project management.
    Project,
    /// Share links and collaborative state.
    Sharing,
    /// Artifact export.
    Export,
}

/// Whether a family can execute operations in this port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationFamilySupport {
    /// Advertised commands and views are active.
    CommandsAndQueries,
    /// The advertised views are active.
    ReadOnly,
    /// This port exposes no operations for the family.
    Unavailable,
}

/// Supported operations and views in one capability family.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationFamilyCapability {
    /// Capability identity.
    pub family: ApplicationFamily,
    /// Current support level.
    pub support: ApplicationFamilySupport,
    /// Wire operation names accepted in the family.
    pub commands: Vec<String>,
    /// Wire views produced by the family.
    pub queries: Vec<String>,
}

pub(crate) fn capability_families() -> Vec<ApplicationFamilyCapability> {
    vec![
        family(
            ApplicationFamily::Application,
            &[],
            &["application", "diagnostics", "changes"],
        ),
        family(
            ApplicationFamily::Document,
            &["open", "replace", "apply_edits"],
            &["document", "document_text"],
        ),
        family(
            ApplicationFamily::Transport,
            &["play", "stop"],
            &["transport"],
        ),
        family(ApplicationFamily::Endpoint, &["write"], &["endpoints"]),
        family(
            ApplicationFamily::Realization,
            &[],
            &["realizations", "realization_details"],
        ),
        family(ApplicationFamily::Audio, &[], &["audio"]),
        family(ApplicationFamily::Session, &[], &[]),
        family(ApplicationFamily::Mixer, &[], &[]),
        family(ApplicationFamily::BuiltInSynth, &[], &[]),
        family(ApplicationFamily::Plugin, &[], &[]),
        family(ApplicationFamily::Midi, &[], &[]),
        family(ApplicationFamily::BrowserInput, &[], &[]),
        family(ApplicationFamily::Recording, &[], &[]),
        family(ApplicationFamily::Project, &[], &[]),
        family(ApplicationFamily::Sharing, &[], &[]),
        family(ApplicationFamily::Export, &[], &[]),
    ]
}

fn family(
    family: ApplicationFamily,
    commands: &[&str],
    queries: &[&str],
) -> ApplicationFamilyCapability {
    let support = if !commands.is_empty() {
        ApplicationFamilySupport::CommandsAndQueries
    } else if !queries.is_empty() {
        ApplicationFamilySupport::ReadOnly
    } else {
        ApplicationFamilySupport::Unavailable
    };
    ApplicationFamilyCapability {
        family,
        support,
        commands: commands.iter().map(|name| (*name).to_owned()).collect(),
        queries: queries.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// Supported generation-2 families, channels, and finite resource limits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationCapabilities {
    /// Native and unavailable capability families for this port.
    pub families: Vec<ApplicationFamilyCapability>,
    /// Event channels offered by the port.
    pub channels: Vec<ApplicationEventChannel>,
    /// Maximum pending delta count per subscription.
    pub subscription_capacity: usize,
    /// Maximum retained catch-up history.
    pub retained_delta_capacity: usize,
    /// Largest bounded query page by record count.
    pub maximum_page_items: usize,
    /// Largest bounded query page by encoded record bytes.
    pub maximum_page_bytes: usize,
    /// Maximum document bytes accepted for authoring.
    pub maximum_source_bytes: usize,
    /// Maximum replacements in one source edit batch.
    pub maximum_source_edits: usize,
    /// Maximum document text bytes returned per chunk.
    pub maximum_document_read_bytes: usize,
}

/// Offered protocol versions in negotiation preference order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationNegotiationRequest {
    /// Versions supported by the client.
    pub versions: Vec<ProtocolVersion>,
}

/// Required protocol selection and exact capabilities of the accepting host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationNegotiation {
    /// The selected protocol version.
    pub version: ProtocolVersion,
    /// Operations and bounds the client can depend on.
    pub capabilities: ApplicationCapabilities,
}

/// One application command family with owner-specific preconditions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "family",
    content = "request",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ApplicationCommand {
    /// Edit or load source through the document owner.
    Document(DocumentCommand),
    /// Admit a transport command through the runtime.
    Transport(TransportCommand),
    /// Write a mapped endpoint through its owner.
    Endpoint(EndpointCommand),
}

/// Runtime transport mutations accepting the envelope's application revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransportCommand {
    /// Admit transport start.
    Play {},
    /// Admit transport stop.
    Stop {},
}

impl From<TransportAction> for TransportCommand {
    fn from(action: TransportAction) -> Self {
        match action {
            TransportAction::Play => Self::Play {},
            TransportAction::Stop => Self::Stop {},
        }
    }
}

/// Mutations against an exact immutable endpoint namespace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum EndpointCommand {
    /// Validate and write an endpoint from the observed namespace.
    Write {
        /// Exact endpoint discovery revision observed by the client.
        expected_endpoint_revision: u64,
        /// Owner-defined path.
        path: EndpointPath,
        /// Value validated against owner metadata.
        value: EndpointValue,
    },
}

/// A command and its required application revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationCommandEnvelope {
    /// Version selected during negotiation.
    pub version: ProtocolVersion,
    /// Exact application revision at command preparation.
    pub expected_application_revision: u64,
    /// Owner-specific command.
    pub command: ApplicationCommand,
}

/// Successful command admission or a source operation awaiting a callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ApplicationCommandOutcome {
    /// The command was accepted at the returned application revision.
    Applied {
        /// Current application revision. Empty edit batches retain it.
        revision: u64,
    },
    /// A prepared document is awaiting its runtime receipt.
    Pending {
        /// Current application revision before receipt settlement.
        revision: u64,
        /// Accepted compiled document revision identifying the pending operation.
        document_revision: u64,
    },
}

/// Owner revision and bounded slice required by a paginated query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationPageRequest {
    /// Revision of the owner selected by the view.
    pub expected_revision: u64,
    /// Starting item index in canonical owner order.
    pub offset: usize,
    /// Record limit from 1 through [`MAX_APPLICATION_PAGE_ITEMS`].
    pub limit: usize,
}

/// Bounded records from one exact owner revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationPage<T> {
    /// Owner revision used to produce the page.
    pub revision: u64,
    /// Starting item index.
    pub offset: usize,
    /// Next item index, absent on the last page.
    pub next_offset: Option<usize>,
    /// Owner records in canonical order.
    pub items: Vec<T>,
}

/// Bounded derivation or provenance table of one realization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RealizationDetailKind {
    /// Derivation evidence in owner order.
    Derivation,
    /// Output provenance in owner order.
    Provenance,
}

/// Select one table of a realization segment by its index and exact source revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealizationDetailRequest {
    /// Index in the realization list for this sounding revision.
    pub realization_index: usize,
    /// Table to project.
    pub kind: RealizationDetailKind,
    /// Page pinned to the sounding document revision.
    pub page: ApplicationPageRequest,
}

/// Select the bounded application change stream for catch-up or subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationEventChannel {
    /// Application command and source receipt publications.
    Application,
}

/// Subscribe to a bounded channel after an exact predecessor revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationSubscriptionRequest {
    /// Chosen protocol version.
    pub version: ProtocolVersion,
    /// Event channel to subscribe to.
    pub channel: ApplicationEventChannel,
    /// Last application revision seen by the client.
    pub after_revision: u64,
}

/// Versioned reference to one subscription on its accepting adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationSubscriptionId {
    /// Chosen protocol version.
    pub version: ProtocolVersion,
    /// Subscription identity from admission.
    pub subscription_id: u64,
}

/// Polling result for one bounded application subscription.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ApplicationSubscriptionUpdate {
    /// One contiguous change.
    Change {
        /// Application change following the prior delivery.
        delta: ApplicationDelta,
    },
    /// The queue is connected and no change is ready.
    Pending {},
    /// Loss or disconnection means the client needs a new baseline.
    ResyncRequired {
        /// Number of updates this subscription could not retain.
        dropped_updates: u64,
    },
}

/// Request a finite catch-up window for one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationChangeRequest {
    /// Event channel being read.
    pub channel: ApplicationEventChannel,
    /// Application revision immediately before the requested changes.
    pub after_revision: u64,
    /// Maximum records from 1 through [`MAX_APPLICATION_PAGE_ITEMS`].
    pub limit: usize,
}

/// Result of catching up from a known application revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ApplicationChanges {
    /// Contiguous retained changes beginning immediately after the requested revision.
    Available {
        /// Current application revision when read.
        current_revision: u64,
        /// Changes in revision order. Continue at the last returned revision.
        changes: Vec<ApplicationDelta>,
    },
    /// The requested predecessor has left bounded retention.
    ResyncRequired {
        /// Current application revision, suitable for a new subscription after rereading views.
        current_revision: u64,
        /// Oldest predecessor still in retention.
        oldest_available: u64,
    },
}

/// Select one bounded owner-backed read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "view",
    content = "request",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ApplicationQuery {
    /// Current application and package registry revisions.
    Application,
    /// Draft, compiled, and sounding source identities.
    Document,
    /// Revision-pinned source text chunk.
    DocumentText(ApplicationDocumentRead),
    /// Runtime transport status.
    Transport,
    /// Runtime audio counters and stereo peak levels.
    Audio,
    /// Immutable endpoint descriptors in canonical path order.
    Endpoints(ApplicationPageRequest),
    /// Latest application diagnostics in publication order.
    Diagnostics(ApplicationPageRequest),
    /// Realization identities from the sounding composition.
    Realizations(ApplicationPageRequest),
    /// Derivation or provenance of one sounding realization.
    RealizationDetails(RealizationDetailRequest),
    /// Bounded application event catch-up window.
    Changes(ApplicationChangeRequest),
}

/// The generation-2 request shared by in-process and wire queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationQueryEnvelope {
    /// Chosen protocol version.
    pub version: ProtocolVersion,
    /// Owner-specific query.
    pub query: ApplicationQuery,
}

/// Exact fixed-size identities at the application boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationIdentity {
    /// Revision required by the next application command.
    pub revision: u64,
    /// Current endpoint namespace revision.
    pub endpoint_revision: u64,
    /// Active package registry lineage.
    pub registry: String,
    /// Frozen revision of this package registry.
    pub registry_revision: u64,
}

/// Fixed-size transport status projected from the runtime owner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationTransport {
    /// Application revision used for play and stop preconditions.
    pub revision: u64,
    /// Whether the engine is playing.
    pub playing: bool,
    /// Runtime transport cursor.
    pub tick: Ticks,
    /// Tempo in BPM when finite.
    pub bpm: Option<f64>,
}

/// Fixed-size audio measurements from the runtime owner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationAudio {
    /// Runtime block count, used to identify the observation.
    pub block_count: usize,
    /// Dropped audio callback blocks since runtime start.
    pub dropouts: u64,
    /// Last left and right peak levels when finite.
    pub stereo_peak: [Option<f32>; 2],
    /// Audio callback CPU fraction when finite.
    pub cpu_load: Option<f32>,
}

/// Identity and position of one owner realization in the sounding schedule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationRealization {
    /// Source binding that owns the realized segment.
    pub binding: String,
    /// Segment position within its binding.
    pub position: usize,
    /// Segment offset in owner ticks.
    pub offset_ticks: Ticks,
    /// Stable identity of the materialization plan.
    pub plan_id: RealizationId,
    /// Owner projection of the selected realization and its concrete diagram.
    pub realization: RealizationResultInspectionProjection,
}

/// Typed result for exactly one owner query.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "view",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ApplicationQueryResult {
    /// Application revision and package identity.
    Application(ApplicationIdentity),
    /// Source document metadata.
    Document(Box<ApplicationDocumentSnapshot>),
    /// One source text chunk.
    DocumentText(ApplicationDocumentChunk),
    /// Transport snapshot.
    Transport(ApplicationTransport),
    /// Bounded audio counters and levels.
    Audio(ApplicationAudio),
    /// Endpoint namespace page.
    Endpoints(ApplicationPage<EndpointDescriptor>),
    /// Ordered application diagnostic page.
    Diagnostics(ApplicationPage<ApplicationDiagnostic>),
    /// Owner realization identities.
    Realizations(ApplicationPage<ApplicationRealization>),
    /// One realization's derivation table.
    RealizationDerivation(ApplicationPage<DerivationInspectionProjection>),
    /// One realization's output provenance table.
    RealizationProvenance(ApplicationPage<OutputProvenance>),
    /// Bounded catch-up or a typed resynchronization instruction.
    Changes(ApplicationChanges),
}
