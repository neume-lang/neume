//! Session-view live-performance runtime for neume.
//!
//! `neume-live` layers a session model on top of `neume-rt`:
//!
//! - [`Track`] + [`TrackKind`] + [`Clip`] are the row-and-slot
//!   primitives.
//! - [`Session`] is the full matrix (tracks x scenes) plus mixer
//!   state and global launch quantization.
//! - [`Launcher`] turns "play this clip" requests into
//!   grid-quantized event schedules on the engine.
//! - [`mixer`] provides pure mixing primitives the audio thread
//!   uses each block (volume, pan, sends, mute, solo).
//! - [`from_program`] lifts a parsed `neume_dsl::Program` into a
//!   ready-to-launch session: voices become tracks, sections
//!   become scenes, mini-string patterns become MIDI clips.
//!
//! The runtime is driven by the audio callback owned by
//! `neume_rt::audio_out::AudioSink`. Each block:
//!
//!   1. `transport.advance(frames)` reports the tick window covered.
//!   2. `Launcher::flush(session, engine, now)` schedules any
//!      launches whose grid boundary has passed.
//!   3. `engine.pump_block(frames)` drains the scheduler and routes
//!      events to MIDI / OSC / audio sinks.
//!
//! Audio rendering (clip playback, plugin hosting) happens inside
//! the audio callback's user `block_fn`; this crate provides the
//! mix arithmetic in [`mixer`] but leaves clip → samples decoding
//! to higher-level integrators since sample formats / SRC / warp
//! algorithms are domain-specific.

#![doc(html_root_url = "https://docs.rs/neume-live/0.2.0")]

pub mod anytime_runtime;
pub mod builtin_synth_host;
pub mod clip;
pub mod dsp_effect_host;
pub mod endpoint;
pub mod endpoint_publication;
pub mod from_program;
pub mod hardware_routing;
pub mod kernel_runtime;
pub mod launcher;
pub mod live_plugins;
pub mod mixer;
pub mod monitors;
pub mod osc_input;
pub mod oscquery;
pub mod param_runtime;
pub mod perf_log;
pub mod project;
pub mod routing;
pub mod runtime;
pub mod session;
pub mod state_transfer;
pub mod stems;
pub mod swap;
pub mod track;
pub mod undo;

pub use anytime_runtime::{AnytimeRuntimeError, AnytimeVoice};
pub use clip::Clip;
pub use endpoint::{
    EndpointAdapterError, EndpointOwnerFacts, EndpointProjectionError, NamedTypedBus,
    PluginParameterOwner, ResolvedDeviceOwner, project_endpoint_namespace, write_endpoint,
    write_endpoint_in_namespace,
};
pub use endpoint_publication::{EndpointPublication, EndpointPublicationError, EndpointRevision};
pub use from_program::{FromProgramError, from_program, from_program_with_scheduler};
pub use hardware_routing::{
    HardwareRoutingError, ResolvedHardwareInputBus, ResolvedHardwareInputMap,
    ResolvedHardwareOutputMap, ResolvedHardwareOutputRoute, has_explicit_channel_map,
    resolve_hardware_input_map, resolve_hardware_output_map,
};
pub use kernel_runtime::RuntimeKernel;
pub use launcher::LauncherStateTransferReport;
pub use launcher::{AudioClipEvent, LaunchError, LaunchOutcome, Launcher};
pub use live_plugins::{Diagnostic as PluginDiagnostic, LivePlugins};
pub use mixer::{any_solo, db_to_gain, mix_block, pan_law};
pub use monitors::{
    DEFAULT_AUDIO_RING_SAMPLES, DEFAULT_MIDI_RING_EVENTS, MonitorEvent, MonitorReaders,
    MonitorTaps, pair as monitor_pair, pair_with_capacity as monitor_pair_with_capacity,
    resolve_event_source,
};
pub use osc_input::{
    OscControlInput, OscControlInputConfig, OscControlInputError, OscControlInputSnapshot,
};
pub use oscquery::{
    OscQueryAuthorization, OscQueryDocumentError, OscQueryLimits, OscQueryMdnsConfig,
    OscQueryMdnsError, OscQueryOpenError, OscQueryServer, OscQueryServerConfig,
    OscQueryServerSnapshot,
};
pub use param_runtime::{Evaluator as ParamEvaluator, LfoShape, ParamMapping, ParamRuntimeError};
pub use perf_log::{
    AdapterLifecyclePhase, AudioClockEvidence, AudioClockEvidencePhase, BoundedLog,
    DEFAULT_PERFORMANCE_LOG_BYTE_LIMIT, DEFAULT_PERFORMANCE_LOG_ENTRY_LIMIT, EvidenceEntry,
    LiveEvidenceEvent, LogEntry, LogHeader, LoggedCommand, PerfLogError, PerformanceLog,
    ReplayResult, ReplayedAdapterState, ReplayedRevision, ReplayedRevisionStatus,
    RevisionClassification, RevisionId, RevisionQueueAction, TransferDecisionEvidence,
    TransferReportEvidence,
};
pub use project::{
    ApplyDiagnostic as ProjectApplyDiagnostic, AudioTakeState, ClickState, GroupState,
    MAX_PROJECT_FILE_BYTES, PluginStateDiagnostic, Project, ProjectError, ProjectPluginState,
    ProjectPluginStateFormat, TakeLoadDiagnostic, TrackPluginParams, sha256_hex,
};
pub use routing::{
    MixDown, MixDownRuntimeProjectionReport, MixDownRuntimeStateProjection,
    MixDownStateTransferReport,
};
pub use runtime::{
    ActiveRampSnapshot, Command, FinishedRecording, LiveAudioBlock, LiveAudioOutputTap,
    LiveRuntime, PreparedSessionLoad, RuntimeDegradationReason, RuntimeDiagnostic,
    RuntimeDiagnosticBatch, RuntimeDiagnosticHealth, RuntimeDiagnosticRecord,
    RuntimeEndpointIdentity, RuntimeError, RuntimeFallback, RuntimeGuiOperation, RuntimeGuiOutcome,
    RuntimeOptions, RuntimePluginFailure, RuntimeSnapshot, RuntimeStartupStage,
    SessionLoadAdmissionError, SessionLoadPrepareError, SessionLoadReceipt, SessionLoadReport,
    SessionLoadRestartReason, SessionLoadStatus, SessionRouteError,
};
pub use session::{
    ArrangementSection, AudioCaptureRoute, DeviceBinding, InputRoute, InputSource, LaunchQuantize,
    MidiClockSessionConfig, PerformanceRoute, Scene, Session, SessionTempoMap, SessionTempoPoint,
    SessionTempoRamp,
};
pub use state_transfer::{
    AuthoredFingerprint, AuthoredPluginFormat, AuthoredState, EffectImplementation,
    ManualLiveState, ManualOverrideField, ManualOverrideProvenance, ParameterMappingIdentity,
    ParameterMappingState, PluginInstanceFingerprint, PluginInstanceIdentity,
    PluginParameterIdentity, PluginParameterTransfer, PreparedStateTransfer, StateIdentityKind,
    StateTransferCandidate, StateTransferEntry, StateTransferError, StateTransferOutcome,
    StateTransferReason, StateTransferReport, StateTransferSide, StateTransferSource,
    StateTransferSubject, prepare_state_transfer,
};
pub use stems::{
    OfflineStemRender, RenderedStem, StemDestination, StemError, StemManifest, StemManifestEntry,
    StemRecombinationContract, StemRecombinationLimit, StemRecombinationRole, StemRequest,
    StemSelection, StemSource, StemStage,
};
pub use swap::{
    LiveRevisionClassification, LiveRevisionPercentiles, LiveRevisionPhaseDurations,
    LiveRevisionPhaseSummary, LiveRevisionTiming, LiveRevisionTimingSnapshot,
    LiveRevisionTimingSummary, ScheduleDelta, SwapPolicy, VoiceDelta, diff as diff_schedules,
};
pub use track::{SendMode, SendSlot, Track, TrackKind};
pub use undo::{
    DEFAULT_CAPACITY as UNDO_DEFAULT_CAPACITY, EditRecord, LauncherTrackState,
    ParamMappingSnapshot, UndoManager, UndoableCommand, VisibilityCommand,
};
