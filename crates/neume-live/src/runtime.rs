//! Live performance runtime: glues the scheduler, the audio output,
//! the built-in synth, and optional external MIDI ports into one
//! object the host application can drive from the UI thread.
//!
//! Threading model:
//!
//! - **Control thread** (UI / CLI): constructs [`LiveRuntime`], reads
//!   [`LiveRuntime::snapshot`], and pushes [`Command`] values through
//!   an SPSC channel.
//! - **Audio thread** (owned by cpal): the `block_fn` closure
//!   installed by `AudioSink::open` drains commands at the top of
//!   every block, computes the tick window for this block, flushes
//!   the [`Launcher`] queue, pumps the [`Engine`] for dispatched
//!   events, routes each event to either the built-in [`DefaultSynth`]
//!   or an external `MidiSink`, renders the synth into the output
//!   buffer, and publishes [`Metrics`] back to the control thread.
//!
//! Locking model: the audio thread locks the shared [`AudioWorld`]
//! mutex once per block for the whole render, so the control side must
//! not stall while holding it. Control-side telemetry flows back
//! through atomics ([`Metrics`]), and the read-mostly plugin state that
//! the UI polls every frame (parameters, GUI-open flags, MIDI mappings)
//! is read from a lock-free [`WorldSnapshot`] published through an
//! [`arc_swap::ArcSwap`], never from the world lock. The control side
//! still takes the world lock for a handful of brief, bounded
//! operations (device swaps, monitor-tap installs, the count-in read in
//! [`LiveRuntime::play`], the copy-out in [`LiveRuntime::with_world`],
//! and computing command inverses), but each holds it only for a small
//! fixed copy or swap: it never runs an arbitrary caller closure and
//! never performs a slow plugin introspection call while holding it.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{
    AtomicBool, AtomicI64, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crossbeam_channel::{Receiver, SendTimeoutError, Sender, TrySendError, bounded};

use neume_core::{Ease as RtEase, ticks::Ticks};
use neume_devices::{
    DeviceDescriptors, DeviceProfile, DeviceRegistry, RegistryError, resolve_profile,
};
use neume_engine::clip_player::ClipSource;
use neume_engine::effect::EffectSlot;
use neume_engine::mix_topology::GroupError;
use neume_engine::synth::{
    SynthProgramAssignment, SynthProgramPrepareError, dispatch_synth_event_with_kit,
    prepare_default_synth,
};
use neume_engine::tempo_map::{
    RampSegment as RtRampSegment, TempoMap as RtTempoMap, TempoPoint as RtTempoPoint,
};
use neume_engine::{PreparedTempoMap, SchedEvent, Transport};
use neume_rt::{
    AsyncBridgeConsumer, AsyncBridgeProducer, AsyncBridgeSnapshot, AsyncBridgeTelemetry,
    AudioError, AudioFaultKind, AudioInError, AudioInput, AudioInvocationOverrides,
    AudioNegotiationReport, AudioOpenPlan, AudioPlanOpenError, AudioProfile, AudioProfileError,
    AudioRecoveryApproval, AudioRecoveryCompletion, AudioRecoveryCoordinator, AudioRecoveryError,
    AudioRecoveryPermit, AudioRecoveryProbe, AudioRecoveryReport, AudioSink, AudioSourceIntent,
    BlockFn, BlockWindow, CallbackLatencySnapshot, ClockAuthority, ClockDriftMeter,
    ClockDriftSnapshot, ClockOutScheduler, DuplexClockError, DuplexClockMode, DuplexClockPlan,
    Engine, LinkProviderError, LinkSync, LoopRecorder, MidiError, MidiInError, MidiInput,
    MidiInputDrain, MidiInputEvent, MidiInputEventClock, MidiInputMessage, MidiSink, OscSink,
    PluginEvent, PreparedAudioIo, PulseClock, RoundTripCalibration, WindowId, WindowManagerHandle,
    WindowRequest, bounded_async_audio_bridge, ensure_recovery_processing_compatible,
    enumerate_audio_devices, midi_clock::ClockInSnapshot, resolve_and_negotiate,
};
use neume_synth::{DefaultSynth, TuningTable};

use crate::hardware_routing::{
    HardwareRoutingError, ResolvedHardwareInputMap, ResolvedHardwareOutputMap,
    resolve_hardware_input_map, resolve_hardware_output_map,
};
use crate::launcher::{
    Launcher, LauncherStateProjection, LauncherStateTransfer, LauncherStateTransferReport,
    LauncherTransferError, SceneBankOrigin,
};
use crate::live_plugins::{
    LivePluginPrepareError, LivePlugins, ParameterMappingSlot, ParameterMappingTransfer,
};
use crate::monitors::{MonitorEvent, MonitorTaps, resolve_event_source};
use crate::param_runtime::{Evaluator, ParamMapping};
use crate::perf_log::{
    AdapterLifecyclePhase, AudioClockEvidence, AudioClockEvidencePhase, EvidenceEntry,
    LiveEvidenceEvent, LogEntry, LogHeader, LoggedCommand, PerformanceLog, RevisionClassification,
    RevisionCommitEvidence, RevisionId, RevisionQueueAction, SparseCommitStepEvidence,
    SparseTrackCommitEvidence, TransferReportEvidence,
};
use crate::routing::{
    MixDown, MixDownRuntimeStateProjection, MixDownStateTransfer, MixDownStateTransferReport,
    MixDownTransferError,
};
use crate::session::{GestureInput, MidiClockSessionConfig, Session, SessionTempoMap};
use crate::state_transfer::{
    AuthoredState, ManualLiveState, ManualOverrideField, ManualOverrideProvenance,
    PluginInstanceFingerprint, PreparedStateTransfer, StateTransferCandidate, StateTransferError,
    StateTransferReport, StateTransferSource, prepare_state_transfer,
};
use crate::stems::{OfflineStemRender, StemCapture, StemError, StemSelection};
use crate::swap::{LiveRevisionClassification, LiveRevisionTiming, ScheduleDelta, SwapPolicy};
use crate::track::SendMode;
use crate::undo::{
    EditRecord, LauncherTrackState, ParamMappingSnapshot, UndoManager, UndoableCommand,
    VisibilityCommand, inverse_against_session, plugin_mapping_inverse, plugin_param_inverse,
};
use neume_rt::plugin_host::PluginParam;

fn prepare_session_synth(
    session: &Session,
    sample_rate: f32,
) -> Result<DefaultSynth, SynthProgramPrepareError> {
    let programs = session.tracks.iter().filter_map(|track| {
        let rest = track.output.strip_prefix("synth:")?;
        Some(SynthProgramAssignment {
            track: &track.name,
            channel: track.midi_channel,
            preset: rest.split('#').next().unwrap_or(rest),
        })
    });
    prepare_default_synth(sample_rate, session.tuning.as_deref(), programs)
}

/// Errors raised when constructing or driving the live runtime.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    /// Live playback requires an explicit or verified project audio profile.
    #[error("live audio requires `RuntimeOptions::audio_profile`; offline rendering does not")]
    AudioProfileRequired,
    /// Strict profile parsing, resolution, or plan revalidation failed.
    #[error(transparent)]
    AudioProfile(#[from] AudioProfileError),
    /// Physical stream preparation or transactional start failed.
    #[error(transparent)]
    AudioPlanOpen(#[from] AudioPlanOpenError),
    /// cpal failed to open the default output device.
    #[error(transparent)]
    Audio(#[from] AudioError),
    /// cpal failed to open the default input device.
    #[error(transparent)]
    AudioInput(#[from] AudioInError),
    /// Duplex clock policy or bounded bridge construction failed.
    #[error(transparent)]
    AudioClock(#[from] DuplexClockError),
    /// Audio fault recovery was attempted before an exact or explicitly
    /// approved candidate was available.
    #[error(transparent)]
    AudioRecovery(#[from] AudioRecoveryError),
    /// The replacement stream started but did not execute its callback-owned
    /// MIDI cutoff before the bounded control-side deadline.
    #[error(
        "replacement audio callback did not acknowledge its MIDI cutoff within {timeout_ms} ms"
    )]
    AudioRecoveryCallbackTimeout {
        /// Bounded acknowledgement deadline.
        timeout_ms: u64,
    },
    /// An explicit physical channel map did not resolve against session owners.
    #[error(transparent)]
    HardwareRouting(#[from] HardwareRoutingError),
    /// midir failed to open a requested port.
    #[error(transparent)]
    Midi(#[from] MidiError),
    /// midir failed to open a requested input port.
    #[error(transparent)]
    MidiIn(#[from] MidiInError),
    /// A device profile could not be loaded or composed.
    #[error(transparent)]
    DeviceRegistry(#[from] RegistryError),
    /// An offline stem request was invalid or capture was incomplete.
    #[error(transparent)]
    Stem(#[from] StemError),
    /// A plugin sidecar could not be prepared for the negotiated output.
    #[error(transparent)]
    PluginPrepare(#[from] LivePluginPrepareError),
    /// A built-in synth output names an unknown preset.
    #[error(transparent)]
    SynthPrepare(#[from] SynthProgramPrepareError),
    /// Initial authored-state capture rejected an invalid session identity.
    #[error(transparent)]
    StateTransfer(#[from] StateTransferError),
    /// A checked MIDI route does not resolve to a live parameter.
    #[error(transparent)]
    Route(#[from] SessionRouteError),
    /// A resolved device profile has no usable MIDI port role.
    #[error("device profile `{profile}` has no {direction} MIDI port role")]
    DeviceRoute {
        /// Registry key of the resolved profile.
        profile: String,
        /// Required direction (`input` or `output`).
        direction: &'static str,
    },
}

/// Failure to hand a must-deliver [`Command`] to the audio thread.
///
/// The control thread is not real-time, so a must-deliver send blocks
/// briefly against a live audio thread draining the 256-slot channel.
/// It fails only when the audio thread is not draining at all: either
/// the stream faulted ([`DeliveryError::StreamDead`]) or the channel
/// stayed saturated past [`MUST_DELIVER_TIMEOUT`]
/// ([`DeliveryError::ChannelFull`]). Droppable interactive gestures do
/// not use this path; see [`LiveRuntime::nudge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DeliveryError {
    /// The audio output stream faulted (its cpal error callback fired),
    /// so nothing drains the command channel. The command was not
    /// enqueued because it would never take effect.
    #[error("audio output stream is dead; command not delivered")]
    StreamDead,
    /// The command channel stayed full for the whole delivery deadline,
    /// so the command was not enqueued.
    #[error("command channel saturated past the delivery deadline; command dropped")]
    ChannelFull,
}

/// Physical/runtime topology change that cannot be crossed by an in-place
/// full reload. The caller must build a fresh runtime so device ownership is
/// transactional as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionLoadRestartReason {
    /// MIDI input, MIDI clock, or MIDI output-port topology changed.
    MidiTopology,
    /// Required audio input/output intent changed.
    AudioTopology,
    /// OSC remote endpoints or destination identities changed.
    OscTopology,
}

/// Route validation failure found while preparing a candidate session.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionRouteError {
    /// A route names no candidate input source.
    #[error("route source `{0}` does not match a candidate input")]
    UnknownSource(String),
    /// A bus route names no candidate track.
    #[error("route bus target `{0}` does not match a candidate track")]
    UnknownBus(String),
    /// A parameter route names no candidate plugin host.
    #[error("route parameter host `{0}` does not match a candidate plugin track")]
    UnknownParameterHost(String),
    /// A checked route names a parameter the host does not publish.
    #[error("route target `{host}.{name}` does not match a parameter on the host")]
    UnknownMappedParameter {
        /// Parameter host.
        host: String,
        /// Authored parameter name.
        name: String,
    },
    /// A supplied lookup table does not cover every seven-bit MIDI input and state.
    #[error(
        "checked route from `{0}` needs a complete seven-bit lookup and a parameter or scene bank target"
    )]
    InvalidCcMapping(String),
    /// A performance macro route supplied an invalid table or binding.
    #[error("performance macro `{0}` has an invalid route binding")]
    InvalidPerformanceMacro(String),
    /// A scene route uses an out-of-range scene index.
    #[error("route scene index {index} is out of range for {scene_count} candidate scenes")]
    UnknownScene {
        /// Invalid zero-based scene index.
        index: usize,
        /// Candidate scene count.
        scene_count: usize,
    },
    /// A clip route names no candidate track.
    #[error("route clip target track `{0}` does not exist")]
    UnknownClipTrack(String),
    /// A clip route uses an out-of-range scene index.
    #[error("route clip scene index {index} is out of range for {scene_count} candidate scenes")]
    UnknownClipScene {
        /// Invalid zero-based scene index.
        index: usize,
        /// Candidate scene count.
        scene_count: usize,
    },
    /// A command route names no supported callback command.
    #[error("route command `{0}` is not one of play, stop, or rewind")]
    UnknownCommand(String),
}

/// Control-side rejection while building an atomic full-session load.
#[derive(Debug, thiserror::Error)]
pub enum SessionLoadPrepareError {
    /// Device profile resolution failed before any candidate resource opened.
    #[error(transparent)]
    DeviceRegistry(#[from] RegistryError),
    /// A resolved device profile lacks the required MIDI direction.
    #[error("device profile `{profile}` has no {direction} MIDI port role")]
    DeviceRoute {
        /// Resolved profile name.
        profile: String,
        /// Missing direction.
        direction: &'static str,
    },
    /// Pure identity/state planning rejected the candidate.
    #[error(transparent)]
    StateTransfer(#[from] StateTransferError),
    /// Candidate group membership is missing or cyclic.
    #[error(transparent)]
    Group(#[from] GroupError),
    /// Candidate routes do not resolve completely.
    #[error(transparent)]
    Route(#[from] SessionRouteError),
    /// An explicit physical channel map did not resolve against candidate owners.
    #[error(transparent)]
    HardwareRouting(#[from] HardwareRoutingError),
    /// Physical topology differs from the running runtime.
    #[error("session load requires a runtime restart: {0:?}")]
    RestartRequired(SessionLoadRestartReason),
    /// Current launcher projection exceeded its explicitly bounded storage.
    #[error("launcher projection overflowed ({playing} playing, {pending} pending states omitted)")]
    LauncherProjectionOverflow {
        /// Omitted active cells.
        playing: usize,
        /// Omitted queued launches.
        pending: usize,
    },
    /// Current mixer runtime projection exceeded its explicitly bounded
    /// storage.
    #[error("mixer runtime projection overflowed ({active_audio_clips} active clips omitted)")]
    MixDownProjectionOverflow {
        /// Omitted active clip players.
        active_audio_clips: usize,
    },
    /// Launcher transfer identities are ambiguous.
    #[error(transparent)]
    Launcher(#[from] LauncherTransferError),
    /// Mixer transfer identities are ambiguous.
    #[error(transparent)]
    MixDown(#[from] MixDownTransferError),
    /// Candidate plugins could not be activated at the exact device facts.
    #[error(transparent)]
    Plugin(#[from] LivePluginPrepareError),
    /// Candidate built-in synth preparation failed.
    #[error(transparent)]
    Synth(#[from] SynthProgramPrepareError),
    /// An active recording's stable target was removed or structurally changed.
    #[error("active recording track `{track}` is absent or incompatible in the candidate")]
    ActiveRecordingIncompatible {
        /// Stable source track name.
        track: String,
    },
    /// A plugin required for exact reuse is temporarily checked out while its
    /// GUI is attaching.
    #[error("plugin host on track `{track}` is temporarily unavailable during GUI attach")]
    PluginGuiBusy {
        /// Stable track identity.
        track: String,
    },
}

/// Result of the callback's single atomic commit attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SessionLoadStatus {
    /// Command is admitted but has not reached a callback boundary.
    Pending = 0,
    /// Candidate committed in full.
    Committed = 1,
    /// Captured revision or another mutable precondition changed.
    Stale = 2,
    /// Schedule-generation space was exhausted before any state changed.
    ScheduleGenerationExhausted = 3,
    /// The must-deliver channel remained saturated through its deadline.
    AdmissionChannelFull = 4,
    /// The audio stream was already dead, so no callback could commit.
    AdmissionStreamDead = 5,
    /// The admitted owner was dropped during runtime shutdown before a
    /// callback consumed it.
    Cancelled = 6,
}

/// Unified, deterministic preservation and reset report for one complete
/// session reload.
#[derive(Clone, Debug, Default)]
pub struct SessionLoadReport {
    /// Pure authored and manual state decisions.
    pub state: StateTransferReport,
    /// Playing and queued launcher decisions.
    pub launcher: LauncherStateTransferReport,
    /// Stateful mixer effects and active audio-cursor decisions.
    pub mixdown: MixDownStateTransferReport,
}

struct SessionLoadReceiptInner {
    status: AtomicU8,
    expected_revision: u64,
    committed_revision: AtomicU64,
    committed_tick: AtomicI64,
    report: Arc<SessionLoadReport>,
}

impl SessionLoadReceiptInner {
    fn cancel_if_pending(&self) {
        let _ = self.status.compare_exchange(
            SessionLoadStatus::Pending as u8,
            SessionLoadStatus::Cancelled as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

/// Pollable control-side receipt for one admitted full-session load.
#[derive(Clone)]
pub struct SessionLoadReceipt {
    inner: Arc<SessionLoadReceiptInner>,
}

impl std::fmt::Debug for SessionLoadReceipt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionLoadReceipt")
            .field("expected_revision", &self.expected_revision())
            .field("committed_revision", &self.committed_revision())
            .field("status", &self.status())
            .finish()
    }
}

impl SessionLoadReceipt {
    /// Latest commit state published by the audio callback.
    #[must_use]
    pub fn status(&self) -> SessionLoadStatus {
        match self.inner.status.load(Ordering::Acquire) {
            1 => SessionLoadStatus::Committed,
            2 => SessionLoadStatus::Stale,
            3 => SessionLoadStatus::ScheduleGenerationExhausted,
            4 => SessionLoadStatus::AdmissionChannelFull,
            5 => SessionLoadStatus::AdmissionStreamDead,
            6 => SessionLoadStatus::Cancelled,
            _ => SessionLoadStatus::Pending,
        }
    }

    /// Revision captured by control-side preparation.
    #[must_use]
    pub fn expected_revision(&self) -> u64 {
        self.inner.expected_revision
    }

    /// Published revision after a successful commit.
    #[must_use]
    pub fn committed_revision(&self) -> Option<u64> {
        (self.status() == SessionLoadStatus::Committed)
            .then(|| self.inner.committed_revision.load(Ordering::Acquire))
    }

    /// Deterministic preservation/reset matrix prepared before admission.
    #[must_use]
    pub fn report(&self) -> &SessionLoadReport {
        &self.inner.report
    }
}

/// Failed must-deliver admission together with its terminal, correlated
/// receipt. Callers can publish one uniform receipt path without hanging on a
/// command that never reached the callback.
#[derive(Debug, thiserror::Error)]
#[error("session-load admission failed: {source}")]
pub struct SessionLoadAdmissionError {
    /// Must-deliver channel failure.
    pub source: DeliveryError,
    receipt: SessionLoadReceipt,
}

impl SessionLoadAdmissionError {
    /// Terminal receipt carrying the prepared revision and report.
    #[must_use]
    pub fn receipt(&self) -> &SessionLoadReceipt {
        &self.receipt
    }

    /// Consume the error and retain its terminal receipt.
    #[must_use]
    pub fn into_receipt(self) -> SessionLoadReceipt {
        self.receipt
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MidiTopology {
    inputs: Vec<crate::session::InputSource>,
    clocks: Vec<MidiClockSessionConfig>,
    output_ports: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OscTopology {
    remotes: Vec<(String, Vec<String>)>,
}

impl OscTopology {
    fn capture(session: &Session) -> Self {
        let mut remotes = collect_osc_buses(session);
        for (_, destinations) in &mut remotes {
            destinations.sort_unstable();
        }
        remotes.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        Self { remotes }
    }
}

impl MidiTopology {
    fn capture(session: &Session) -> Self {
        Self {
            inputs: session.inputs.clone(),
            clocks: session.midi_clocks.clone(),
            output_ports: derive_midi_ports(session, &[]),
        }
    }
}

/// Deadline for a must-deliver enqueue. A healthy audio thread drains
/// the 256-slot channel every block (a few milliseconds), so this is
/// generous headroom; a control thread that blocks this long is a
/// signal the audio thread has stalled, which the caller then surfaces
/// rather than silently dropping state.
const MUST_DELIVER_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(250);

/// Maximum number of pre-materialized schedule swaps waiting for musical
/// boundaries.
///
/// The storage is reserved when an [`AudioWorld`] is built. Control-side
/// preparation rejects a whole edit when its one or two (crossfade) steps
/// would exceed this bound, so the callback never grows the queue.
const MAX_PENDING_SCHEDULE_SWAPS: usize = 64;

/// Callback-owned overflow storage for values awaiting the teardown worker.
///
/// The callback only appends after checking the reserved capacity. When the
/// worker and this buffer are both saturated, due schedule swaps wait at
/// their boundary and session-load commands are requeued instead of dropping
/// an owning value on the audio thread.
const MAX_DEFERRED_TEARDOWNS: usize = 128;

/// Private command transport envelope. Public application code continues to
/// exchange [`Command`] values; only the runtime boundary attaches receipt
/// ordering needed to reject gap-era work after a stream replacement.
#[derive(Debug)]
struct SequencedCommand {
    sequence: u64,
    command: Command,
}

/// Runtime-owned receipt ordering shared by every command producer.
#[derive(Debug, Default)]
struct CommandAdmissionSequence {
    next_sequence: AtomicU64,
    current_cutoff: AtomicU64,
    discarded_before_report: AtomicUsize,
    observe_discards: AtomicBool,
}

impl CommandAdmissionSequence {
    fn reset_discard_evidence_for_fault(&self) {
        self.observe_discards.store(false, Ordering::Release);
        self.discarded_before_report.store(0, Ordering::Release);
    }

    fn reserve(&self) -> u64 {
        self.next_sequence
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }

    fn begin_replacement_callback(&self) -> u64 {
        self.observe_discards.store(true, Ordering::Release);
        let cutoff = self
            .next_sequence
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.current_cutoff.store(cutoff, Ordering::Release);
        cutoff
    }

    fn is_at_or_before_cutoff(&self, sequence: u64) -> bool {
        let cutoff = self.current_cutoff.load(Ordering::Acquire);
        cutoff != 0 && sequence <= cutoff
    }

    fn note_discarded_before_cutoff(&self) {
        // The counter itself is the evidence linearization authority. It is
        // intentionally incremented without a separate active-state check so
        // a report-side swap cannot race between a boolean load and this
        // increment. A discard is therefore wholly before or wholly after the
        // report horizon.
        self.discarded_before_report.fetch_add(1, Ordering::Relaxed);
    }

    fn take_discarded_before_report(&self) -> usize {
        self.observe_discards.store(false, Ordering::Release);
        self.discarded_before_report.swap(0, Ordering::AcqRel)
    }

    fn finish_replacement_without_report(&self) {
        self.observe_discards.store(false, Ordering::Release);
    }

    #[cfg(test)]
    fn last_reserved(&self) -> u64 {
        self.next_sequence.load(Ordering::Acquire)
    }
}

/// Cloneable producer handle for the private sequenced command channel.
#[derive(Clone, Debug)]
struct CommandSender {
    sender: Sender<SequencedCommand>,
    admission: Arc<CommandAdmissionSequence>,
}

impl CommandSender {
    fn reserve(&self, command: Command) -> SequencedCommand {
        SequencedCommand {
            sequence: self.admission.reserve(),
            command,
        }
    }

    fn try_send(&self, command: Command) -> Result<(), TrySendError<SequencedCommand>> {
        self.try_send_reserved(self.reserve(command))
    }

    fn try_send_reserved(
        &self,
        command: SequencedCommand,
    ) -> Result<(), TrySendError<SequencedCommand>> {
        self.sender.try_send(command)
    }

    fn send_timeout_reserved(
        &self,
        command: SequencedCommand,
        timeout: std::time::Duration,
    ) -> Result<(), SendTimeoutError<SequencedCommand>> {
        self.sender.send_timeout(command, timeout)
    }

    fn len(&self) -> usize {
        self.sender.len()
    }
}

fn command_channel(capacity: usize) -> (CommandSender, Receiver<SequencedCommand>) {
    let (sender, receiver) = bounded(capacity);
    let admission = Arc::new(CommandAdmissionSequence::default());
    (CommandSender { sender, admission }, receiver)
}

/// Core must-deliver decision, factored out of [`LiveRuntime::deliver`]
/// so the delivery contract is unit-testable without opening an audio
/// device. Refuses immediately when the stream is dead, otherwise
/// blocks on `tx` until the deadline. A `Disconnected` channel (every
/// receiver dropped) is treated as a dead stream because, like a
/// faulted callback, nothing will ever drain it.
fn deliver_command<F>(
    tx: &CommandSender,
    stream_failed: F,
    timeout: std::time::Duration,
    cmd: Command,
) -> Result<(), DeliveryError>
where
    F: FnOnce() -> bool,
{
    let command = tx.reserve(cmd);
    if stream_failed() {
        return Err(DeliveryError::StreamDead);
    }
    match tx.send_timeout_reserved(command, timeout) {
        Ok(()) => Ok(()),
        Err(SendTimeoutError::Timeout(_)) => Err(DeliveryError::ChannelFull),
        Err(SendTimeoutError::Disconnected(_)) => Err(DeliveryError::StreamDead),
    }
}

fn try_admit_nudge<F>(tx: &CommandSender, stream_failed: F, cmd: Command) -> bool
where
    F: FnOnce() -> bool,
{
    let command = tx.reserve(cmd);
    !stream_failed() && tx.try_send_reserved(command).is_ok()
}

/// Configuration knobs for [`LiveRuntime::start`].
#[derive(Clone, Debug)]
pub struct RuntimeOptions {
    /// External MIDI ports (substring matches) to open. When empty,
    /// the runtime auto-derives ports from any `midi:<port>` track
    /// outputs in the session.
    pub external_midi_ports: Vec<String>,
    /// `true` to host the built-in [`DefaultSynth`] inside the audio
    /// thread. Disable only if you want a pure-MIDI configuration.
    pub enable_builtin_synth: bool,
    /// Initial transport tempo in BPM. Ignored when zero.
    pub initial_bpm: f64,
    /// `true` to schedule every `Session::arrangement` section at
    /// its declared `start_bar` immediately on start. Default `true`.
    /// Set `false` when the host driver wants to drive the arrangement
    /// manually (e.g. via [`Command::LaunchScene`]).
    pub auto_start_arrangement: bool,
    /// `true` to wrap the arrangement so it loops at
    /// `max(section.end_bar)` bars, measured on the session meter.
    /// Default `false`. Has no effect when the session has no
    /// arrangement.
    pub loop_arrangement: bool,
    /// Strict profile used for physical live audio. Required by
    /// [`LiveRuntime::start`], but ignored by offline render functions.
    pub audio_profile: Option<AudioProfile>,
    /// Explicit highest-precedence per-field audio overrides. Every field is
    /// optional, and no absent field changes profile intent.
    pub audio_overrides: AudioInvocationOverrides,
    /// Capacity of the audio-input ring buffer in frames. Default
    /// `8192`. The cpal input callback drops the oldest samples on
    /// overflow, so larger buffers tolerate longer UI-thread stalls
    /// between `pump`s.
    pub audio_input_buffer_frames: usize,
    /// Extra `(name, port-substring, optional channel)` MIDI inputs
    /// to open alongside any `input ...` declarations in the session.
    /// Used by `neume play --midi-in <port>` to drive a session from
    /// an external controller without editing the source.
    pub extra_midi_inputs: Vec<(String, String, Option<u8>)>,
    /// Extra routes to install at start, on top of `session.routes`.
    /// Used by `neume play --midi-route <expr>` to register one-off
    /// routes from the CLI without editing the source.
    pub extra_midi_routes: Vec<crate::session::InputRoute>,
    /// Optional CLI / TUI override for the master-side MIDI-clock
    /// port. When `Some`, overrides any `@midi-clock master on ...`
    /// declaration in the program.
    pub midi_clock_master: Option<String>,
    /// Optional CLI / TUI override for the slave-side MIDI-clock
    /// port. When `Some`, overrides any `@midi-clock slave on ...`
    /// declaration in the program.
    pub midi_clock_slave: Option<String>,
    /// Directory of device-profile TOML files loaded into this
    /// runtime at startup. A missing directory is treated as an empty
    /// registry. Defaults to `devices/`.
    pub device_profile_dir: PathBuf,
}

impl Default for RuntimeOptions {
    fn default() -> Self {
        Self {
            external_midi_ports: Vec::new(),
            enable_builtin_synth: true,
            initial_bpm: 0.0,
            auto_start_arrangement: true,
            loop_arrangement: false,
            audio_profile: None,
            audio_overrides: AudioInvocationOverrides::default(),
            audio_input_buffer_frames: 8192,
            extra_midi_inputs: Vec::new(),
            extra_midi_routes: Vec::new(),
            midi_clock_master: None,
            midi_clock_slave: None,
            device_profile_dir: PathBuf::from("devices"),
        }
    }
}

/// One live output block supplied to an optional real-time audio tap.
pub struct LiveAudioBlock<'a> {
    window: BlockWindow,
    output: &'a mut [f32],
    render: &'a mut dyn FnMut(&mut [f32]),
    rendered: bool,
}

impl LiveAudioBlock<'_> {
    /// Timing and frame count prepared by the output driver.
    #[must_use]
    pub const fn window(&self) -> BlockWindow {
        self.window
    }

    /// Render once and borrow the interleaved output without copying it.
    /// The channel count follows the live output configuration.
    #[must_use]
    pub fn render(&mut self) -> &[f32] {
        if !self.rendered {
            self.rendered = true;
            (self.render)(self.output);
        }
        self.output
    }
}

/// Optional real-time tap around the existing live output render.
///
/// A tap can capture its own clock immediately before [`LiveAudioBlock::render`]
/// and consume the samples immediately afterward. It must keep bounded work
/// and avoid allocation, blocking, and I/O on the audio callback. The host
/// renders the block itself if the tap has not already done so.
pub type LiveAudioOutputTap = Box<dyn FnMut(&mut LiveAudioBlock<'_>) + Send>;

fn derive_audio_source_intent(session: &Session) -> AudioSourceIntent {
    let cv_channels = session
        .performance_routes
        .iter()
        .flat_map(|route| &route.controls)
        .filter_map(|control| control.cv.map(|cv| cv.channel))
        .max();
    AudioSourceIntent {
        // The live mixdown contract renders interleaved stereo before the
        // device boundary. Mono hardware remains possible only through an
        // explicit channel fallback in the selected profile.
        minimum_output_channels: 2,
        minimum_input_channels: cv_channels.unwrap_or(1),
        // A pre-armed track means recording is part of authored startup
        // intent. Otherwise profile input remains optional and may still be
        // opened for later interactive arming.
        require_input: cv_channels.is_some() || session.tracks.iter().any(|track| track.armed),
        required_roles: neume_rt::AudioChannelRoleRequest::default(),
    }
}

fn resolve_runtime_audio_plan(
    session: &Session,
    options: &RuntimeOptions,
    catalog: &neume_rt::AudioDeviceCatalog,
) -> Result<AudioOpenPlan, RuntimeError> {
    let profile = options
        .audio_profile
        .as_ref()
        .ok_or(RuntimeError::AudioProfileRequired)?;
    let intent = derive_audio_source_intent(session);
    resolve_and_negotiate(&intent, profile, &options.audio_overrides, catalog)
        .map_err(RuntimeError::from)
}

/// One finalised recording emitted by the audio thread when a
/// track is disarmed. The UI thread drains
/// [`LiveRuntime::try_recv_recording`] to pick these up and place
/// each one in the track's first empty clip slot.
#[derive(Debug)]
pub struct FinishedRecording {
    /// Track that was armed when this take was finalised.
    pub track: usize,
    /// Display name (`take <n>`).
    pub name: String,
    /// Finalised audio source. Use
    /// [`crate::Clip::from_audio_source`] to wrap it in a clip.
    pub source: ClipSource,
}

#[derive(Clone, Copy, Debug)]
struct PluginReuse {
    source_track: usize,
    candidate_track: usize,
}

struct PreparedAudioScratch {
    out_buf: Vec<f32>,
    plugin_track_bufs: Vec<Vec<f32>>,
    plugin_event_scratch: Vec<Vec<PluginEvent>>,
    plugin_silent_input: Vec<f32>,
    send_effect_scratch: Vec<f32>,
}

/// Rollback owner for an exactly activated candidate plugin sidecar. Every
/// `?` after activation drops this guard and explicitly ends every host
/// lifecycle. A successful preparation disarms it only when ownership moves
/// into [`PreparedSessionLoad`].
struct CandidatePluginOwner {
    plugins: Option<LivePlugins>,
}

impl CandidatePluginOwner {
    fn new(plugins: LivePlugins) -> Self {
        Self {
            plugins: Some(plugins),
        }
    }

    fn into_inner(mut self) -> LivePlugins {
        self.plugins
            .take()
            .expect("candidate plugin owner is consumed once")
    }
}

impl std::ops::Deref for CandidatePluginOwner {
    type Target = LivePlugins;

    fn deref(&self) -> &Self::Target {
        self.plugins
            .as_ref()
            .expect("candidate plugin owner remains armed")
    }
}

impl std::ops::DerefMut for CandidatePluginOwner {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.plugins
            .as_mut()
            .expect("candidate plugin owner remains armed")
    }
}

impl Drop for CandidatePluginOwner {
    fn drop(&mut self) {
        if let Some(plugins) = self.plugins.as_mut() {
            plugins.deactivate_all();
        }
    }
}

struct SessionLoadSourceSnapshot {
    session: Session,
    authored: AuthoredState,
    plugin_instances: Vec<PluginInstanceFingerprint>,
    parameter_mappings: Vec<crate::state_transfer::ParameterMappingState>,
    parameter_mapping_slots: Vec<(
        crate::state_transfer::ParameterMappingIdentity,
        ParameterMappingSlot,
    )>,
    manual_state: ManualLiveState,
    manual_provenance: ManualOverrideProvenance,
    synth_tunings: [Option<Arc<TuningTable>>; 16],
    launcher_projection: LauncherStateProjection,
    mix_projection: crate::routing::MixDownStateProjection,
    mix_runtime_projection: MixDownRuntimeStateProjection,
    preconditions: SessionLoadPreconditions,
    midi_topology: MidiTopology,
    audio_intent: AudioSourceIntent,
    audio_input_channels: Option<u16>,
    osc_topology: OscTopology,
    plugin_available: Vec<bool>,
    plugin_gui_windows: HashMap<usize, WindowId>,
    extra_routes: Vec<crate::session::InputRoute>,
    world_snapshot: Arc<WorldSnapshot>,
}

#[derive(Clone, Copy, Debug)]
struct SessionLoadPreconditions {
    session_revision: u64,
    state_epoch: u64,
    plugin_generation: u64,
    plugin_gui_epoch: u64,
    launcher_revision: u64,
    active_recording: Option<usize>,
}

/// Single owning candidate produced by full-reload preparation. Every map,
/// host, effect, buffer, and transfer plan is complete before this value can
/// enter [`Command::CommitSessionLoad`].
pub struct PreparedSessionLoad {
    preconditions: SessionLoadPreconditions,
    session: Box<Session>,
    plugins: Box<LivePlugins>,
    synth: Box<Option<DefaultSynth>>,
    launcher: Box<Launcher>,
    launcher_transfer: LauncherStateTransfer,
    mixdown: Box<MixDown>,
    mixdown_transfer: MixDownStateTransfer,
    hardware_output_map: Option<ResolvedHardwareOutputMap>,
    hardware_input_map: Option<ResolvedHardwareInputMap>,
    parameter_mapping_transfer: ParameterMappingTransfer,
    scratch: PreparedAudioScratch,
    plugin_reuse: Vec<PluginReuse>,
    active_recording: Option<usize>,
    authored: AuthoredState,
    manual_provenance: ManualOverrideProvenance,
    tempo: PreparedTempoMap,
    meter: (u32, u32),
    launch_quantize: crate::session::LaunchQuantize,
    click: crate::project::ClickState,
    synth_tuning_ids: [Option<String>; 16],
    world_snapshot: Option<Arc<WorldSnapshot>>,
    retired_world_snapshot: Option<Arc<WorldSnapshot>>,
    plugin_gui_windows: HashMap<usize, WindowId>,
    retained_gui_ids: Vec<WindowId>,
    window_handle: Option<WindowManagerHandle>,
    receipt: Arc<SessionLoadReceiptInner>,
    revision_timing: Option<LiveRevisionTiming>,
    revision_id: Option<RevisionId>,
    evidence_tempo_map: RtTempoMap,
    evidence_launcher: Vec<LauncherTrackState>,
}

impl std::fmt::Debug for PreparedSessionLoad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedSessionLoad")
            .field("preconditions", &self.preconditions)
            .field("session", &self.session.name)
            .field("track_count", &self.session.tracks.len())
            .field("plugin_reuse", &self.plugin_reuse)
            .field("active_recording", &self.active_recording)
            .finish_non_exhaustive()
    }
}

impl PreparedSessionLoad {
    /// Deterministic whole-reload report available before admission. A UI can
    /// inspect this value to explain the pending change, then use the
    /// correlated [`SessionLoadReceipt`] to gate publication on the callback's
    /// terminal result.
    #[must_use]
    pub fn report(&self) -> &SessionLoadReport {
        &self.receipt.report
    }

    /// Active session revision against which this owner was prepared.
    #[must_use]
    pub fn expected_revision(&self) -> u64 {
        self.preconditions.session_revision
    }
}

impl Drop for PreparedSessionLoad {
    fn drop(&mut self) {
        self.receipt.cancel_if_pending();
        self.plugins.deactivate_all();
    }
}

/// Control-thread → audio-thread command.
#[derive(Debug)]
pub enum Command {
    /// Start the transport.
    Play,
    /// Stop the transport without rewinding.
    Stop,
    /// Stop and reset transport to tick 0.
    Rewind,
    /// Stop and move the transport to the start of `bar` (0-indexed).
    /// Re-arms any arrangement scenes whose `[start_bar..end_bar)`
    /// range covers or follows `bar`, so a `Play` after this command
    /// resumes auto-firing the arrangement.
    SeekToBar {
        /// 0-indexed bar number.
        bar: u32,
    },
    /// Stop and move the transport to absolute `tick`. Otherwise
    /// identical to [`Command::SeekToBar`].
    SeekToTick {
        /// Absolute tick position.
        tick: Ticks,
    },
    /// Set BPM. Collapses any active tempo automation map to a constant.
    SetBpm(f64),
    /// Replace the active tempo automation map. Lock-free on the
    /// audio thread (the transport swaps the underlying `ArcSwap`).
    SetTempoMap(RtTempoMap),
    /// Set time signature `(beats_per_bar, beat_unit)`.
    SetMeter {
        /// Beats per bar.
        beats_per_bar: u32,
        /// Beat unit (`4` = quarter, `8` = eighth, etc).
        beat_unit: u32,
    },
    /// Replace the session's launch quantization.
    SetLaunchQuantize(crate::session::LaunchQuantize),
    /// Select which beat authority drives launch quantization.
    SetClockAuthority(ClockAuthority),
    /// Set the phase / launch quantum in quarter-note beats.
    SetClockQuantum(f64),
    /// Schedule a single clip launch.
    LaunchClip {
        /// Track row.
        track: usize,
        /// Scene column.
        scene: usize,
    },
    /// Launch every non-empty cell in a scene column.
    LaunchScene {
        /// Scene column.
        scene: usize,
    },
    /// Stop a track and clear its pending launches.
    StopTrack {
        /// Track row.
        track: usize,
    },
    /// Restore every affected track's prior launcher state, the
    /// positional inverse of a full-scene [`Command::LaunchScene`].
    /// Each captured state relaunches its prior scene when
    /// `playing_scene` is `Some`, or stops the track when `None`.
    RestoreLauncher {
        /// Prior per-track launcher states to restore.
        states: Vec<LauncherTrackState>,
    },
    /// Toggle a track's mute flag. Pending launches on a newly-muted
    /// track are cleared so it stops at the next block boundary.
    ToggleMute {
        /// Track row.
        track: usize,
    },
    /// Toggle a track's solo flag.
    ToggleSolo {
        /// Track row.
        track: usize,
    },
    /// Toggle a track's record-arm flag.
    ToggleArm {
        /// Track row.
        track: usize,
    },
    /// Set a track's mute flag directly. Unlike [`Command::ToggleMute`]
    /// this is idempotent and is used by the project-apply path to
    /// rebuild deterministic state.
    SetMute {
        /// Track row.
        track: usize,
        /// New mute value.
        mute: bool,
    },
    /// Set a track's solo flag directly. See [`Command::SetMute`].
    SetSolo {
        /// Track row.
        track: usize,
        /// New solo value.
        solo: bool,
    },
    /// Set a track's record-arm flag directly. See [`Command::SetMute`].
    /// This does *not* start or stop the loop recorder; only
    /// [`Command::ToggleArm`] manipulates the recorder lifecycle.
    SetArm {
        /// Track row.
        track: usize,
        /// New arm value.
        arm: bool,
    },
    /// Drop every send slot on `track`. Used by the project-apply path
    /// before re-pushing the captured slot list so the result is
    /// independent of the live state.
    ClearSends {
        /// Track row.
        track: usize,
    },
    /// Toggle the most-recently-appended send slot on `track`. Used by
    /// the project-apply path together with [`Command::AddSend`] to
    /// restore a send whose `enabled` flag is `false` without needing
    /// to track its index across the command-channel boundary.
    SetSendEnabledByLast {
        /// Track row.
        track: usize,
        /// New enabled value applied to the last send slot.
        enabled: bool,
    },
    /// Set a track's volume in dB.
    SetVolume {
        /// Track row.
        track: usize,
        /// Volume in dB; `0.0` is unity.
        db: f32,
    },
    /// Set a track's pan, `-1.0` left to `1.0` right.
    SetPan {
        /// Track row.
        track: usize,
        /// Pan value in `[-1.0, 1.0]`.
        pan: f32,
    },
    /// Append a new send slot to a track, routing to `target`. The
    /// new slot is enabled with the given amount and mode.
    AddSend {
        /// Source track index.
        track: usize,
        /// Destination track index (must be `TrackKind::Send`).
        target: usize,
        /// Initial send level in dB.
        amount_db: f32,
        /// Tap point in the source-track signal chain.
        mode: SendMode,
    },
    /// Remove the send slot at `send_index` on `track`. Higher-indexed
    /// sends shift down by one.
    RemoveSend {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
    },
    /// Insert a fully-specified send slot at `send_index` on `track`
    /// (clamped to `sends.len()`), shifting higher-indexed sends up.
    /// Used as the positional inverse of [`Command::RemoveSend`] so an
    /// undone removal restores the slot at its original position with
    /// its `enabled` flag intact.
    InsertSend {
        /// Source track index.
        track: usize,
        /// Position in `Track.sends` to insert at (clamped to len).
        send_index: usize,
        /// Destination track index (must be `TrackKind::Send`).
        target: usize,
        /// Send level in dB.
        amount_db: f32,
        /// Tap point in the source-track signal chain.
        mode: SendMode,
        /// Enabled flag to restore on the inserted slot.
        enabled: bool,
    },
    /// Set the amount of one send slot.
    SetSendAmount {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
        /// New level in dB. `f32::NEG_INFINITY` mutes the slot.
        amount_db: f32,
    },
    /// Toggle Pre/Post tap mode on one send slot.
    SetSendMode {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
        /// New tap-point mode.
        mode: SendMode,
    },
    /// Enable or disable a send slot without losing its stored
    /// amount or mode.
    SetSendEnabled {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
        /// `true` to engage the send; `false` to bypass it.
        enabled: bool,
    },
    /// Append an insert effect slot to a track's pre-fader chain. The
    /// slot carries its full state (name, enabled flag, typed params);
    /// the audio thread rebuilds the track's [`EffectChain`] after the
    /// command drain so the new slot processes on the next block.
    AddEffect {
        /// Track row.
        track: usize,
        /// Fully-specified insert effect slot.
        slot: Box<EffectSlot>,
    },
    /// Remove the insert effect at `index` on `track`. Higher-indexed
    /// slots shift down by one.
    RemoveEffect {
        /// Track row.
        track: usize,
        /// Index into `Track.effects`.
        index: usize,
    },
    /// Enable or disable one insert effect slot without losing its
    /// stored parameters.
    SetEffectEnabled {
        /// Track row.
        track: usize,
        /// Index into `Track.effects`.
        index: usize,
        /// `true` to process the slot; `false` to bypass it.
        enabled: bool,
    },
    /// Drop every insert effect slot on `track`. Used by the
    /// project-apply path before re-pushing the captured chain so the
    /// result is independent of the live state.
    ClearEffects {
        /// Track row.
        track: usize,
    },
    /// Re-assign the synth preset on a MIDI channel.
    SetSynthProgram {
        /// 0-based channel `0..=15`.
        channel: u8,
        /// Preset key (see `neume_synth::presets::names`).
        preset: String,
    },
    /// Re-assign the resolved tuning table on a MIDI channel.
    SetSynthTuning {
        /// 0-based channel `0..=15`.
        channel: u8,
        /// Resolved table, or `None` for ordinary MIDI 12-EDO.
        tuning: Option<Arc<TuningTable>>,
    },
    /// Commit one completely prepared full-session replacement at a callback
    /// boundary. The callback performs no construction or validation beyond
    /// captured scalar preconditions.
    CommitSessionLoad(Box<PreparedSessionLoad>),
    /// Fire an `on cue 'name': body` handler. The runtime
    /// schedules the cue's pre-evaluated pattern at the current
    /// transport tick.
    FireCue {
        /// Cue name (matches the source's `cue 'NAME'`).
        name: String,
    },
    /// Queue a plugin parameter value on `track_idx`. The audio callback
    /// delivers it as a frame-zero [`PluginEvent::ParamValue`] through the
    /// same preallocated event pipeline as automation and scheduled events.
    /// A no-op if the track has no live plugin instrument.
    SetPluginParam {
        /// Track index that owns the plugin host.
        track_idx: usize,
        /// Plugin-stable parameter id.
        param_id: u32,
        /// Plain (non-normalized) parameter value.
        value: f32,
    },
    /// Install (or replace) a compiled parameter mapping on
    /// `(track_idx, param_id)`. The audio thread evaluates the
    /// mapping once per block and emits a `ParamValue` event into the
    /// plugin host's event queue.
    SetPluginParamMapping {
        /// Track index that owns the plugin host.
        track_idx: usize,
        /// Plugin-stable parameter id.
        param_id: u32,
        /// Plain `(min, max)` range used to rescale the evaluator
        /// output.
        range: (f32, f32),
        /// Compiled evaluator (constant / lfo / ramp).
        evaluator: Evaluator,
        /// Human-readable host bus name; kept for diagnostics.
        host_name: String,
        /// Plugin parameter name; kept for diagnostics.
        param_name: String,
    },
    /// Remove the parameter mapping on `(track_idx, param_id)`. A
    /// no-op when nothing is bound.
    RemovePluginParamMapping {
        /// Track index that owns the plugin host.
        track_idx: usize,
        /// Plugin-stable parameter id.
        param_id: u32,
    },
    /// Append a new group to the session. After insertion the audio
    /// thread re-resolves group state on its next block.
    AddGroup {
        /// Group descriptor (members + fader / pan / mute / solo).
        group: Box<crate::session::Group>,
    },
    /// Remove the group at `index`. Higher-indexed groups shift down.
    RemoveGroup {
        /// Group index in `Session.groups`.
        index: usize,
    },
    /// Set the group's fader in dB.
    SetGroupVolume {
        /// Group index.
        index: usize,
        /// New fader in dB.
        db: f32,
    },
    /// Set the group's pan, `-1.0` left to `1.0` right.
    SetGroupPan {
        /// Group index.
        index: usize,
        /// Pan in `[-1, 1]`.
        pan: f32,
    },
    /// Toggle the group's mute flag.
    ToggleGroupMute {
        /// Group index.
        index: usize,
    },
    /// Toggle the group's solo flag.
    ToggleGroupSolo {
        /// Group index.
        index: usize,
    },
    /// Enable or disable the click track / metronome.
    SetClickEnabled(bool),
    /// Set the click volume in dB.
    SetClickVolume(f32),
    /// Set the click regular and accent sine frequencies in Hz.
    SetClickFrequency {
        /// Regular-click frequency in Hz.
        regular: f32,
        /// Accent-click frequency in Hz.
        accent: f32,
    },
    /// Set the 1-based beat index inside a bar that gets the accent
    /// click.
    SetClickAccentOn(u32),
    /// Arm a count-in of the given number of bars for the next play.
    ArmCountIn(u32),
    /// Silence every sounding note without halting the transport: send
    /// note-offs to the built-in synth and arm a soft all-notes-off for
    /// the plugin instruments. The play-head keeps rolling so the
    /// operator can cut a stuck note and continue performing.
    MidiPanic,
}

/// Snapshot of the active tempo ramp (target BPM + ticks remaining).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveRampSnapshot {
    /// BPM at the ramp's endpoint.
    pub target_bpm: f64,
    /// Ticks left until the ramp completes.
    pub ticks_remaining: Ticks,
}

/// Stable identity of an external endpoint that degraded at runtime startup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeEndpointIdentity {
    /// One requested external MIDI output port.
    MidiOutput {
        /// Stable port query supplied by the caller or session.
        requested_port: String,
    },
    /// One named session or invocation MIDI input.
    MidiInput {
        /// Stable logical input name from the session or invocation.
        source: String,
        /// Stable port query supplied by the caller or session.
        requested_port: String,
    },
    /// One requested OSC remote address.
    OscOutput {
        /// Requested remote socket address.
        remote: String,
    },
    /// Master-side MIDI clock output.
    MidiClockOutput {
        /// Stable output port query from the clock configuration.
        requested_port: String,
    },
    /// Slave-side MIDI clock input.
    MidiClockInput {
        /// Stable input port query from the clock configuration.
        requested_port: String,
    },
}

/// Startup phase that could not satisfy an endpoint request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeStartupStage {
    /// Match a requested identity against available endpoints.
    Resolve,
    /// Initialize the operating-system or backend subsystem.
    Initialize,
    /// Open a resolved endpoint.
    Open,
    /// Connect an initialized input endpoint.
    Connect,
}

/// Typed reason for a degraded runtime capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeDegradationReason {
    /// No available endpoint matched the requested stable identity.
    NoMatch,
    /// The required operating-system or backend subsystem was unavailable.
    SubsystemUnavailable,
    /// Opening the requested endpoint failed.
    OpenFailed,
    /// Connecting the requested endpoint failed.
    ConnectFailed,
}

/// Explicit behavior retained after a startup degradation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeFallback {
    /// Route affected note events to the built-in synth.
    BuiltinSynth,
    /// Keep the runtime active while dropping events for this endpoint.
    DropEvents,
    /// Disable the requested optional capability.
    Disabled,
}

/// Plugin GUI operation observed by the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeGuiOperation {
    /// Request creation of a plugin editor window.
    Open,
    /// Attach the plugin editor to its prepared native window.
    Attach,
    /// Close the plugin editor and its native window.
    Close,
}

/// Typed result of a GUI control operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeGuiOutcome {
    /// The plugin editor attached to its prepared native parent successfully.
    Attached,
    /// The plugin editor detached from its native parent successfully.
    Detached,
    /// The runtime was started without a window-manager authority.
    NoWindowManager,
    /// The identified track did not contain the expected plugin instance.
    PluginMissing,
    /// The plugin does not expose an embeddable editor.
    Unsupported,
    /// The plugin host rejected the requested GUI operation.
    HostFailed,
    /// A session replacement invalidated the plugin instance during attach.
    RuntimeReplaced,
    /// The bounded window-manager request channel rejected the request.
    WindowRequestRejected,
}

/// Failure observed while delivering work to a plugin on the audio callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimePluginFailure {
    /// Plugin audio processing failed for one callback block.
    Process,
    /// A block containing at least one parameter event failed to process.
    ParameterDelivery,
    /// A direct parameter command could not enter the preallocated event queue.
    ParameterQueueFull,
}

/// One typed runtime health transition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeDiagnostic {
    /// An external endpoint could not be established and a fallback is active.
    EndpointDegraded {
        /// Requested endpoint identity.
        endpoint: RuntimeEndpointIdentity,
        /// Startup phase that failed.
        stage: RuntimeStartupStage,
        /// Typed cause of the degradation.
        reason: RuntimeDegradationReason,
        /// Runtime behavior retained after the failure.
        fallback: RuntimeFallback,
    },
    /// Result of one plugin GUI control operation.
    GuiControl {
        /// GUI operation being observed.
        operation: RuntimeGuiOperation,
        /// Typed operation result.
        outcome: RuntimeGuiOutcome,
        /// Track that owns the plugin instance.
        track_index: usize,
        /// Session-side plugin generation at the operation boundary.
        plugin_generation: u64,
        /// Native window identity when one had been reserved.
        window_id: Option<WindowId>,
    },
    /// Coalesced failure observed on the audio callback.
    PluginCallback {
        /// Callback failure class.
        failure: RuntimePluginFailure,
        /// Track that owns the plugin instance.
        track_index: usize,
        /// Session-side plugin generation at the failure boundary.
        plugin_generation: u64,
        /// First affected parameter when the failure involved parameter data.
        parameter_id: Option<u32>,
    },
}

/// Runtime-local correlation identity paired with one diagnostic transition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeDiagnosticRecord {
    /// Monotonically allocated runtime-local correlation identity.
    ///
    /// Concurrent producers can be admitted to the queue in a different order
    /// from numeric allocation. Consumers must use batch record order as
    /// admission order and use this value only for correlation.
    pub sequence: u64,
    /// Typed runtime transition.
    pub diagnostic: RuntimeDiagnostic,
}

/// One bounded nonblocking diagnostic drain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeDiagnosticBatch {
    /// Records accepted since the prior drain, in bounded-queue admission order.
    pub records: Vec<RuntimeDiagnosticRecord>,
    /// Fixed queue capacity observed by this drain operation.
    pub capacity: usize,
    /// Queue depth observed immediately before this drain consumed records.
    pub pending_before_drain: usize,
    /// Records rejected by the full queue since the prior drain.
    pub overflowed_since_last_drain: u64,
    /// Repeated callback failures folded into a pending record since the prior drain.
    pub coalesced_since_last_drain: u64,
    /// Cumulative records rejected because the queue was full at this drain.
    pub overflowed_total: u64,
    /// Cumulative repeated callback failures folded into pending records at this drain.
    pub coalesced_total: u64,
}

/// Read-only health of the bounded runtime diagnostic authority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuntimeDiagnosticHealth {
    /// Records currently waiting for the single consumer.
    pub pending: usize,
    /// Fixed queue capacity.
    pub capacity: usize,
    /// Total records rejected because the queue was full.
    pub overflowed_total: u64,
    /// Total repeated callback failures folded into pending records.
    pub coalesced_total: u64,
}

/// Read-only snapshot of runtime telemetry. Fields are sampled
/// independently from the audio thread's atomics so values may be
/// momentarily inconsistent - fine for meters and dashboards.
#[derive(Clone, Debug, Default)]
pub struct RuntimeSnapshot {
    /// `true` while the transport is playing.
    pub playing: bool,
    /// Most recent transport tick.
    pub transport_tick: Ticks,
    /// Most recent BPM.
    pub bpm: f64,
    /// Active tempo ramp, if any.
    pub active_ramp: Option<ActiveRampSnapshot>,
    /// Bounded typed diagnostic queue health.
    pub diagnostics: RuntimeDiagnosticHealth,
    /// Active synth voices (tonal + drum).
    pub voice_count: usize,
    /// Audio peak meter on the left channel.
    pub peak_l: f32,
    /// Audio peak meter on the right channel.
    pub peak_r: f32,
    /// Total audio blocks rendered since start.
    pub block_count: usize,
    /// Audio buffer underruns reported since runtime start.
    pub audio_dropouts: u64,
    /// Smoothed audio-callback CPU load as a fraction in `[0.0, 1.0]`.
    pub audio_cpu_load: f32,
    /// Physical relationship between the active input and output clocks.
    pub audio_clock_mode: DuplexClockMode,
    /// Baseline-relative input clock drift measured against output transport.
    pub audio_clock_drift: Option<ClockDriftSnapshot>,
    /// Bounded bridge state for independent input and output devices.
    pub audio_clock_bridge: Option<AsyncBridgeSnapshot>,
    /// Measured output callback and backend playback latency.
    pub audio_output_latency: CallbackLatencySnapshot,
    /// Measured input callback and backend capture latency when input is open.
    pub audio_input_latency: Option<CallbackLatencySnapshot>,
    /// Latest hardware loopback result supplied by a calibration controller.
    pub audio_round_trip: Option<RoundTripCalibration>,
    /// Whether a fault incident is currently awaiting recovery.
    pub audio_recovery_active: bool,
    /// Last completed structured fault and gap report.
    pub audio_recovery_report: Option<AudioRecoveryReport>,
    /// Prepared schedule-swap steps rejected because the bounded pending
    /// queue was saturated.
    pub schedule_swap_overflow_count: usize,
    /// Arm requests rejected because an explicit input map has no valid bus
    /// for the selected audio track.
    pub recording_input_route_rejections: usize,
    /// Track count at session start.
    pub track_count: usize,
    /// Bit `i` set iff track `i` currently has a playing scene.
    pub tracks_playing: u64,
    /// Master momentary loudness in LUFS (BS.1770-4 / EBU R128).
    pub master_lufs_momentary: f32,
    /// Master short-term loudness (3 s window) in LUFS.
    pub master_lufs_short_term: f32,
    /// Master gated integrated loudness in LUFS.
    pub master_lufs_integrated: f32,
    /// Master true-peak on the left channel, in dBTP.
    pub master_true_peak_l: f32,
    /// Master true-peak on the right channel, in dBTP.
    pub master_true_peak_r: f32,
    /// Most-recent master spectrum frame; `None` until the analyser
    /// produces its first hop.
    pub master_spectrum: Option<std::sync::Arc<neume_dsp::SpectrumFrame>>,
    /// Per-track short-term LUFS, indexed by track position.
    pub track_lufs_short_term: Vec<f32>,
    /// Per-track true-peak `(left_dbtp, right_dbtp)`, indexed by track
    /// position.
    pub track_true_peak: Vec<(f32, f32)>,
    /// Per-track latest spectrum frame; `None` until a hop fires on
    /// that track.
    pub track_spectrum: Vec<Option<std::sync::Arc<neume_dsp::SpectrumFrame>>>,
}

const RUNTIME_DIAGNOSTIC_CAPACITY: usize = 128;
const CALLBACK_DIAGNOSTIC_TRACK_CAPACITY: usize = 256;

struct RuntimeDiagnosticAuthority {
    sender: Sender<RuntimeDiagnosticRecord>,
    receiver: Receiver<RuntimeDiagnosticRecord>,
    next_sequence: AtomicU64,
    overflowed_total: AtomicU64,
    coalesced_total: AtomicU64,
    reported_overflowed: AtomicU64,
    reported_coalesced: AtomicU64,
    process_pending: [AtomicBool; CALLBACK_DIAGNOSTIC_TRACK_CAPACITY],
    parameter_pending: [AtomicBool; CALLBACK_DIAGNOSTIC_TRACK_CAPACITY],
    parameter_queue_pending: [AtomicBool; CALLBACK_DIAGNOSTIC_TRACK_CAPACITY],
    process_out_of_range_pending: AtomicBool,
    parameter_out_of_range_pending: AtomicBool,
    parameter_queue_out_of_range_pending: AtomicBool,
}

impl RuntimeDiagnosticAuthority {
    fn new() -> Self {
        let (sender, receiver) = bounded(RUNTIME_DIAGNOSTIC_CAPACITY);
        Self {
            sender,
            receiver,
            next_sequence: AtomicU64::new(1),
            overflowed_total: AtomicU64::new(0),
            coalesced_total: AtomicU64::new(0),
            reported_overflowed: AtomicU64::new(0),
            reported_coalesced: AtomicU64::new(0),
            process_pending: std::array::from_fn(|_| AtomicBool::new(false)),
            parameter_pending: std::array::from_fn(|_| AtomicBool::new(false)),
            parameter_queue_pending: std::array::from_fn(|_| AtomicBool::new(false)),
            process_out_of_range_pending: AtomicBool::new(false),
            parameter_out_of_range_pending: AtomicBool::new(false),
            parameter_queue_out_of_range_pending: AtomicBool::new(false),
        }
    }

    fn record_control(&self, diagnostic: RuntimeDiagnostic) {
        self.enqueue(diagnostic);
    }

    fn record_plugin_callback(
        &self,
        failure: RuntimePluginFailure,
        track_index: usize,
        plugin_generation: u64,
        parameter_id: Option<u32>,
    ) {
        let pending = match failure {
            RuntimePluginFailure::Process => self
                .process_pending
                .get(track_index)
                .unwrap_or(&self.process_out_of_range_pending),
            RuntimePluginFailure::ParameterDelivery => self
                .parameter_pending
                .get(track_index)
                .unwrap_or(&self.parameter_out_of_range_pending),
            RuntimePluginFailure::ParameterQueueFull => self
                .parameter_queue_pending
                .get(track_index)
                .unwrap_or(&self.parameter_queue_out_of_range_pending),
        };
        if pending.swap(true, Ordering::AcqRel) {
            self.coalesced_total.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.enqueue(RuntimeDiagnostic::PluginCallback {
            failure,
            track_index,
            plugin_generation,
            parameter_id,
        });
    }

    fn enqueue(&self, diagnostic: RuntimeDiagnostic) {
        let sequence = self.next_sequence.fetch_add(1, Ordering::Relaxed);
        let record = RuntimeDiagnosticRecord {
            sequence,
            diagnostic,
        };
        if self.sender.try_send(record).is_err() {
            self.overflowed_total.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn health(&self) -> RuntimeDiagnosticHealth {
        RuntimeDiagnosticHealth {
            pending: self.receiver.len(),
            capacity: RUNTIME_DIAGNOSTIC_CAPACITY,
            overflowed_total: self.overflowed_total.load(Ordering::Relaxed),
            coalesced_total: self.coalesced_total.load(Ordering::Relaxed),
        }
    }

    fn drain(&self) -> RuntimeDiagnosticBatch {
        let pending_before_drain = self.receiver.len();
        let records = self.receiver.try_iter().collect();

        for pending in self
            .process_pending
            .iter()
            .chain(&self.parameter_pending)
            .chain(&self.parameter_queue_pending)
        {
            pending.store(false, Ordering::Release);
        }
        self.process_out_of_range_pending
            .store(false, Ordering::Release);
        self.parameter_out_of_range_pending
            .store(false, Ordering::Release);
        self.parameter_queue_out_of_range_pending
            .store(false, Ordering::Release);

        let overflowed_total = self.overflowed_total.load(Ordering::Acquire);
        let coalesced_total = self.coalesced_total.load(Ordering::Acquire);
        let reported_overflowed = self
            .reported_overflowed
            .swap(overflowed_total, Ordering::AcqRel);
        let reported_coalesced = self
            .reported_coalesced
            .swap(coalesced_total, Ordering::AcqRel);
        RuntimeDiagnosticBatch {
            records,
            capacity: RUNTIME_DIAGNOSTIC_CAPACITY,
            pending_before_drain,
            overflowed_since_last_drain: overflowed_total.saturating_sub(reported_overflowed),
            coalesced_since_last_drain: coalesced_total.saturating_sub(reported_coalesced),
            overflowed_total,
            coalesced_total,
        }
    }
}

struct Metrics {
    playing: AtomicBool,
    transport_tick: AtomicI64,
    bpm_bits: AtomicU64,
    /// `f64::to_bits(target_bpm)` of the active ramp, or `0` when no
    /// ramp is in progress.
    ramp_target_bpm_bits: AtomicU64,
    /// Ticks until the active ramp completes; `0` when no ramp.
    ramp_ticks_remaining: AtomicI64,
    voice_count: AtomicUsize,
    peak_l_bits: AtomicU32,
    peak_r_bits: AtomicU32,
    block_count: AtomicUsize,
    schedule_swap_overflow_count: AtomicUsize,
    recording_input_route_rejections: AtomicUsize,
    track_count: AtomicUsize,
    tracks_playing: AtomicU64,
    /// Master EBU R128 loudness + true-peak (bits-encoded f32).
    master_lufs_momentary_bits: AtomicU32,
    master_lufs_short_term_bits: AtomicU32,
    master_lufs_integrated_bits: AtomicU32,
    master_true_peak_l_bits: AtomicU32,
    master_true_peak_r_bits: AtomicU32,
    /// Master spectrum frame swapped on every hop.
    master_spectrum: arc_swap::ArcSwapOption<neume_dsp::SpectrumFrame>,
    /// Per-track LUFS / true-peak / spectrum. Indexed in lock-step with
    /// `Session.tracks`.
    track_meters: std::sync::Mutex<TrackMeters>,
    diagnostics: RuntimeDiagnosticAuthority,
}

/// Snapshot-side per-track meter buffer. Locked only when the audio
/// thread refreshes the values and when the UI thread copies them out.
#[derive(Default)]
struct TrackMeters {
    short_term_lufs: Vec<f32>,
    true_peak: Vec<(f32, f32)>,
    spectrum: Vec<Option<std::sync::Arc<neume_dsp::SpectrumFrame>>>,
}

impl Metrics {
    fn new() -> Self {
        let floor = neume_dsp::LUFS_FLOOR.to_bits();
        Self {
            playing: AtomicBool::new(false),
            transport_tick: AtomicI64::new(0),
            bpm_bits: AtomicU64::new(120.0_f64.to_bits()),
            ramp_target_bpm_bits: AtomicU64::new(0),
            ramp_ticks_remaining: AtomicI64::new(0),
            voice_count: AtomicUsize::new(0),
            peak_l_bits: AtomicU32::new(0),
            peak_r_bits: AtomicU32::new(0),
            block_count: AtomicUsize::new(0),
            schedule_swap_overflow_count: AtomicUsize::new(0),
            recording_input_route_rejections: AtomicUsize::new(0),
            track_count: AtomicUsize::new(0),
            tracks_playing: AtomicU64::new(0),
            master_lufs_momentary_bits: AtomicU32::new(floor),
            master_lufs_short_term_bits: AtomicU32::new(floor),
            master_lufs_integrated_bits: AtomicU32::new(floor),
            master_true_peak_l_bits: AtomicU32::new((-200.0_f32).to_bits()),
            master_true_peak_r_bits: AtomicU32::new((-200.0_f32).to_bits()),
            master_spectrum: arc_swap::ArcSwapOption::from(None),
            track_meters: std::sync::Mutex::new(TrackMeters::default()),
            diagnostics: RuntimeDiagnosticAuthority::new(),
        }
    }

    fn snapshot(&self) -> RuntimeSnapshot {
        let (st_lufs, tp, spec) = match self.track_meters.lock() {
            Ok(g) => (
                g.short_term_lufs.clone(),
                g.true_peak.clone(),
                g.spectrum.clone(),
            ),
            Err(_) => (Vec::new(), Vec::new(), Vec::new()),
        };
        let ramp_target_bits = self.ramp_target_bpm_bits.load(Ordering::Relaxed);
        let ramp_ticks = self.ramp_ticks_remaining.load(Ordering::Relaxed);
        let ramp = if ramp_target_bits == 0 || ramp_ticks <= 0 {
            None
        } else {
            Some(ActiveRampSnapshot {
                target_bpm: f64::from_bits(ramp_target_bits),
                ticks_remaining: ramp_ticks,
            })
        };
        RuntimeSnapshot {
            playing: self.playing.load(Ordering::Relaxed),
            transport_tick: self.transport_tick.load(Ordering::Relaxed),
            bpm: f64::from_bits(self.bpm_bits.load(Ordering::Relaxed)),
            active_ramp: ramp,
            diagnostics: self.diagnostics.health(),
            voice_count: self.voice_count.load(Ordering::Relaxed),
            peak_l: f32::from_bits(self.peak_l_bits.load(Ordering::Relaxed)),
            peak_r: f32::from_bits(self.peak_r_bits.load(Ordering::Relaxed)),
            block_count: self.block_count.load(Ordering::Relaxed),
            // Device-callback telemetry is merged by
            // `LiveRuntime::snapshot`, which owns the active sink.
            audio_dropouts: 0,
            audio_cpu_load: 0.0,
            audio_clock_mode: DuplexClockMode::OutputOnly,
            audio_clock_drift: None,
            audio_clock_bridge: None,
            audio_output_latency: CallbackLatencySnapshot::default(),
            audio_input_latency: None,
            audio_round_trip: None,
            audio_recovery_active: false,
            audio_recovery_report: None,
            schedule_swap_overflow_count: self.schedule_swap_overflow_count.load(Ordering::Relaxed),
            recording_input_route_rejections: self
                .recording_input_route_rejections
                .load(Ordering::Relaxed),
            track_count: self.track_count.load(Ordering::Relaxed),
            tracks_playing: self.tracks_playing.load(Ordering::Relaxed),
            master_lufs_momentary: f32::from_bits(
                self.master_lufs_momentary_bits.load(Ordering::Relaxed),
            ),
            master_lufs_short_term: f32::from_bits(
                self.master_lufs_short_term_bits.load(Ordering::Relaxed),
            ),
            master_lufs_integrated: f32::from_bits(
                self.master_lufs_integrated_bits.load(Ordering::Relaxed),
            ),
            master_true_peak_l: f32::from_bits(
                self.master_true_peak_l_bits.load(Ordering::Relaxed),
            ),
            master_true_peak_r: f32::from_bits(
                self.master_true_peak_r_bits.load(Ordering::Relaxed),
            ),
            master_spectrum: self.master_spectrum.load_full(),
            track_lufs_short_term: st_lufs,
            track_true_peak: tp,
            track_spectrum: spec,
        }
    }
}

struct InputClockBridge {
    consumer: AsyncBridgeConsumer,
    scratch: Vec<f32>,
}

struct PreparedInputClockBridge {
    producer: Option<AsyncBridgeProducer>,
    consumer: Option<InputClockBridge>,
    telemetry: Option<AsyncBridgeTelemetry>,
    logical_channels: Option<u16>,
}

fn prepare_input_clock_bridge(
    clock_plan: &DuplexClockPlan,
    logical_channels: Option<u16>,
    maximum_output_frames: usize,
) -> Result<PreparedInputClockBridge, DuplexClockError> {
    let Some(channels) = logical_channels else {
        return Ok(PreparedInputClockBridge {
            producer: None,
            consumer: None,
            telemetry: None,
            logical_channels: None,
        });
    };
    let Some(config) = clock_plan.bridge_config(channels)? else {
        return Ok(PreparedInputClockBridge {
            producer: None,
            consumer: None,
            telemetry: None,
            logical_channels: Some(channels),
        });
    };
    let (producer, consumer, telemetry) =
        bounded_async_audio_bridge(config).map_err(DuplexClockError::from)?;
    Ok(PreparedInputClockBridge {
        producer: Some(producer),
        consumer: Some(InputClockBridge {
            consumer,
            scratch: vec![0.0; maximum_output_frames.saturating_mul(usize::from(channels))],
        }),
        telemetry: Some(telemetry),
        logical_channels: Some(channels),
    })
}

/// All mutable per-block state owned by the audio thread.
///
/// Bundled into one struct so it can move through a capacity-one ownership
/// token shared between the `LiveRuntime` and the cpal callback closure.
/// Sharing (rather than capturing by move) lets us tear down the old
/// AudioSink and start a new one on a different cpal device while
/// preserving the synth, session, launcher, and recorder state
/// across the swap.
struct AudioWorld {
    synth_opt: Option<DefaultSynth>,
    out_buf: Vec<f32>,
    /// Caller-owned dispatch storage reused by the audio callback.
    ///
    /// The callback fills this through the scheduler's allocation-free
    /// dispatch API.
    dispatch_scratch: Vec<neume_engine::scheduler::DispatchedEvent>,
    /// Preallocated improv-kernel event storage reused by the callback.
    kernel_event_scratch: Vec<SchedEvent>,
    mixdown: MixDown,
    mixdown_sample_rate: f32,
    /// Control-side-resolved physical output routes. `None` retains the
    /// ordinary stereo device policy.
    hardware_output_map: Option<ResolvedHardwareOutputMap>,
    /// Control-side-resolved named input buses over the mapped input ring.
    hardware_input_map: Option<ResolvedHardwareInputMap>,
    /// Independent-device input adapted into the output callback domain.
    input_clock_bridge: Option<InputClockBridge>,
    input_levels: Option<neume_rt::audio_in::AudioInputLevels>,
    launcher: Launcher,
    /// Fully materialized clip-slot replacements waiting for their
    /// policy-resolved musical boundary.
    ///
    /// Capacity is fixed at construction. The control thread performs every
    /// clone, delta application, and ordering operation before inserting
    /// here; the callback only swaps owned vectors already in this queue.
    pending_swaps: Vec<PreparedScheduleSwap>,
    /// A full-session command postponed because both teardown destinations
    /// were saturated. At most one exists: command draining stops as soon as
    /// this slot is populated, and retries it before receiving another
    /// command on the next block.
    deferred_session_load: Option<DeferredSessionLoad>,
    session: Session,
    /// Monotonic committed-source revision used by prepared-load receipts.
    session_revision: u64,
    /// Bumped for every callback command and direct mutable-route edit so a
    /// control-side snapshot cannot commit across an intervening live change.
    state_epoch: u64,
    /// Authored facts retained from the source that produced `session`.
    authored: AuthoredState,
    /// Explicit live-control authority retained across compatible reloads.
    manual_override_provenance: ManualOverrideProvenance,
    /// Stable display identities for the current per-channel tuning tables.
    synth_tuning_ids: [Option<String>; 16],
    audio_recorder: Option<LoopRecorder>,
    active_recording: Option<usize>,
    take_counter: u32,
    /// Plugin-instrument sidecar: one slot per track, plus compiled
    /// `param ... = ...` evaluators that drive plugin parameters per
    /// audio block.
    plugins: LivePlugins,
    /// Per-track plugin output buffer, sized to `2 * max_frames`.
    /// Reused every block; allocated lazily once the device frame
    /// count is known.
    plugin_track_bufs: Vec<Vec<f32>>,
    /// Per-track event scratch for the plugin host's `process` call.
    plugin_event_scratch: Vec<Vec<PluginEvent>>,
    /// Per-track silent input scratch (instruments don't take audio
    /// input). Sized to `2 * max_frames`; allocated lazily.
    plugin_silent_input: Vec<f32>,
    /// Scratch buffer the send-effect host hook borrows from to keep
    /// a copy of the work buffer while the host writes back in place.
    send_effect_scratch: Vec<f32>,
    /// One-shot flag set by Command::Stop / Command::Rewind to inject
    /// an Elektron-style soft all-notes-off (CC#123 on every channel)
    /// into each plugin's next block. Plugins receive the events
    /// inline with normal `process` so their envelopes enter the
    /// release phase; delay / reverb tails decay naturally as the
    /// host keeps processing silent blocks until the engine's audio
    /// path is quiescent.
    pending_plugin_silence: bool,
    /// Optional monitor taps owned by the audio thread. `None` when
    /// the runtime is running without monitors enrolled. Installed
    /// by [`LiveRuntime::install_monitor_taps`] from the control side.
    monitor_taps: Option<MonitorTaps>,
    audio_output_tap: Option<LiveAudioOutputTap>,
    /// Extra routes installed by `:midi-route` / `--midi-route` on top
    /// of `session.routes`. Concatenated with the session's routes
    /// each block.
    extra_routes: Vec<crate::session::InputRoute>,
    /// Open plugin GUI windows: `track_idx -> WindowId`. Populated by
    /// the main-thread window manager once `open_gui` succeeds; cleared
    /// by [`LiveRuntime::close_plugin_gui`]. Kept inside `AudioWorld` so
    /// the same lock that guards `plugins` also covers GUI state.
    plugin_gui_windows: std::collections::HashMap<usize, WindowId>,
    /// Requests accepted by the manager whose hidden editor is not attached yet.
    pending_plugin_gui_windows: HashMap<usize, WindowId>,
    /// Bumped whenever GUI host checkout/check-in or window ownership changes.
    plugin_gui_epoch: u64,
    /// Master-side MIDI-clock scheduler + dedicated sink. `None`
    /// unless the session declared `@midi-clock master on '<port>'`
    /// (or the CLI passed `--midi-clock-master`). The scheduler is
    /// pumped from the audio thread once per block; bytes are sent
    /// to the dedicated [`MidiSink`] so the destination port isn't
    /// crossed with note traffic.
    clock_out: Option<MasterClockState>,
    /// Bumped on every session swap. A GUI-open `on_attach` that checks a
    /// plugin host out of its slot captures this counter and compares it
    /// on check-in; a mismatch means the session was replaced while the
    /// editor was opening, so the checked-out (now stale) host is dropped
    /// off the audio thread instead of re-entering the new session's slot.
    plugins_generation: u64,
    /// Old sessions / plugin sidecars the audio thread could not hand to
    /// the teardown channel because it was momentarily full. Flushed at
    /// the top of the next session swap. Capacity is reserved at
    /// construction so the audio thread never grows this on the swap
    /// path; in practice it stays empty because the teardown channel is
    /// sized for the realistic swap rate. Keeping the old state here
    /// (rather than dropping it) guarantees plugin deactivate / terminate
    /// / COM release and large sample-buffer frees never run in the cpal
    /// callback.
    deferred_teardown: Vec<TeardownItem>,
}

/// A prepared session load retained by the callback when teardown storage is
/// temporarily saturated. Its original receipt sequence must survive the
/// retry so a recovery cutoff can still reject it on a later block.
struct DeferredSessionLoad {
    sequence: u64,
    load: Box<PreparedSessionLoad>,
}

struct AudioReopenRollback {
    input_clock_bridge: Option<InputClockBridge>,
    audio_recorder: Option<LoopRecorder>,
    active_recording: Option<usize>,
    armed_tracks: Vec<bool>,
    hardware_output_map: Option<ResolvedHardwareOutputMap>,
    hardware_input_map: Option<ResolvedHardwareInputMap>,
}

fn stage_audio_reopen(
    world: &mut AudioWorld,
    input_clock_bridge: Option<InputClockBridge>,
    hardware_output_map: Option<ResolvedHardwareOutputMap>,
    hardware_input_map: Option<ResolvedHardwareInputMap>,
) -> AudioReopenRollback {
    let rollback = AudioReopenRollback {
        input_clock_bridge: std::mem::replace(&mut world.input_clock_bridge, input_clock_bridge),
        audio_recorder: world.audio_recorder.take(),
        active_recording: world.active_recording.take(),
        armed_tracks: world
            .session
            .tracks
            .iter()
            .map(|track| track.armed)
            .collect(),
        hardware_output_map: std::mem::replace(&mut world.hardware_output_map, hardware_output_map),
        hardware_input_map: std::mem::replace(&mut world.hardware_input_map, hardware_input_map),
    };
    for track in &mut world.session.tracks {
        track.armed = false;
    }
    rollback
}

fn rollback_audio_reopen(world: &mut AudioWorld, rollback: AudioReopenRollback) {
    world.input_clock_bridge = rollback.input_clock_bridge;
    world.audio_recorder = rollback.audio_recorder;
    world.active_recording = rollback.active_recording;
    for (track, armed) in world.session.tracks.iter_mut().zip(rollback.armed_tracks) {
        track.armed = armed;
    }
    world.hardware_output_map = rollback.hardware_output_map;
    world.hardware_input_map = rollback.hardware_input_map;
}

fn commit_audio_reopen_state(
    world: &mut AudioWorld,
    mut new_recorder: Option<LoopRecorder>,
    rollback: &mut AudioReopenRollback,
) -> Result<(), AudioInError> {
    match (&mut new_recorder, rollback.audio_recorder.as_mut()) {
        (Some(replacement), Some(previous)) => {
            replacement.transfer_recording_state_from(previous)?;
        }
        (None, None) => {}
        _ => {
            return Err(AudioInError::NoConfig(
                "exact reopen changed whether an input recorder exists".to_owned(),
            ));
        }
    }
    world.audio_recorder = new_recorder;
    world.active_recording = rollback.active_recording.take();
    for (track, armed) in world
        .session
        .tracks
        .iter_mut()
        .zip(rollback.armed_tracks.drain(..))
    {
        track.armed = armed;
    }
    Ok(())
}

fn classify_audio_fault(
    probe: &AudioRecoveryProbe,
    output_stream_failed: bool,
    input_stream_failed: bool,
) -> Option<AudioFaultKind> {
    if output_stream_failed {
        Some(AudioFaultKind::OutputStreamFailed)
    } else if input_stream_failed {
        Some(AudioFaultKind::InputStreamFailed)
    } else {
        match probe {
            AudioRecoveryProbe::DeviceAbsent { .. } => Some(AudioFaultKind::DeviceDisappeared),
            AudioRecoveryProbe::ConfigurationChanged { .. } => {
                Some(AudioFaultKind::ConfigurationChanged)
            }
            AudioRecoveryProbe::ExactReopenReady => None,
        }
    }
}

fn silence_audio_fault_boundary(
    world: &mut AudioWorld,
    transport: &Transport,
    pulse: &PulseClock,
    engine: &Engine,
) -> LiveAudioFaultContext {
    let context = LiveAudioFaultContext {
        transport_was_playing: transport.is_playing(),
        transport_tick: transport.tick(),
        session_revision: world.session_revision,
        stale_commands_discarded_before_report: 0,
        stale_input_events_discarded_before_report: 0,
        notes_silenced: true,
    };
    transport.stop();
    pulse.stop_active();
    if let Some(synth) = world.synth_opt.as_mut() {
        synth.all_notes_off();
    }
    // The replacement callback consumes this before it renders plugin audio.
    // No plugin call is attempted from the fault-observing control thread.
    world.pending_plugin_silence = true;
    for route in &mut world.session.performance_routes {
        route.inputs.fill(GestureInput::default());
    }
    engine.flush_external_notes_off();
    context
}

fn discard_stale_commands(receiver: &Receiver<SequencedCommand>) -> usize {
    receiver.try_iter().count()
}

fn discard_stale_midi_input_events(inputs: &MidiInputs) -> usize {
    let bundles = match inputs.bundles.lock() {
        Ok(bundles) => bundles,
        Err(poisoned) => poisoned.into_inner(),
    };
    bundles
        .iter()
        .filter_map(|bundle| bundle.input.as_ref())
        .map(|input| input.pump().len())
        .sum()
}

fn accumulate_audio_fault_discards(
    context: &mut LiveAudioFaultContext,
    commands: usize,
    input_events: usize,
) {
    context.stale_commands_discarded_before_report = context
        .stale_commands_discarded_before_report
        .saturating_add(commands);
    context.stale_input_events_discarded_before_report = context
        .stale_input_events_discarded_before_report
        .saturating_add(input_events);
}

/// Single-owner audio state exchanged through a bounded non-blocking token.
///
/// The callback never waits: if control code briefly owns the token, that
/// block is rendered as silence. The capacity-one channel makes ownership
/// exclusive without a callback-owned mutex.
struct AudioWorldCell {
    sender: crossbeam_channel::Sender<AudioWorld>,
    receiver: crossbeam_channel::Receiver<AudioWorld>,
}

impl AudioWorldCell {
    fn new(world: AudioWorld) -> Self {
        let (sender, receiver) = crossbeam_channel::bounded(1);
        sender
            .try_send(world)
            .expect("new audio-world token channel has capacity");
        Self { sender, receiver }
    }

    fn try_lock(&self) -> Result<AudioWorldGuard<'_>, crossbeam_channel::TryRecvError> {
        self.receiver.try_recv().map(|world| AudioWorldGuard {
            cell: self,
            world: Some(world),
        })
    }

    fn lock(&self) -> Result<AudioWorldGuard<'_>, AudioWorldAcquireError<'_>> {
        self.receiver
            .recv()
            .map(|world| AudioWorldGuard {
                cell: self,
                world: Some(world),
            })
            .map_err(|_| AudioWorldAcquireError(self))
    }
}

struct AudioWorldAcquireError<'a>(&'a AudioWorldCell);

impl std::fmt::Debug for AudioWorldAcquireError<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("audio world channel disconnected")
    }
}

impl<'a> AudioWorldAcquireError<'a> {
    fn into_inner(self) -> AudioWorldGuard<'a> {
        match self.0.lock() {
            Ok(guard) => guard,
            Err(error) => error.into_inner(),
        }
    }
}

struct AudioWorldGuard<'a> {
    cell: &'a AudioWorldCell,
    world: Option<AudioWorld>,
}

impl std::ops::Deref for AudioWorldGuard<'_> {
    type Target = AudioWorld;

    fn deref(&self) -> &Self::Target {
        self.world.as_ref().expect("audio-world guard owns token")
    }
}

impl std::ops::DerefMut for AudioWorldGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.world.as_mut().expect("audio-world guard owns token")
    }
}

impl Drop for AudioWorldGuard<'_> {
    fn drop(&mut self) {
        self.cell
            .sender
            .try_send(self.world.take().expect("audio-world guard owns token"))
            .expect("audio-world token channel is empty while guard exists");
    }
}

/// One pre-materialized sparse session edit.
///
/// Construction happens on the control thread. After the callback swaps each
/// replacement into the live session, `track_swaps` owns the retired clip-slot
/// vectors; the entire value is then moved to the teardown worker so neither
/// `Pattern` nor `Vec` destructors run in the callback.
#[derive(Debug)]
struct PreparedScheduleSwap {
    fire_at: Ticks,
    track_swaps: Vec<PreparedTrackSwap>,
    note_offs: Vec<PreparedNoteOff>,
    revision_timing: Option<LiveRevisionTiming>,
    revision_receipt: Option<Arc<SparseRevisionReceipt>>,
    advances_session_revision: bool,
}

#[derive(Debug)]
struct PreparedTrackSwap {
    track: usize,
    clip_slots: Vec<Option<crate::Clip>>,
}

#[derive(Clone, Copy, Debug)]
struct PreparedNoteOff {
    channel: u8,
    key: u8,
    destination: neume_engine::Destination,
}

/// Owning values retired by the audio callback and dropped by the dedicated
/// teardown worker.
enum TeardownItem {
    /// A committed or rejected prepared full-session owner. After commit its
    /// fields contain every displaced live resource; after rejection they
    /// still contain the untouched candidate. Both cases tear down off-thread.
    SessionLoad(Box<PreparedSessionLoad>),
    /// A schedule swap whose replacement vectors now contain the retired clip
    /// slots after the callback's ownership exchange.
    ScheduleSwap(PreparedScheduleSwap),
}

/// Deactivate plugin instruments when necessary and drop a retired owning
/// value. Runs on the dedicated teardown thread, never on the cpal callback.
fn drain_teardown_item(item: TeardownItem) {
    match item {
        TeardownItem::SessionLoad(mut load) => {
            if load.receipt.status.load(Ordering::Acquire) == SessionLoadStatus::Committed as u8 {
                for (&track, &window_id) in &load.plugin_gui_windows {
                    if load.retained_gui_ids.contains(&window_id) {
                        continue;
                    }
                    if let Some(handle) = &load.window_handle
                        && let Some(host) = load
                            .plugins
                            .instruments
                            .get_mut(track)
                            .and_then(Option::take)
                    {
                        let _ = handle.retire_host(window_id, host);
                    }
                }
            }
            drop(load);
        }
        TeardownItem::ScheduleSwap(swap) => drop(swap),
    }
    // Session sample buffers, Pattern event vectors, plugin boxes (including
    // terminate / COM release), and container allocations have dropped here.
}

/// Flush retained owning values to the teardown worker without blocking.
///
/// Removal and reinsertion preserve the vector's reserved allocation. This is
/// bounded O(n) movement over [`MAX_DEFERRED_TEARDOWNS`], with no collection or
/// buffer replacement on the callback.
fn flush_deferred_teardown(world: &mut AudioWorld, deps: &AudioDeps) {
    while !world.deferred_teardown.is_empty() {
        let item = world.deferred_teardown.remove(0);
        if let Err(TrySendError::Full(back) | TrySendError::Disconnected(back)) =
            deps.teardown_tx.try_send(item)
        {
            world.deferred_teardown.insert(0, back);
            break;
        }
    }
}

/// Hand one owning value to the teardown worker or retain it in the
/// callback's preallocated overflow buffer.
///
/// Returns the item only when neither destination has capacity. Callers must
/// then postpone the state transition which would retire that value.
fn try_offload_teardown(
    world: &mut AudioWorld,
    deps: &AudioDeps,
    item: TeardownItem,
) -> Result<(), TeardownItem> {
    flush_deferred_teardown(world, deps);
    if let Err(TrySendError::Full(back) | TrySendError::Disconnected(back)) =
        deps.teardown_tx.try_send(item)
    {
        if world.deferred_teardown.len() < MAX_DEFERRED_TEARDOWNS {
            world.deferred_teardown.push(back);
        } else {
            return Err(back);
        }
    }
    Ok(())
}

/// Master-side MIDI-clock state pulled from the session config.
struct MasterClockState {
    scheduler: ClockOutScheduler,
    sink: MidiSink,
    /// Absolute frame at which the next audio block starts. Tracks
    /// the transport's `frame()` so master output is sample-accurate.
    block_frame: i64,
}

/// Immutable, read-mostly view of the audio-thread plugin state.
///
/// The audio thread republishes an `Arc<WorldSnapshot>` through an
/// [`arc_swap::ArcSwap`] cell whenever the plugin set changes, and
/// control-side readers `load` it without ever acquiring the
/// [`AudioWorld`] mutex. This is what keeps a slow UI poll from stalling
/// the real-time callback: reads are lock-free against the audio thread.
/// Continuously-automated parameter values do not need a republish: the
/// snapshot holds each host's lock-free value cache as an `Arc` handle
/// and readers pull the live value from it.
#[derive(Default)]
pub(crate) struct WorldSnapshot {
    /// One entry per session track. `Some` when the track owns a plugin
    /// instrument, `None` otherwise. The vector length tracks the live
    /// session's track count as of the last publish.
    plugins: Vec<Option<Arc<PluginInstrumentView>>>,
}

/// Snapshot of a single plugin instrument's introspection state,
/// captured while the audio thread holds exclusive access to the host
/// and then shared immutably with control-side readers.
pub(crate) struct PluginInstrumentView {
    /// `true` while the plugin's native view is embedded.
    gui_open: bool,
    /// Plugin display name.
    name: String,
    /// Plugin vendor name.
    vendor: String,
    /// Parameter descriptors as of the capture. Ids, names, ranges, and
    /// flags are stable for the life of the instrument; `value` is only
    /// a fallback for hosts that expose no [`param_cache`]. When a cache
    /// is present, [`WorldSnapshot::params`] overrides each `value` with
    /// the cache's live last-processed reading.
    ///
    /// [`param_cache`]: PluginInstrumentView::param_cache
    params: Vec<PluginParam>,
    /// Lock-free handle to the host's per-parameter value cache, cloned
    /// from [`neume_rt::plugin_host::PluginHost::param_value_cache`] at
    /// capture time. Control-side reads pull each parameter's live value
    /// from here, so a continuously-automated value reaches the UI
    /// without a COM call, the audio-world lock, or an audio-thread
    /// snapshot republish. `None` for hosts that maintain no cache.
    param_cache: Option<Arc<neume_rt::plugin_host::ParamValueCache>>,
    /// Resolved MIDI -> parameter mapping, when the host exposes one.
    midi_mapping: Option<neume_rt::plugin_host::MidiMappingSummary>,
}

impl WorldSnapshot {
    fn view(&self, track_idx: usize) -> Option<&PluginInstrumentView> {
        self.plugins.get(track_idx)?.as_deref()
    }

    /// Parameter snapshot for `track_idx`, mirroring
    /// [`neume_rt::plugin_host::PluginHost::params`]. Each parameter's
    /// `value` is overridden with the host's live cache reading when a
    /// cache is present, so a continuously-automated value is current as
    /// of the last audio block without a snapshot republish.
    fn params(&self, track_idx: usize) -> Option<Vec<PluginParam>> {
        let view = self.view(track_idx)?;
        let mut params = view.params.clone();
        if let Some(cache) = &view.param_cache {
            for p in &mut params {
                if let Some(v) = cache.get(p.id) {
                    p.value = v;
                }
            }
        }
        Some(params)
    }

    /// `(name, vendor)` for the instrument on `track_idx`.
    fn info(&self, track_idx: usize) -> Option<(String, String)> {
        self.view(track_idx)
            .map(|v| (v.name.clone(), v.vendor.clone()))
    }

    /// Count of instruments whose GUI is currently embedded.
    fn gui_open_count(&self) -> usize {
        self.plugins
            .iter()
            .filter_map(Option::as_deref)
            .filter(|v| v.gui_open)
            .count()
    }

    /// `true` iff `track_idx`'s plugin GUI is open.
    fn gui_is_open(&self, track_idx: usize) -> bool {
        self.view(track_idx).is_some_and(|v| v.gui_open)
    }

    /// Resolve a parameter name to its plugin-stable id, matching the
    /// name-equality lookup the concrete hosts perform.
    fn lookup_param_id(&self, track_idx: usize, name: &str) -> Option<u32> {
        self.view(track_idx)?
            .params
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.id)
    }

    /// Plain `(min, max)` range of a parameter, matching the default
    /// [`neume_rt::plugin_host::PluginHost::param_range`] walk.
    fn param_range(&self, track_idx: usize, param_id: u32) -> Option<(f32, f32)> {
        self.view(track_idx)?
            .params
            .iter()
            .find(|p| p.id == param_id)
            .map(|p| (p.min, p.max))
    }

    /// Resolved MIDI mapping summary for `track_idx`, if any.
    fn midi_mapping(&self, track_idx: usize) -> Option<neume_rt::plugin_host::MidiMappingSummary> {
        self.view(track_idx).and_then(|v| v.midi_mapping.clone())
    }
}

impl crate::project::TrackPluginParams for WorldSnapshot {
    fn track_params(&self, track_idx: usize) -> Option<Vec<PluginParam>> {
        self.params(track_idx)
    }
}

/// Lock-free-published cell holding the current [`WorldSnapshot`].
pub(crate) type WorldSnapshotCell = arc_swap::ArcSwap<WorldSnapshot>;

/// Build a fresh [`WorldSnapshot`] from the live plugin state. Calls
/// the host introspection accessors (`params`, `gui_is_open`,
/// `midi_mapping_summary`, ...), so it must run where those accessors
/// are legal: on the constructing thread at setup, on a control thread
/// (GUI open / close), or on the audio thread only when the plugin set
/// actually changed (never on a timer and never per block). Live
/// parameter values do not depend on rebuilding this snapshot: it
/// captures each host's lock-free value cache as an `Arc` handle, and
/// control-side readers pull the current value from that cache.
fn build_world_snapshot(world: &AudioWorld) -> WorldSnapshot {
    build_world_snapshot_from_plugins(&world.plugins)
}

fn build_world_snapshot_from_plugins(plugins: &LivePlugins) -> WorldSnapshot {
    let plugins = plugins
        .instruments
        .iter()
        .map(|slot| {
            slot.as_ref().map(|host| {
                Arc::new(PluginInstrumentView {
                    gui_open: host.gui_is_open(),
                    name: host.plugin_name().to_owned(),
                    vendor: host.plugin_vendor().to_owned(),
                    params: host.params(),
                    param_cache: host.param_value_cache(),
                    midi_mapping: host.midi_mapping_summary(),
                })
            })
        })
        .collect();
    WorldSnapshot { plugins }
}

/// Audio-thread dependencies that the cpal callback captures by clone
/// (cheap `Arc`s and channel handles) on every device-open.
#[derive(Clone)]
struct AudioDeps {
    transport: Transport,
    pulse: Arc<PulseClock>,
    engine: Arc<Engine>,
    metrics: Arc<Metrics>,
    cmd_rx: Receiver<SequencedCommand>,
    /// Sender corresponding to `cmd_rx`; used by the audio thread to
    /// re-queue commands as a side effect of route firing (e.g. a
    /// `route ... -> command 'play'` synthesises a `Command::Play`).
    cmd_tx_self: CommandSender,
    rec_tx: Sender<FinishedRecording>,
    enable_synth: bool,
    external_midi_open: bool,
    /// One open MIDI input per session input declaration. Shared so
    /// the audio thread can drain pump() each block. Plus a synthetic
    /// `inject` channel used by the CLI / TUI to push test events.
    midi_inputs: Arc<MidiInputs>,
    /// Optional main-thread window manager. When the runtime is
    /// started without `start_with_plugins_and_windows`, this is
    /// `None` and [`LiveRuntime::open_plugin_gui`] reports a diagnostic.
    window_handle: Option<WindowManagerHandle>,
    /// Shared lock-side reference to the AudioWorld so the GUI
    /// `on_attach` callback (which runs on the main thread) can call
    /// `host.open_gui(parent)` against the plugin host without
    /// re-entering the audio thread.
    world: Option<Arc<AudioWorldCell>>,
    /// Lock-free-published view of the read-mostly plugin state. The
    /// audio thread `store`s a fresh snapshot here when the plugin set
    /// changes; control-side readers `load` it instead of locking
    /// `world`.
    world_snapshot: Arc<WorldSnapshotCell>,
    /// Bounded hand-off to the dedicated teardown thread. On a session
    /// swap the audio thread `try_send`s the replaced session + plugin
    /// sidecar here so their deactivate / terminate / COM release and
    /// sample-buffer frees run off the cpal callback. The receiver is
    /// dropped in the offline render path (which never swaps sessions).
    teardown_tx: Sender<TeardownItem>,
}

/// Shared MIDI input bundle. Each named entry holds an open
/// [`MidiInput`] (or `None` when the requested port did not match an
/// available device) plus an activity counter the TUI samples for the
/// status-bar LED.
pub(crate) struct MidiInputBundle {
    /// Local input name (matches `route <name> ...`).
    pub(crate) name: String,
    /// User-visible port substring requested by the session.
    pub(crate) requested_port: String,
    /// Open MIDI input, or `None` when no matching port was found.
    pub(crate) input: Option<MidiInput>,
    /// Source-level channel filter (`1..=16`).
    pub(crate) channel_filter: Option<u8>,
    /// Number of events seen on this input since runtime start.
    pub(crate) activity: AtomicU64,
}

/// Per-runtime MIDI input registry.
pub(crate) struct MidiInputs {
    pub(crate) bundles: Mutex<Vec<MidiInputBundle>>,
    event_clock: MidiInputEventClock,
    discarded_before_cutoff: AtomicUsize,
    observe_recovery_discards: AtomicBool,
}

impl MidiInputs {
    fn new() -> Self {
        Self {
            bundles: Mutex::new(Vec::new()),
            event_clock: MidiInputEventClock::new(),
            discarded_before_cutoff: AtomicUsize::new(0),
            observe_recovery_discards: AtomicBool::new(false),
        }
    }

    fn reset_discard_evidence_for_fault(&self) {
        self.observe_recovery_discards
            .store(false, Ordering::Release);
        self.discarded_before_cutoff.store(0, Ordering::Release);
    }

    /// Establish the one recovery cutoff from the replacement callback.
    fn begin_replacement_callback(&self) {
        self.observe_recovery_discards
            .store(true, Ordering::Release);
        self.event_clock.mark_replacement_cutoff();
    }

    fn finish_replacement_cutoff_observation(&self) {
        self.observe_recovery_discards
            .store(false, Ordering::Release);
    }

    fn note_discarded_before_cutoff(&self, count: usize) {
        // As with command discards, this single atomic counter defines the
        // report horizon. Avoiding a separate active-state gate prevents a
        // callback increment from being stranded after the report-side swap.
        self.discarded_before_cutoff
            .fetch_add(count, Ordering::Relaxed);
    }

    fn take_discarded_before_cutoff(&self) -> usize {
        self.discarded_before_cutoff.swap(0, Ordering::AcqRel)
    }
}

fn validate_session_routes<'a>(
    session: &Session,
    plugins: &LivePlugins,
    routes: impl IntoIterator<Item = &'a crate::session::InputRoute>,
) -> Result<(), SessionRouteError> {
    use neume_dsl::ast::RouteTarget;
    use neume_dsl::schedule::{MIDI_CC_TRANSITION_BYTES, MIDI_CC_VALUES};
    for route in routes {
        if let Some(table) = &route.cc_map
            && (!matches!(table.len(), MIDI_CC_VALUES | MIDI_CC_TRANSITION_BYTES)
                || !table.is_ascii()
                || route.cc_state > 127
                || !matches!(
                    route.filter,
                    neume_dsl::ast::RouteFilter::Cc {
                        number: 0..=127,
                        ..
                    }
                )
                || !matches!(
                    route.target,
                    RouteTarget::Param { .. } | RouteTarget::SceneBank { .. }
                ))
        {
            return Err(SessionRouteError::InvalidCcMapping(route.source.clone()));
        }
        if !session
            .inputs
            .iter()
            .any(|input| input.name == route.source)
        {
            return Err(SessionRouteError::UnknownSource(route.source.clone()));
        }
        match &route.target {
            RouteTarget::Bus { name } => {
                if !session.tracks.iter().any(|track| track.name == *name) {
                    return Err(SessionRouteError::UnknownBus(name.clone()));
                }
            }
            RouteTarget::Param { host, name } => {
                validate_parameter_route(session, plugins, host, name, route.cc_map.is_some())?;
            }
            RouteTarget::Command { name } => {
                if !matches!(
                    name.to_ascii_lowercase().as_str(),
                    "play" | "stop" | "rewind"
                ) {
                    return Err(SessionRouteError::UnknownCommand(name.clone()));
                }
            }
            RouteTarget::Scene { index } => {
                if *index >= session.scenes.len() {
                    return Err(SessionRouteError::UnknownScene {
                        index: *index,
                        scene_count: session.scenes.len(),
                    });
                }
            }
            RouteTarget::SceneBank { .. } => {
                if !route.scene_bank_is_valid(session) {
                    return Err(SessionRouteError::InvalidCcMapping(route.source.clone()));
                }
            }
            RouteTarget::LaunchClip { track, scene } => {
                if !session
                    .tracks
                    .iter()
                    .any(|candidate| candidate.name == *track)
                {
                    return Err(SessionRouteError::UnknownClipTrack(track.clone()));
                }
                if *scene >= session.scenes.len() {
                    return Err(SessionRouteError::UnknownClipScene {
                        index: *scene,
                        scene_count: session.scenes.len(),
                    });
                }
            }
        }
    }
    for route in &session.performance_routes {
        if !route.uses_cv()
            && !session
                .inputs
                .iter()
                .any(|input| input.name == route.source)
        {
            return Err(SessionRouteError::UnknownSource(route.source.clone()));
        }
        if !route.valid(session) {
            return Err(SessionRouteError::InvalidPerformanceMacro(
                route.name.clone(),
            ));
        }
        for target in &route.outputs {
            if let RouteTarget::Param { host, name } = target {
                validate_parameter_route(session, plugins, host, name, true)?;
            }
        }
    }
    Ok(())
}

fn validate_parameter_route(
    session: &Session,
    plugins: &LivePlugins,
    host: &str,
    name: &str,
    mapped: bool,
) -> Result<(), SessionRouteError> {
    let plugin = session
        .tracks
        .iter()
        .position(|track| track.name == host)
        .and_then(|index| plugins.instruments.get(index))
        .and_then(Option::as_ref)
        .ok_or_else(|| SessionRouteError::UnknownParameterHost(host.to_owned()))?;
    if mapped
        && !plugin
            .params()
            .iter()
            .any(|param| param.name.eq_ignore_ascii_case(name))
    {
        return Err(SessionRouteError::UnknownMappedParameter {
            host: host.to_owned(),
            name: name.to_owned(),
        });
    }
    Ok(())
}

fn prepare_audio_scratch(
    track_count: usize,
    max_frames: usize,
    event_capacity: usize,
) -> PreparedAudioScratch {
    let stereo_len = max_frames.saturating_mul(2);
    PreparedAudioScratch {
        out_buf: vec![0.0; stereo_len],
        plugin_track_bufs: (0..track_count).map(|_| vec![0.0; stereo_len]).collect(),
        plugin_event_scratch: (0..track_count)
            .map(|_| Vec::with_capacity(event_capacity))
            .collect(),
        plugin_silent_input: vec![0.0; stereo_len],
        send_effect_scratch: vec![0.0; stereo_len],
    }
}

fn apply_manual_click_state(
    candidate_enabled: bool,
    current: Option<&crate::project::ClickState>,
    provenance: ManualOverrideProvenance,
) -> crate::project::ClickState {
    let mut click = crate::project::ClickState {
        enabled: candidate_enabled,
        volume_db: neume_engine::ClickSynth::DEFAULT_VOLUME_DB,
        regular_hz: neume_engine::ClickSynth::DEFAULT_FREQUENCY_HZ,
        accent_hz: neume_engine::ClickSynth::DEFAULT_ACCENT_FREQUENCY_HZ,
        accent_beat: 1,
    };
    let Some(current) = current else {
        return click;
    };
    if provenance.contains(ManualOverrideField::ClickEnabled) {
        click.enabled = current.enabled;
    }
    if provenance.contains(ManualOverrideField::ClickVolume) {
        click.volume_db = current.volume_db;
    }
    if provenance.contains(ManualOverrideField::ClickFrequencies) {
        click.regular_hz = current.regular_hz;
        click.accent_hz = current.accent_hz;
    }
    if provenance.contains(ManualOverrideField::ClickAccent) {
        click.accent_beat = current.accent_beat;
    }
    click
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LiveAudioFaultContext {
    transport_was_playing: bool,
    transport_tick: Ticks,
    session_revision: u64,
    stale_commands_discarded_before_report: usize,
    stale_input_events_discarded_before_report: usize,
    notes_silenced: bool,
}

/// Live performance runtime.
pub struct LiveRuntime {
    audio_sink: AudioSink,
    /// `AudioInput` is kept alive here so its cpal callback keeps
    /// pushing frames into the ring buffer drained by the audio
    /// thread's recorder. Dropped at runtime shutdown.
    audio_input: Option<AudioInput>,
    /// Sole active-plan authority plus incident, approval, and structured
    /// gap-report ownership.
    audio_recovery: AudioRecoveryCoordinator,
    /// Monotonic origin used for runtime-relative recovery timestamps.
    audio_recovery_epoch: Instant,
    /// Live state evidence captured exactly once when a fault is observed.
    audio_fault_context: Option<LiveAudioFaultContext>,
    audio_clock_plan: DuplexClockPlan,
    audio_bridge_telemetry: Option<AsyncBridgeTelemetry>,
    audio_clock_drift: Mutex<Option<ClockDriftMeter>>,
    audio_round_trip: Mutex<Option<RoundTripCalibration>>,
    audio_input_buffer_frames: usize,
    device_profile_dir: PathBuf,
    metrics: Arc<Metrics>,
    cmd_tx: CommandSender,
    /// Finished recordings from the audio thread (track index +
    /// `ClipSource`). The UI thread drains this via
    /// [`Self::try_recv_recording`].
    recordings_rx: crossbeam_channel::Receiver<FinishedRecording>,
    external_midi_ports: Vec<String>,
    /// Shared audio-thread state. Held by the cpal callback closure
    /// (which locks it for the duration of each block) and by the
    /// control side. The frequent control-side reads of plugin state do
    /// not take this lock: they go through [`Self::world_snapshot`]. The
    /// control side still locks it for brief, bounded operations such as
    /// exact audio reopens ([`Self::reopen_audio`]), the copy-out in
    /// [`Self::with_world`], and computing command inverses in
    /// [`Self::push_command_undoable`], but never across an arbitrary
    /// caller closure or a slow plugin introspection call.
    world: Arc<AudioWorldCell>,
    /// Lock-free-published mirror of the read-mostly plugin state.
    /// Control-side getters (`plugin_params`, `plugin_info`, the GUI /
    /// mapping / range queries) `load` this instead of locking
    /// [`Self::world`], so a slow UI poll cannot stall the audio
    /// callback. Republished by the audio thread when the plugin set
    /// changes; live parameter values flow through each host's cache
    /// rather than a periodic republish.
    world_snapshot: Arc<WorldSnapshotCell>,
    /// Cached dependencies so the control side can rebuild the cpal
    /// callback when swapping devices.
    deps: AudioDeps,
    /// Transport handle retained on the control side so device-swap
    /// can re-stamp the new sink's sample rate onto it.
    transport: Transport,
    /// Selectable, lock-free beat authority shared with the launcher.
    pulse: Arc<PulseClock>,
    /// MIDI input registry, shared with the audio thread.
    midi_inputs: Arc<MidiInputs>,
    /// Command-level undo manager. Locked on the control thread when
    /// pushing / inverting; never touched from the audio thread.
    undo_manager: Mutex<UndoManager>,
    /// Optional append-only performance recorder. This mutex is touched
    /// only by control-thread command delivery and never by the audio
    /// callback.
    performance_recorder: Mutex<Option<ActivePerformanceRecorder>>,
    /// Optional handle to the main-thread window manager. When
    /// present, [`LiveRuntime::open_plugin_gui`] routes through it; when
    /// absent, GUI opens surface a diagnostic and do nothing.
    window_handle: Option<WindowManagerHandle>,
    /// `true` when a master-side `@midi-clock` was wired into this
    /// runtime. Fixed at construction (`clock_out` is opened once and
    /// never reopened), so [`Self::has_clock_master`] reads it without
    /// locking the audio world.
    has_clock_master: bool,
    /// Slave-side PLL snapshot (BPM estimate, lock state). `None`
    /// when the session has no `@midi-clock slave` decl. Updated by
    /// the dedicated slave-input thread.
    clock_in_snapshot: Option<Arc<ClockInSnapshot>>,
    /// Handle to the slave-input thread; held so it stays alive for
    /// the runtime's lifetime and joins on drop.
    _clock_in_thread: Option<SlaveClockHandle>,
    /// Set true in `Drop` to signal the teardown thread to finish its
    /// remaining work and exit so the join returns.
    teardown_shutdown: Arc<AtomicBool>,
    /// Dedicated thread that deactivates and drops the old session +
    /// plugin sidecar handed over on each session swap. Joined in
    /// `Drop` so it never outlives the runtime.
    teardown_handle: Option<std::thread::JoinHandle<()>>,
}

struct ActivePerformanceRecorder {
    log: PerformanceLog,
    started: Instant,
    accepted_at: BTreeMap<RevisionId, u64>,
    classified_revisions: BTreeSet<RevisionId>,
    queued_revisions: BTreeSet<RevisionId>,
    pending_revisions: VecDeque<PendingRevisionEvidence>,
    pending_revision_bytes: usize,
}

const MAX_PENDING_REVISION_EVIDENCE: usize = MAX_PENDING_SCHEDULE_SWAPS + 256;

struct PendingRevisionEvidence {
    revision_id: RevisionId,
    accepted_wall_ns: u64,
    admitted_wall_ns: u64,
    timing: LiveRevisionTiming,
    outcome: PendingRevisionOutcome,
    state: RevisionCommitEvidence,
    retained_bytes: usize,
}

enum PendingRevisionOutcome {
    Sparse(Arc<SparseRevisionReceipt>),
    FullReload(Arc<SessionLoadReceiptInner>),
}

/// Outcome of a sparse edit after every audio-boundary step resolves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparseRevisionStatus {
    /// At least one audio-boundary step is still queued.
    Pending,
    /// All scheduled steps have committed.
    Committed,
    /// A full session replacement retired the remaining steps.
    Superseded,
}

/// Read-only receipt for an admitted sparse edit.
#[derive(Debug)]
pub struct SparseRevisionReceipt {
    status: AtomicU8,
    runtime_revision: AtomicU64,
    boundary_tick: AtomicI64,
    completed_steps: AtomicUsize,
    expected_steps: usize,
}

impl SparseRevisionReceipt {
    fn new(expected_steps: usize) -> Self {
        Self {
            status: AtomicU8::new(0),
            runtime_revision: AtomicU64::new(0),
            boundary_tick: AtomicI64::new(0),
            completed_steps: AtomicUsize::new(0),
            expected_steps,
        }
    }

    /// Read the current outcome without waiting for the callback.
    #[must_use]
    pub fn status(&self) -> SparseRevisionStatus {
        match self.status.load(Ordering::Acquire) {
            1 => SparseRevisionStatus::Committed,
            2 => SparseRevisionStatus::Superseded,
            _ => SparseRevisionStatus::Pending,
        }
    }

    fn publish_step(&self, runtime_revision: u64, boundary_tick: Ticks) {
        let completed = self.completed_steps.fetch_add(1, Ordering::AcqRel);
        if completed == 0 {
            self.runtime_revision
                .store(runtime_revision, Ordering::Relaxed);
            self.boundary_tick.store(boundary_tick, Ordering::Relaxed);
        }
        if completed.saturating_add(1) >= self.expected_steps {
            self.status.store(1, Ordering::Release);
        }
    }

    fn supersede(&self) {
        let _ = self
            .status
            .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire);
    }
}

impl ActivePerformanceRecorder {
    fn wall_ns(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    fn push_event_at(&mut self, tick: Ticks, wall_ns: u64, event: LiveEvidenceEvent) -> bool {
        let tracked_event = event.clone();
        if !self.log.push_evidence(EvidenceEntry {
            tick,
            wall_ns,
            event,
        }) {
            return false;
        }
        if let LiveEvidenceEvent::RevisionAccepted { revision_id, .. } = &tracked_event {
            self.accepted_at.insert(revision_id.clone(), wall_ns);
        }
        if let LiveEvidenceEvent::RevisionClassified { revision_id, .. } = &tracked_event {
            self.classified_revisions.insert(revision_id.clone());
        }
        if let LiveEvidenceEvent::RevisionQueue {
            revision_id,
            action: RevisionQueueAction::Queued { .. } | RevisionQueueAction::Coalesced { .. },
        } = &tracked_event
        {
            self.queued_revisions.insert(revision_id.clone());
        }
        if let LiveEvidenceEvent::RevisionQueue {
            action: RevisionQueueAction::Coalesced { superseded },
            ..
        } = &tracked_event
        {
            self.accepted_at.remove(superseded);
            self.classified_revisions.remove(superseded);
            self.queued_revisions.remove(superseded);
            self.remove_pending(superseded);
        }
        if let LiveEvidenceEvent::RevisionQueue {
            revision_id,
            action: RevisionQueueAction::Dropped { .. },
        } = &tracked_event
        {
            self.accepted_at.remove(revision_id);
            self.classified_revisions.remove(revision_id);
            self.queued_revisions.remove(revision_id);
        }
        true
    }

    fn push_event(&mut self, tick: Ticks, event: LiveEvidenceEvent) -> bool {
        let wall_ns = self.wall_ns();
        self.push_event_at(tick, wall_ns, event)
    }

    fn register_pending(&mut self, pending: PendingRevisionEvidence) -> bool {
        if self.pending_revisions.len() >= MAX_PENDING_REVISION_EVIDENCE
            || self
                .pending_revision_bytes
                .saturating_add(pending.retained_bytes)
                > self.log.evidence().byte_limit()
        {
            return false;
        }
        self.pending_revision_bytes = self
            .pending_revision_bytes
            .saturating_add(pending.retained_bytes);
        self.pending_revisions.push_back(pending);
        true
    }

    fn remove_pending(&mut self, revision_id: &RevisionId) {
        if let Some(index) = self
            .pending_revisions
            .iter()
            .position(|pending| pending.revision_id == *revision_id)
            && let Some(removed) = self.pending_revisions.remove(index)
        {
            self.pending_revision_bytes = self
                .pending_revision_bytes
                .saturating_sub(removed.retained_bytes);
        }
    }

    fn flush_resolved(&mut self, current_tick: Ticks, finalize_pending: bool) {
        let mut index = 0;
        while index < self.pending_revisions.len() {
            let resolution = {
                let pending = &self.pending_revisions[index];
                match &pending.outcome {
                    PendingRevisionOutcome::Sparse(receipt) => {
                        if receipt.status.load(Ordering::Acquire) == 1 {
                            Some(Ok((
                                receipt.runtime_revision.load(Ordering::Relaxed),
                                receipt.boundary_tick.load(Ordering::Relaxed),
                                receipt.completed_steps.load(Ordering::Acquire),
                            )))
                        } else if receipt.status.load(Ordering::Acquire) == 2 {
                            let completed = receipt.completed_steps.load(Ordering::Acquire);
                            if completed == 0 {
                                Some(Err(
                                    "sparse revision was superseded by a full reload".to_owned()
                                ))
                            } else {
                                Some(Ok((
                                    receipt.runtime_revision.load(Ordering::Relaxed),
                                    receipt.boundary_tick.load(Ordering::Relaxed),
                                    completed,
                                )))
                            }
                        } else if finalize_pending {
                            Some(Err(
                                "recording stopped before sparse boundary commit".to_owned()
                            ))
                        } else {
                            None
                        }
                    }
                    PendingRevisionOutcome::FullReload(receipt) => match (SessionLoadReceipt {
                        inner: Arc::clone(receipt),
                    })
                    .status()
                    {
                        SessionLoadStatus::Committed => Some(Ok((
                            receipt.committed_revision.load(Ordering::Acquire),
                            receipt.committed_tick.load(Ordering::Relaxed),
                            usize::MAX,
                        ))),
                        SessionLoadStatus::Pending if !finalize_pending => None,
                        status => Some(Err(format!("full reload ended with {status:?}"))),
                    },
                }
            };
            let Some(resolution) = resolution else {
                index += 1;
                continue;
            };
            let pending = self
                .pending_revisions
                .remove(index)
                .expect("pending revision index exists");
            self.pending_revision_bytes = self
                .pending_revision_bytes
                .saturating_sub(pending.retained_bytes);
            match resolution {
                Ok((runtime_revision, boundary_tick, completed_steps)) => {
                    let boundary_offset = pending
                        .timing
                        .snapshot()
                        .and_then(|snapshot| snapshot.boundary_committed)
                        .and_then(|duration| u64::try_from(duration.as_nanos()).ok())
                        .unwrap_or_else(|| self.wall_ns().saturating_sub(pending.accepted_wall_ns));
                    let wall_ns = pending.accepted_wall_ns.saturating_add(boundary_offset);
                    let wall_ns = wall_ns.max(pending.admitted_wall_ns.saturating_add(1));
                    let mut state = pending.state;
                    if let RevisionCommitEvidence::Sparse { steps } = &mut state {
                        steps.truncate(completed_steps);
                    }
                    self.push_event_at(
                        boundary_tick,
                        wall_ns,
                        LiveEvidenceEvent::RevisionBoundaryCommitted {
                            revision_id: pending.revision_id.clone(),
                            runtime_revision,
                            state,
                        },
                    );
                    self.accepted_at.remove(&pending.revision_id);
                    self.classified_revisions.remove(&pending.revision_id);
                    self.queued_revisions.remove(&pending.revision_id);
                }
                Err(reason) => {
                    self.push_event(
                        current_tick,
                        LiveEvidenceEvent::RevisionQueue {
                            revision_id: pending.revision_id,
                            action: RevisionQueueAction::Dropped { reason },
                        },
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn register_pending_revision_in_recorder(
    recorder: &Mutex<Option<ActivePerformanceRecorder>>,
    tick: Ticks,
    revision_id: RevisionId,
    timing: LiveRevisionTiming,
    classification: RevisionClassification,
    queue_depth: usize,
    outcome: PendingRevisionOutcome,
    state: RevisionCommitEvidence,
) -> bool {
    let Ok(mut recorder) = recorder.lock() else {
        return true;
    };
    let Some(active) = recorder.as_mut() else {
        return true;
    };
    active.flush_resolved(tick, false);
    if !active.accepted_at.contains_key(&revision_id) {
        active.push_event(
            tick,
            LiveEvidenceEvent::RevisionAccepted {
                revision_id: revision_id.clone(),
                parent_revision_id: None,
                source_hash: String::new(),
            },
        );
    }
    if !active.classified_revisions.contains(&revision_id) {
        active.push_event(
            tick,
            LiveEvidenceEvent::RevisionClassified {
                revision_id: revision_id.clone(),
                classification,
            },
        );
    }
    let retained_bytes = serde_json::to_vec(&state).map_or(usize::MAX, |bytes| bytes.len());
    if active.pending_revisions.len() >= MAX_PENDING_REVISION_EVIDENCE
        || active.pending_revision_bytes.saturating_add(retained_bytes)
            > active.log.evidence().byte_limit()
    {
        active.push_event(
            tick,
            LiveEvidenceEvent::RevisionQueue {
                revision_id,
                action: RevisionQueueAction::Dropped {
                    reason: "performance evidence queue is full".to_owned(),
                },
            },
        );
        return false;
    }
    if !active.queued_revisions.contains(&revision_id) {
        active.push_event(
            tick,
            LiveEvidenceEvent::RevisionQueue {
                revision_id: revision_id.clone(),
                action: RevisionQueueAction::Queued {
                    depth: u32::try_from(queue_depth).unwrap_or(u32::MAX),
                },
            },
        );
    }
    let accepted_wall_ns = active
        .accepted_at
        .get(&revision_id)
        .copied()
        .unwrap_or_else(|| active.wall_ns());
    let admitted_wall_ns = active.wall_ns();
    active.register_pending(PendingRevisionEvidence {
        revision_id,
        accepted_wall_ns,
        admitted_wall_ns,
        timing,
        outcome,
        state,
        retained_bytes,
    })
}

fn cancel_pending_revision_in_recorder(
    recorder: &Mutex<Option<ActivePerformanceRecorder>>,
    tick: Ticks,
    revision_id: &RevisionId,
    reason: String,
) {
    let Ok(mut recorder) = recorder.lock() else {
        return;
    };
    let Some(active) = recorder.as_mut() else {
        return;
    };
    active.remove_pending(revision_id);
    active.push_event(
        tick,
        LiveEvidenceEvent::RevisionQueue {
            revision_id: revision_id.clone(),
            action: RevisionQueueAction::Dropped { reason },
        },
    );
}

/// Spawn the dedicated teardown thread and return its shutdown flag,
/// join handle, and the bounded sender the audio thread posts old
/// session state to. The thread deactivates and drops each handed-over
/// session + plugin sidecar off the cpal callback.
fn spawn_teardown_thread() -> (
    Arc<AtomicBool>,
    std::thread::JoinHandle<()>,
    Sender<TeardownItem>,
) {
    // Sized for the realistic session-swap rate: reloads are driven by
    // the control thread at human pace and the thread drains promptly,
    // so this never fills in practice.
    let (tx, rx) = bounded::<TeardownItem>(64);
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_thread = shutdown.clone();
    let handle = std::thread::Builder::new()
        .name("neume-plugin-teardown".to_owned())
        .spawn(move || {
            loop {
                match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                    Ok(item) => drain_teardown_item(item),
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        if shutdown_thread.load(Ordering::Acquire) {
                            break;
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                }
            }
            // Drain any stragglers queued right before shutdown so a
            // swap that raced the quit still tears down cleanly.
            while let Ok(item) = rx.try_recv() {
                drain_teardown_item(item);
            }
        })
        .expect("spawn plugin-teardown thread");
    (shutdown, handle, tx)
}

/// Owns the midir MIDI input connection and the slave-side PLL.
/// Dropping the handle closes the connection.
struct SlaveClockHandle {
    /// The runtime only keeps this connection alive. A mutex makes the
    /// owning handle shareable on ALSA, where the connection is Send
    /// but is not Sync. Clock callbacks never acquire this mutex.
    _conn: Mutex<midir::MidiInputConnection<()>>,
}

impl LiveRuntime {
    /// Build and start a runtime. Resolves the caller-supplied audio profile
    /// and any external MIDI ports referenced by the session (or
    /// requested via [`RuntimeOptions::external_midi_ports`]); the
    /// transport starts stopped - call [`play`](Self::play) once the
    /// caller is ready.
    pub fn start(session: Session, options: &RuntimeOptions) -> Result<Self, RuntimeError> {
        let plugins = LivePlugins::empty_for(session.tracks.len());
        Self::start_with_plugins(session, plugins, options)
    }

    /// Build and start a runtime with a pre-built plugin-instrument
    /// sidecar. Use this when the session was lifted from a parsed
    /// `neume_dsl::Program` so VST3 / CLAP buses have their hosts
    /// instantiated and `param ... = ...` mappings compiled.
    pub fn start_with_plugins(
        session: Session,
        plugins: LivePlugins,
        options: &RuntimeOptions,
    ) -> Result<Self, RuntimeError> {
        Self::start_with_plugins_inner(session, plugins, options, None, None)
    }

    /// Start with a caller-owned Link provider on the runtime's existing pulse
    /// boundary. Select it with [`Self::enable_link`] once the host is ready.
    pub fn start_with_link(
        session: Session,
        plugins: LivePlugins,
        options: &RuntimeOptions,
        link: Arc<LinkSync>,
    ) -> Result<Self, RuntimeError> {
        Self::start_with_plugins_inner(session, plugins, options, None, Some(link))
    }

    fn start_with_plugins_inner(
        mut session: Session,
        mut plugins: LivePlugins,
        options: &RuntimeOptions,
        window_handle: Option<WindowManagerHandle>,
        link: Option<Arc<LinkSync>>,
    ) -> Result<Self, RuntimeError> {
        // Resolve every authored and invocation field against one factual
        // catalog before constructing transport, MIDI, plugins, or streams.
        // Any missing profile or unsupported field therefore fails with no
        // live transport side effects.
        let audio_catalog = enumerate_audio_devices();
        let audio_plan = resolve_runtime_audio_plan(&session, options, &audio_catalog)?;
        let registry = load_device_registry(&options.device_profile_dir)?;
        resolve_session_devices(&mut session, &registry)?;
        let hardware_output_map = resolve_hardware_output_map(&session, &audio_plan.output)?;
        let hardware_input_map = audio_plan
            .input
            .as_ref()
            .map(|input| resolve_hardware_input_map(&session, input))
            .transpose()?
            .flatten();
        let mapped_output = hardware_output_map.is_some();
        let input_channel_map = hardware_input_map
            .as_ref()
            .map(|map| map.channel_map().clone());
        let device_sample_rate = audio_plan.output.sample_rate_hz as f32;
        let device_max_frames = audio_plan.output.buffer_frames.unwrap_or(4096) as usize;
        let clock_plan = audio_plan.clock_plan()?;
        let logical_input_channels = audio_plan.input.as_ref().map(|endpoint| {
            hardware_input_map
                .as_ref()
                .map_or(endpoint.channels, |map| {
                    map.channel_map().logical_channels()
                })
        });
        let PreparedInputClockBridge {
            producer: input_bridge_producer,
            consumer: input_clock_bridge,
            telemetry: audio_bridge_telemetry,
            logical_channels: bridged_input_channels,
        } = prepare_input_clock_bridge(&clock_plan, logical_input_channels, device_max_frames)?;
        plugins.prepare_for_device(session.tracks.len(), device_sample_rate, device_max_frames)?;
        validate_session_routes(
            &session,
            &plugins,
            session
                .routes
                .iter()
                .chain(&options.extra_midi_routes)
                .filter(|route| route.cc_map.is_some()),
        )?;
        let initial_mapping_states = plugins.parameter_mapping_states(&session)?;
        let authored = AuthoredState::capture(
            &session,
            plugins.plugin_instances(),
            &initial_mapping_states,
        )?;
        let synth_opt = options
            .enable_builtin_synth
            .then(|| prepare_session_synth(&session, device_sample_rate))
            .transpose()?;
        let transport = Transport::new();
        transport.set_meter(session.meter.beats_per_bar, session.meter.beat_unit);
        transport.set_cycle_ticks(session.bar_ticks(transport.ppq()));
        // Seed the tempo map first: if the session carries any tempo
        // points the runtime adopts the full map. An explicit
        // `initial_bpm` override (live UI knob) then collapses the
        // map to a constant, matching the existing UX.
        let session_tempo = build_runtime_tempo_map(&session.tempo_map);
        if session_tempo.point_count() > 1
            || session_tempo
                .points()
                .next()
                .is_some_and(|p| (p.bpm - neume_engine::DEFAULT_BPM).abs() > 1e-9)
        {
            transport.set_tempo_map(session_tempo);
        }
        if options.initial_bpm > 0.0 {
            transport.set_bpm(options.initial_bpm);
        }

        let metrics = Arc::new(Metrics::new());
        metrics
            .track_count
            .store(session.tracks.len(), Ordering::Relaxed);

        // Auto-derive MIDI ports from session.tracks if none requested.
        let ports = derive_midi_ports(&session, &options.external_midi_ports);

        // Try to open an external MidiSink for any ports the session
        // requests. `MidiSink::open` returns Ok even when zero ports
        // matched, so we additionally inspect `open_ports()` to know
        // whether anything real is connected. When nothing is, the
        // runtime routes `midi:*` destinations to the built-in synth
        // so the program is still audible.
        let mut engine_builder = Engine::new(transport.clone());
        let mut external_midi_open = false;
        let mut opened_ports: Vec<String> = Vec::new();
        if !ports.is_empty() {
            let port_refs: Vec<&str> = ports.iter().map(String::as_str).collect();
            match MidiSink::open(&port_refs) {
                Ok(sink) => {
                    opened_ports = sink.open_ports().to_vec();
                    if opened_ports.is_empty() {
                        for requested_port in &ports {
                            metrics.diagnostics.record_control(
                                RuntimeDiagnostic::EndpointDegraded {
                                    endpoint: RuntimeEndpointIdentity::MidiOutput {
                                        requested_port: requested_port.clone(),
                                    },
                                    stage: RuntimeStartupStage::Resolve,
                                    reason: RuntimeDegradationReason::NoMatch,
                                    fallback: RuntimeFallback::BuiltinSynth,
                                },
                            );
                        }
                    } else {
                        engine_builder = engine_builder.with_midi(sink);
                        external_midi_open = true;
                    }
                }
                Err(_error) => {
                    for requested_port in &ports {
                        metrics
                            .diagnostics
                            .record_control(RuntimeDiagnostic::EndpointDegraded {
                                endpoint: RuntimeEndpointIdentity::MidiOutput {
                                    requested_port: requested_port.clone(),
                                },
                                stage: RuntimeStartupStage::Open,
                                reason: RuntimeDegradationReason::OpenFailed,
                                fallback: RuntimeFallback::BuiltinSynth,
                            });
                    }
                }
            }
        }

        // Open one OSC sink per distinct remote `host:port` named by an
        // osc bus, and register every osc-bus destination string with it
        // so the engine forwards notes on that bus to the right address.
        for (remote, destinations) in collect_osc_buses(&session) {
            match OscSink::open("0.0.0.0:0", &remote) {
                Ok(sink) => {
                    engine_builder = engine_builder.with_osc_bus(destinations, sink);
                }
                Err(_error) => {
                    metrics
                        .diagnostics
                        .record_control(RuntimeDiagnostic::EndpointDegraded {
                            endpoint: RuntimeEndpointIdentity::OscOutput { remote },
                            stage: RuntimeStartupStage::Open,
                            reason: RuntimeDegradationReason::OpenFailed,
                            fallback: RuntimeFallback::DropEvents,
                        });
                }
            }
        }

        let engine: Arc<Engine> = Arc::new(engine_builder);
        engine.set_click_enabled(session.click_default_enabled);

        let (cmd_tx, cmd_rx) = command_channel(256);

        // Install the provider-neutral Link boundary. The public MIT build
        // deliberately has no provider, but timing consumers still see the
        // same selectable pulse coproduct and an application can supply a
        // separately licensed provider at its composition boundary.
        let link = link.unwrap_or_else(|| Arc::new(LinkSync::unavailable(transport.bpm())));
        let pulse = Arc::new(PulseClock::with_link(transport.clone(), link));
        let mut launcher = Launcher::with_pulse(pulse.clone());
        let session_for_audio = session;

        // A split-clock recorder accepts blocks only after the bridge renders
        // them in the authoritative output domain. A shared-device recorder
        // is installed from the ring consumer after transactional start.
        let audio_recorder = bridged_input_channels
            .filter(|_| input_clock_bridge.is_some())
            .map(|channels| LoopRecorder::new_push(channels, audio_plan.output.sample_rate_hz))
            .transpose()?;
        let (rec_tx, rec_rx) = crossbeam_channel::bounded::<FinishedRecording>(32);
        // Track the currently-recording (track index, take counter)
        // so disarm can finalise and send the result through rec_tx.
        let active_recording: Option<usize> = None;
        let take_counter: u32 = 0;

        // Pre-queue the arrangement so the audio thread fires every
        // section at its declared `start_bar` once the transport
        // crosses that tick. Looping arrangements wrap themselves at
        // `max(end_bar)` so the whole piece repeats; otherwise the
        // launcher just empties after the last section and the
        // transport keeps ticking silently.
        if options.auto_start_arrangement && !session_for_audio.arrangement.is_empty() {
            let bar_ticks = session_for_audio.bar_ticks(transport.ppq());
            for sect in session_for_audio.arrangement.clone() {
                let _ = launcher.launch_scene_at(
                    &session_for_audio,
                    sect.scene_index,
                    Ticks::from(sect.start_bar) * bar_ticks,
                    sect.intensity,
                );
            }
            if options.loop_arrangement {
                let total = session_for_audio
                    .arrangement
                    .iter()
                    .map(|s| s.end_bar)
                    .max()
                    .unwrap_or(0);
                if total > 0 {
                    let total_ticks = Ticks::from(total) * bar_ticks;
                    // Schedule a second pass; users hitting `Play`
                    // again is the standard "loop the piece" gesture,
                    // so this is a coarse approximation that buys one
                    // extra iteration without follow-up wiring.
                    for sect in session_for_audio.arrangement.clone() {
                        let _ = launcher.launch_scene_at(
                            &session_for_audio,
                            sect.scene_index,
                            Ticks::from(sect.start_bar) * bar_ticks + total_ticks,
                            sect.intensity,
                        );
                    }
                }
            }
        }
        // Build the mixer and every callback scratch vector at the exact
        // negotiated device facts before the stream starts.
        let mut mixdown = MixDown::new(device_sample_rate, device_max_frames);
        mixdown.rebuild(&session_for_audio);

        let track_count = session_for_audio.tracks.len();
        let initial_tuning_ids = std::array::from_fn(|_| session_for_audio.tuning.clone());
        let scratch = prepare_audio_scratch(
            track_count,
            device_max_frames,
            engine
                .dispatch_buffer_capacity()
                .saturating_add(initial_mapping_states.len())
                .saturating_add(16),
        );
        // Resolve master-side MIDI-clock: CLI override first, then a
        // `@midi-clock master on '<port>'` decl in the session.
        let master_port = options.midi_clock_master.clone().or_else(|| {
            session_for_audio
                .midi_clocks
                .iter()
                .find(|c| c.role == "master")
                .map(|c| c.port.clone())
        });
        let master_cfg = master_port.as_ref().map(|port| {
            session_for_audio
                .midi_clocks
                .iter()
                .find(|c| c.role == "master")
                .cloned()
                .unwrap_or_else(|| MidiClockSessionConfig {
                    role: "master".into(),
                    port: port.clone(),
                    send_transport: true,
                    pll_bandwidth: 0.1,
                    offset_ms: 0.0,
                })
        });
        let clock_out: Option<MasterClockState> = master_cfg
            .as_ref()
            .and_then(|config| open_master_clock(config, metrics.as_ref()));
        // Whether a master clock exists is fixed here: `clock_out` is
        // opened once and never reopened, so the control side can read
        // this without locking the audio world.
        let has_clock_master = clock_out.is_some();

        // Resolve slave-side MIDI-clock similarly. The actual
        // connection is opened after the world is constructed so
        // the callback can capture the snapshot atomic.
        let slave_port = options.midi_clock_slave.clone().or_else(|| {
            session_for_audio
                .midi_clocks
                .iter()
                .find(|c| c.role == "slave")
                .map(|c| c.port.clone())
        });
        let slave_cfg = slave_port.as_ref().map(|port| {
            session_for_audio
                .midi_clocks
                .iter()
                .find(|c| c.role == "slave")
                .cloned()
                .unwrap_or_else(|| MidiClockSessionConfig {
                    role: "slave".into(),
                    port: port.clone(),
                    send_transport: true,
                    pll_bandwidth: 0.1,
                    offset_ms: 0.0,
                })
        });

        let world = Arc::new(AudioWorldCell::new(AudioWorld {
            synth_opt,
            out_buf: scratch.out_buf,
            dispatch_scratch: Vec::with_capacity(engine.dispatch_buffer_capacity()),
            kernel_event_scratch: Vec::with_capacity(engine.dispatch_buffer_capacity()),
            mixdown,
            mixdown_sample_rate: device_sample_rate,
            hardware_output_map,
            hardware_input_map,
            input_clock_bridge,
            input_levels: None,
            launcher,
            pending_swaps: Vec::with_capacity(MAX_PENDING_SCHEDULE_SWAPS),
            deferred_session_load: None,
            session: session_for_audio,
            session_revision: 0,
            state_epoch: 0,
            authored,
            manual_override_provenance: ManualOverrideProvenance::default(),
            synth_tuning_ids: initial_tuning_ids,
            audio_recorder,
            active_recording,
            take_counter,
            plugins,
            plugin_track_bufs: scratch.plugin_track_bufs,
            plugin_event_scratch: scratch.plugin_event_scratch,
            plugin_silent_input: scratch.plugin_silent_input,
            send_effect_scratch: scratch.send_effect_scratch,
            pending_plugin_silence: false,
            monitor_taps: None,
            audio_output_tap: None,
            extra_routes: options.extra_midi_routes.clone(),
            plugin_gui_windows: std::collections::HashMap::new(),
            pending_plugin_gui_windows: HashMap::new(),
            plugin_gui_epoch: 0,
            clock_out,
            plugins_generation: 0,
            deferred_teardown: Vec::with_capacity(MAX_DEFERRED_TEARDOWNS),
        }));
        // Publish an initial plugin snapshot before the cpal callback
        // starts so control-side readers see the loaded instruments
        // immediately, without waiting for the first audio block.
        let world_snapshot = {
            let guard = match world.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            Arc::new(WorldSnapshotCell::from_pointee(build_world_snapshot(
                &guard,
            )))
        };
        // Open one MIDI input per session input declaration plus any
        // CLI-supplied extras. Failure to match a port is non-fatal:
        // we still register the bundle with `input = None` so the rest
        // of the session can run and the UI can show the missing port.
        let midi_inputs = Arc::new(MidiInputs::new());
        {
            let mut guard = midi_inputs.bundles.lock().expect("midi inputs poisoned");
            // Session-declared inputs first, then CLI extras.
            let session_inputs = world
                .lock()
                .map(|w| w.session.inputs.clone())
                .unwrap_or_default();
            for src in session_inputs {
                let bundle = open_input_bundle(
                    &src.name,
                    &src.port,
                    src.channel,
                    midi_inputs.event_clock.clone(),
                    metrics.as_ref(),
                );
                guard.push(bundle);
            }
            for (name, port, channel) in &options.extra_midi_inputs {
                let bundle = open_input_bundle(
                    name,
                    port,
                    *channel,
                    midi_inputs.event_clock.clone(),
                    metrics.as_ref(),
                );
                guard.push(bundle);
            }
        }

        // Spawn the dedicated teardown thread before the cpal callback
        // opens so a session swap on the very first block already has a
        // consumer draining the hand-off channel.
        let (teardown_shutdown, teardown_handle, teardown_tx) = spawn_teardown_thread();

        let deps = AudioDeps {
            transport: transport.clone(),
            pulse: pulse.clone(),
            engine: engine.clone(),
            metrics: metrics.clone(),
            cmd_rx,
            cmd_tx_self: cmd_tx.clone(),
            rec_tx,
            enable_synth: options.enable_builtin_synth,
            external_midi_open,
            midi_inputs: midi_inputs.clone(),
            window_handle: window_handle.clone(),
            world: Some(world.clone()),
            world_snapshot: world_snapshot.clone(),
            teardown_tx,
        };

        let block_fn = make_block_fn(world.clone(), deps.clone(), None);
        let prepared_audio = PreparedAudioIo::prepare_negotiated_with_channel_maps(
            &audio_plan,
            &transport,
            block_fn,
            neume_rt::AudioTelemetry::default(),
            options.audio_input_buffer_frames,
            mapped_output,
            input_channel_map,
            input_bridge_producer,
        )?;
        let active_audio = prepared_audio.start()?;
        let audio_clock_plan = active_audio.clock_plan.clone();
        let audio_sink = active_audio.output;
        let audio_input = active_audio.input;
        if let Some(input) = &audio_input {
            let mut guard = match world.lock() {
                Ok(guard) => guard,
                Err(error) => error.into_inner(),
            };
            guard.input_levels = Some(input.levels());
            if let Some(consumer) = active_audio.input_consumer {
                guard.audio_recorder = Some(LoopRecorder::new(consumer, input.sample_rate()));
            }
        }

        // Open the slave-side MIDI input after the transport is
        // already running so any clock bytes that arrive in the gap
        // between session start and PLL handoff get consumed
        // immediately rather than silently dropped.
        let (clock_in_snapshot, clock_in_thread) = match slave_cfg.as_ref() {
            Some(cfg) => open_slave_clock(cfg, &transport, &cmd_tx, metrics.as_ref()),
            None => (None, None),
        };
        if let Some(snapshot) = clock_in_snapshot.as_ref() {
            pulse.install_midi_clock(snapshot.clone());
            pulse.set_authority(ClockAuthority::MidiClock);
        }

        Ok(Self {
            audio_sink,
            audio_input,
            audio_recovery: AudioRecoveryCoordinator::new(audio_plan.clone()),
            audio_recovery_epoch: Instant::now(),
            audio_fault_context: None,
            audio_clock_plan: audio_clock_plan.clone(),
            audio_bridge_telemetry,
            audio_clock_drift: Mutex::new(
                audio_clock_plan
                    .input_rate_hz
                    .map(|input_rate| {
                        ClockDriftMeter::new(input_rate, audio_clock_plan.output_rate_hz)
                    })
                    .transpose()?,
            ),
            audio_round_trip: Mutex::new(None),
            audio_input_buffer_frames: options.audio_input_buffer_frames,
            device_profile_dir: options.device_profile_dir.clone(),
            metrics,
            cmd_tx,
            recordings_rx: rec_rx,
            external_midi_ports: opened_ports,
            world,
            world_snapshot,
            deps,
            transport,
            pulse,
            midi_inputs,
            undo_manager: Mutex::new(UndoManager::new()),
            performance_recorder: Mutex::new(None),
            window_handle,
            has_clock_master,
            clock_in_snapshot,
            _clock_in_thread: clock_in_thread,
            teardown_shutdown,
            teardown_handle: Some(teardown_handle),
        })
    }

    /// Snapshot of the slave-side PLL when the session is slaved to
    /// an external master. Returns `None` for master / standalone
    /// runtimes.
    #[must_use]
    pub fn clock_in_snapshot(&self) -> Option<Arc<ClockInSnapshot>> {
        self.clock_in_snapshot.clone()
    }

    /// `true` when a master-side `@midi-clock` was wired into this
    /// runtime. Display-only observation read from a value captured at
    /// construction, so it never locks the audio world.
    #[must_use]
    pub fn has_clock_master(&self) -> bool {
        self.has_clock_master
    }

    /// Arm append-only performance recording on the control thread.
    ///
    /// Starting again replaces the prior in-memory recording. Call
    /// [`Self::stop_recording`] first when the current word must be kept.
    pub fn start_recording(&self, header: LogHeader) {
        let mut started = false;
        if let Ok(mut recorder) = self.performance_recorder.lock() {
            *recorder = Some(ActivePerformanceRecorder {
                log: PerformanceLog::new(header),
                started: Instant::now(),
                accepted_at: BTreeMap::new(),
                classified_revisions: BTreeSet::new(),
                queued_revisions: BTreeSet::new(),
                pending_revisions: VecDeque::with_capacity(MAX_PENDING_REVISION_EVIDENCE),
                pending_revision_bytes: 0,
            });
            started = true;
        }
        if started {
            self.record_audio_clock_evidence(AudioClockEvidencePhase::Started);
        }
    }

    /// Stop recording and return the completed command word.
    #[must_use]
    pub fn stop_recording(&self) -> Option<PerformanceLog> {
        self.record_audio_clock_evidence(AudioClockEvidencePhase::Final);
        self.performance_recorder
            .lock()
            .ok()
            .and_then(|mut recorder| {
                recorder.take().map(|mut active| {
                    active.flush_resolved(self.transport.tick(), true);
                    active.log
                })
            })
    }

    fn record_delivered_command(&self, command: Option<LoggedCommand>) {
        let Some(command) = command else {
            return;
        };
        let Ok(mut recorder) = self.performance_recorder.lock() else {
            return;
        };
        let Some(active) = recorder.as_mut() else {
            return;
        };
        active.flush_resolved(self.transport.tick(), false);
        active.log.push_command(LogEntry {
            tick: self.transport.tick(),
            wall_ns: u64::try_from(active.started.elapsed().as_nanos()).unwrap_or(u64::MAX),
            cmd: command,
        });
    }

    /// Append one control-side revision event to the active performance word.
    ///
    /// The lane is bounded by the performance-log limits. This method also
    /// harvests completed callback receipts before appending the new event.
    /// It returns `false` when recording is not active or the event itself is
    /// larger than the configured evidence byte bound.
    pub fn record_live_evidence(&self, event: LiveEvidenceEvent) -> bool {
        let Ok(mut recorder) = self.performance_recorder.lock() else {
            return false;
        };
        let Some(active) = recorder.as_mut() else {
            return false;
        };
        let tick = self.transport.tick();
        active.flush_resolved(tick, false);
        active.push_event(tick, event)
    }

    /// Record source acceptance through the bounded control-side evidence API.
    pub fn record_revision_accepted(
        &self,
        revision_id: RevisionId,
        parent_revision_id: Option<RevisionId>,
        source_hash: impl Into<String>,
    ) -> bool {
        self.record_live_evidence(LiveEvidenceEvent::RevisionAccepted {
            revision_id,
            parent_revision_id,
            source_hash: source_hash.into(),
        })
    }

    /// Record a rejected last-known-good revision and its terminal drop.
    pub fn record_revision_rejected(
        &self,
        revision_id: RevisionId,
        reason: impl Into<String>,
    ) -> bool {
        let reason = reason.into();
        let classified = self.record_live_evidence(LiveEvidenceEvent::RevisionClassified {
            revision_id: revision_id.clone(),
            classification: RevisionClassification::RejectedLastKnownGood,
        });
        let dropped = self.record_live_evidence(LiveEvidenceEvent::RevisionQueue {
            revision_id,
            action: RevisionQueueAction::Dropped { reason },
        });
        classified && dropped
    }

    /// Record a queue/coalescing decision made before runtime admission.
    pub fn record_revision_queue_action(
        &self,
        revision_id: RevisionId,
        action: RevisionQueueAction,
    ) -> bool {
        self.record_live_evidence(LiveEvidenceEvent::RevisionQueue {
            revision_id,
            action,
        })
    }

    /// Publish one lifecycle transition from an existing edge adapter.
    ///
    /// Adapter owners call this from their control thread. Audio callbacks do
    /// not lock, allocate, or serialize performance evidence.
    pub fn record_adapter_lifecycle(
        &self,
        adapter_id: impl Into<String>,
        adapter_kind: impl Into<String>,
        phase: AdapterLifecyclePhase,
        detail: Option<String>,
    ) -> bool {
        self.record_live_evidence(LiveEvidenceEvent::AdapterLifecycle {
            adapter_id: adapter_id.into(),
            adapter_kind: adapter_kind.into(),
            phase,
            detail,
        })
    }

    /// Harvest completed sparse and full-reload callback receipts.
    ///
    /// Hosts with a control loop can call this after polling their normal
    /// runtime receipts. [`Self::stop_recording`] performs a final harvest.
    pub fn flush_recording_evidence(&self) {
        if let Ok(mut recorder) = self.performance_recorder.lock()
            && let Some(active) = recorder.as_mut()
        {
            active.flush_resolved(self.transport.tick(), false);
        }
    }

    fn register_pending_revision(
        &self,
        revision_id: RevisionId,
        timing: LiveRevisionTiming,
        classification: RevisionClassification,
        queue_depth: usize,
        outcome: PendingRevisionOutcome,
        state: RevisionCommitEvidence,
    ) -> bool {
        register_pending_revision_in_recorder(
            &self.performance_recorder,
            self.transport.tick(),
            revision_id,
            timing,
            classification,
            queue_depth,
            outcome,
            state,
        )
    }

    fn cancel_pending_revision(&self, revision_id: &RevisionId, reason: String) {
        cancel_pending_revision_in_recorder(
            &self.performance_recorder,
            self.transport.tick(),
            revision_id,
            reason,
        );
    }

    /// Build and start a runtime wired to a main-thread window manager
    /// so [`LiveRuntime::open_plugin_gui`] can actually open a plugin
    /// view. When the caller has no main-thread loop, use
    /// [`LiveRuntime::start_with_plugins`] instead; the GUI open will
    /// surface a diagnostic and do nothing.
    pub fn start_with_plugins_and_windows(
        session: Session,
        plugins: LivePlugins,
        options: &RuntimeOptions,
        window_handle: WindowManagerHandle,
    ) -> Result<Self, RuntimeError> {
        Self::start_with_plugins_inner(session, plugins, options, Some(window_handle), None)
    }

    /// `true` when the runtime was started with a main-thread window
    /// manager; used by the TUI / CLI to gate the `:gui` commands.
    #[must_use]
    pub fn has_window_manager(&self) -> bool {
        self.window_handle.is_some()
    }

    /// Names of currently-open MIDI input ports (one entry per session
    /// input declaration; ports that failed to match report the
    /// requested substring with a `(missing)` suffix).
    #[must_use]
    pub fn midi_input_ports(&self) -> Vec<String> {
        let guard = match self.midi_inputs.bundles.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard
            .iter()
            .map(|b| {
                let connected = b.input.as_ref().is_some_and(|i| !i.open_ports().is_empty());
                if connected {
                    let real = b
                        .input
                        .as_ref()
                        .map_or_else(String::new, |i| i.open_ports().join(", "));
                    format!("{}: {real}", b.name)
                } else {
                    format!("{}: {} (missing)", b.name, b.requested_port)
                }
            })
            .collect()
    }

    /// Inject a synthetic MIDI input event into the named source. Used
    /// by the CLI / TUI / tests to drive the runtime deterministically
    /// without a real MIDI device. Returns `false` if no input with
    /// that name was opened.
    pub fn inject_midi_input(&self, source: &str, message: MidiInputMessage) -> bool {
        let guard = match self.midi_inputs.bundles.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        for bundle in guard.iter() {
            if bundle.name == source
                && let Some(inp) = &bundle.input
            {
                inp.inject(MidiInputEvent {
                    port: bundle.name.clone(),
                    timestamp_ns: 0,
                    message,
                });
                return true;
            }
        }
        false
    }

    /// Per-input activity counter (events received since runtime
    /// start). One entry per session input, in declaration order.
    #[must_use]
    pub fn midi_input_activity(&self) -> Vec<(String, u64)> {
        let guard = match self.midi_inputs.bundles.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard
            .iter()
            .map(|b| (b.name.clone(), b.activity.load(Ordering::Relaxed)))
            .collect()
    }

    /// Add a route at runtime. The audio thread picks it up at the
    /// start of the next block.
    pub fn add_midi_route(&self, route: crate::session::InputRoute) {
        if let Ok(mut guard) = self.world.lock() {
            guard.extra_routes.push(route);
            guard.state_epoch = guard.state_epoch.wrapping_add(1);
        }
    }

    /// Clear all CLI / TUI-added routes (does not touch session-declared
    /// routes).
    pub fn clear_extra_midi_routes(&self) {
        if let Ok(mut guard) = self.world.lock() {
            guard.extra_routes.clear();
            guard.state_epoch = guard.state_epoch.wrapping_add(1);
        }
    }

    /// Start the transport. The audio thread handles any session-authored
    /// count-in and the transport start as one admitted `Play` command.
    pub fn play(&self) {
        let _ = self.try_play();
    }

    /// Try to admit a transport start to the bounded command channel.
    ///
    /// Returns `false` without blocking when the channel is saturated.
    #[must_use]
    pub fn try_play(&self) -> bool {
        self.nudge(Command::Play)
    }

    /// Stop the transport.
    pub fn stop(&self) {
        let _ = self.try_stop();
    }

    /// Try to admit a transport stop without blocking.
    #[must_use]
    pub fn try_stop(&self) -> bool {
        self.nudge(Command::Stop)
    }

    /// Stop and rewind to tick 0.
    pub fn rewind(&self) {
        let _ = self.try_rewind();
    }

    /// Try to admit a transport rewind without blocking.
    #[must_use]
    pub fn try_rewind(&self) -> bool {
        self.nudge(Command::Rewind)
    }

    /// Stop and jump the transport to the start of `bar`. Re-arms
    /// every arrangement scene at or after that bar so a subsequent
    /// `play` resumes the arrangement from that position.
    pub fn seek_to_bar(&self, bar: u32) -> Result<(), crate::AnytimeRuntimeError> {
        let guard = match self.world.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let tick = Ticks::from(bar) * guard.session.bar_ticks(self.transport.ppq());
        guard.session.validate_anytime_seek(tick)?;
        drop(guard);
        self.nudge(Command::SeekToBar { bar });
        Ok(())
    }

    /// Stop and jump the transport to absolute `tick`. Otherwise
    /// identical to [`Self::seek_to_bar`].
    pub fn seek_to_tick(&self, tick: Ticks) -> Result<(), crate::AnytimeRuntimeError> {
        let guard = match self.world.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.session.validate_anytime_seek(tick)?;
        drop(guard);
        self.nudge(Command::SeekToTick { tick });
        Ok(())
    }

    /// Steer one audible anytime solver at the session's next launch
    /// boundary.
    ///
    /// This is a control-side operation: the worker command is stamped
    /// immediately with an absolute tick, while its audible effect remains
    /// muted until a certified incumbent for that revision is available.
    pub fn edit_anytime_solver(
        &self,
        voice: &str,
        edit: neume_solve::Edit,
    ) -> Result<Ticks, crate::AnytimeRuntimeError> {
        let guard = match self.world.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard
            .launcher
            .edit_anytime_solver(&guard.session, voice, self.transport.tick(), edit)
    }

    /// Retract one previously posted solver constraint at the next launch
    /// boundary.
    pub fn retract_anytime_constraint(
        &self,
        voice: &str,
        constraint_id: u64,
    ) -> Result<Ticks, crate::AnytimeRuntimeError> {
        self.edit_anytime_solver(
            voice,
            neume_solve::Edit::Retract(neume_solve::ConstraintId(constraint_id)),
        )
    }

    /// Set BPM. Collapses the active tempo map to a constant.
    pub fn set_bpm(&self, bpm: f64) {
        let _ = self.try_set_bpm(bpm);
    }

    /// Try to admit a BPM change without blocking.
    #[must_use]
    pub fn try_set_bpm(&self, bpm: f64) -> bool {
        self.nudge(Command::SetBpm(bpm))
    }

    /// Replace the active tempo automation map. The audio thread
    /// swaps the underlying `ArcSwap` so subsequent reads see the new
    /// map atomically.
    pub fn set_tempo_map(&self, map: RtTempoMap) {
        self.nudge(Command::SetTempoMap(map));
    }

    /// Enable or disable the click track.
    pub fn set_click_enabled(&self, enabled: bool) {
        let _ = self.try_set_click_enabled(enabled);
    }

    /// Try to admit a click-enable change without blocking.
    #[must_use]
    pub fn try_set_click_enabled(&self, enabled: bool) -> bool {
        self.nudge(Command::SetClickEnabled(enabled))
    }

    /// Set the click volume in dB.
    pub fn set_click_volume(&self, db: f32) {
        self.nudge(Command::SetClickVolume(db));
    }

    /// Set the click sine frequencies (Hz) for regular and accent
    /// beats.
    pub fn set_click_frequency(&self, regular: f32, accent: f32) {
        self.nudge(Command::SetClickFrequency { regular, accent });
    }

    /// Set the 1-based accent-beat index inside a bar.
    pub fn set_click_accent_on(&self, beat: u32) {
        self.nudge(Command::SetClickAccentOn(beat));
    }

    /// Arm a count-in of `bars` bars before the next play.
    pub fn arm_count_in(&self, bars: u32) {
        self.nudge(Command::ArmCountIn(bars));
    }

    /// Cut every sounding note without stopping the transport. The
    /// built-in synth receives an all-notes-off and the plugin
    /// instruments are armed for a soft silence on their next process
    /// block; the play-head keeps rolling.
    pub fn midi_panic(&self) {
        let _ = self.try_midi_panic();
    }

    /// Try to admit an all-notes-off gesture without blocking.
    #[must_use]
    pub fn try_midi_panic(&self) -> bool {
        self.nudge(Command::MidiPanic)
    }

    /// Launch a single clip.
    pub fn launch_clip(&self, track: usize, scene: usize) {
        self.nudge(Command::LaunchClip { track, scene });
    }

    /// Launch every non-empty slot in a scene column.
    pub fn launch_scene(&self, scene: usize) {
        self.nudge(Command::LaunchScene { scene });
    }

    /// Stop a track.
    pub fn stop_track(&self, track: usize) {
        let _ = self.try_stop_track(track);
    }

    /// Try to admit a track stop without blocking.
    #[must_use]
    pub fn try_stop_track(&self, track: usize) -> bool {
        self.nudge(Command::StopTrack { track })
    }

    /// Set the time signature.
    pub fn set_meter(&self, beats_per_bar: u32, beat_unit: u32) {
        self.nudge(Command::SetMeter {
            beats_per_bar,
            beat_unit,
        });
    }

    /// Replace the launch quantization.
    pub fn set_launch_quantize(&self, q: crate::session::LaunchQuantize) {
        self.nudge(Command::SetLaunchQuantize(q));
    }

    /// Select the beat authority used for launch quantization.
    pub fn set_clock_authority(&self, authority: ClockAuthority) {
        let _ = self.try_set_clock_authority(authority);
    }

    /// Try to admit a beat-authority change without blocking.
    #[must_use]
    pub fn try_set_clock_authority(&self, authority: ClockAuthority) -> bool {
        self.nudge(Command::SetClockAuthority(authority))
    }

    /// Return the currently selected beat authority.
    #[must_use]
    pub fn clock_authority(&self) -> ClockAuthority {
        self.pulse.authority()
    }

    /// Clone the existing beat authority for bounded edge adapters.
    pub(crate) fn pulse_clock(&self) -> Arc<PulseClock> {
        Arc::clone(&self.pulse)
    }

    /// Enable the installed Link provider and select it as beat authority.
    ///
    /// The default MIT build returns an actionable error because it does not
    /// bundle a GPL-licensed provider.
    pub fn enable_link(&self) -> Result<(), LinkProviderError> {
        self.pulse.enable_link()
    }

    /// Disable the installed Link provider.
    pub fn disable_link(&self) {
        self.pulse.disable_link();
    }

    /// Set the beat quantum used by Link and launch quantization.
    pub fn set_clock_quantum(&self, quantum: f64) {
        let _ = self.try_set_clock_quantum(quantum);
    }

    /// Try to admit a beat-quantum change without blocking.
    #[must_use]
    pub fn try_set_clock_quantum(&self, quantum: f64) -> bool {
        self.nudge(Command::SetClockQuantum(quantum))
    }

    /// Stage a sparse schedule edit without replacing the live session.
    pub fn apply_delta(&self, delta: &ScheduleDelta, policy: SwapPolicy) {
        let _ = self.apply_delta_observed(delta, policy, None, None);
    }

    /// Stage a sparse schedule edit carrying live-revision timing evidence.
    ///
    /// Returns `false` when bounded admission rejects the complete edit. The
    /// caller retains the same evidence handle and can inspect its final
    /// rejected-last-known-good classification.
    pub fn apply_delta_with_timing(
        &self,
        delta: &ScheduleDelta,
        policy: SwapPolicy,
        timing: LiveRevisionTiming,
    ) -> bool {
        self.apply_delta_observed(delta, policy, Some(timing), None)
            .is_ok()
    }

    /// Stage a sparse edit and correlate its admission and callback commit
    /// with one accepted performance-log revision.
    pub fn apply_delta_recorded(
        &self,
        revision_id: RevisionId,
        delta: &ScheduleDelta,
        policy: SwapPolicy,
        timing: LiveRevisionTiming,
    ) -> bool {
        self.apply_delta_recorded_with_receipt(revision_id, delta, policy, timing)
            .is_some()
    }

    /// Admit a recorded sparse edit and return its completion receipt.
    /// Returns `None` when the complete edit could not be queued.
    #[must_use]
    pub fn apply_delta_recorded_with_receipt(
        &self,
        revision_id: RevisionId,
        delta: &ScheduleDelta,
        policy: SwapPolicy,
        timing: LiveRevisionTiming,
    ) -> Option<Arc<SparseRevisionReceipt>> {
        self.apply_delta_observed(delta, policy, Some(timing), Some(revision_id))
            .ok()
            .flatten()
    }

    fn apply_delta_observed(
        &self,
        delta: &ScheduleDelta,
        policy: SwapPolicy,
        timing: Option<LiveRevisionTiming>,
        revision_id: Option<RevisionId>,
    ) -> Result<Option<Arc<SparseRevisionReceipt>>, ()> {
        // This is intentionally control-thread work. Cloning the affected
        // patterns, applying the structural delta, resolving crossfade
        // endpoints, and ordering the boundary queue must all finish before
        // the callback sees the edit. The callback uses `try_lock`; if it
        // overlaps this bounded critical section it renders silence instead
        // of waiting.
        let mut world = match self.world.lock() {
            Ok(guard) => guard,
            Err(error) => error.into_inner(),
        };
        apply_delta_to_world_observed(
            &mut world,
            &self.transport,
            &self.metrics,
            delta,
            policy,
            timing,
            revision_id,
            |revision_id, reason| {
                self.record_revision_rejected(revision_id, reason);
            },
            |revision_id, timing, classification, depth, outcome, state| {
                self.register_pending_revision(
                    revision_id,
                    timing,
                    classification,
                    depth,
                    outcome,
                    state,
                )
            },
            |revision_id, reason| self.cancel_pending_revision(revision_id, reason),
        )
    }

    /// Toggle a track's mute flag.
    pub fn toggle_mute(&self, track: usize) {
        let _ = self.try_toggle_mute(track);
    }

    /// Try to admit a track mute toggle without blocking.
    #[must_use]
    pub fn try_toggle_mute(&self, track: usize) -> bool {
        self.nudge(Command::ToggleMute { track })
    }

    /// Try to admit an absolute track mute value without blocking.
    ///
    /// Unlike a gesture toggle, repeated or concurrently delayed writes are
    /// idempotent at the audio-thread boundary.
    #[must_use]
    pub fn try_set_mute(&self, track: usize, mute: bool) -> bool {
        self.nudge(Command::SetMute { track, mute })
    }

    /// Toggle a track's solo flag.
    pub fn toggle_solo(&self, track: usize) {
        let _ = self.try_toggle_solo(track);
    }

    /// Try to admit a track solo toggle without blocking.
    #[must_use]
    pub fn try_toggle_solo(&self, track: usize) -> bool {
        self.nudge(Command::ToggleSolo { track })
    }

    /// Try to admit an absolute track solo value without blocking.
    #[must_use]
    pub fn try_set_solo(&self, track: usize, solo: bool) -> bool {
        self.nudge(Command::SetSolo { track, solo })
    }

    /// Toggle a track's record-arm flag.
    pub fn toggle_arm(&self, track: usize) {
        let _ = self.try_toggle_arm(track);
    }

    /// Try to admit a track record-arm toggle without blocking.
    #[must_use]
    pub fn try_toggle_arm(&self, track: usize) -> bool {
        self.nudge(Command::ToggleArm { track })
    }

    /// Try to admit an absolute track record-arm value without blocking.
    #[must_use]
    pub fn try_set_arm(&self, track: usize, arm: bool) -> bool {
        self.nudge(Command::SetArm { track, arm })
    }

    /// Set a track's volume in dB.
    pub fn set_volume(&self, track: usize, db: f32) {
        let _ = self.try_set_volume(track, db);
    }

    /// Try to admit a track-volume change without blocking.
    #[must_use]
    pub fn try_set_volume(&self, track: usize, db: f32) -> bool {
        self.nudge(Command::SetVolume { track, db })
    }

    /// Set a track's pan.
    pub fn set_pan(&self, track: usize, pan: f32) {
        let _ = self.try_set_pan(track, pan);
    }

    /// Try to admit a track-pan change without blocking.
    #[must_use]
    pub fn try_set_pan(&self, track: usize, pan: f32) -> bool {
        self.nudge(Command::SetPan { track, pan })
    }

    /// Append a send slot routing `track` to `target` at `amount_db`.
    /// The destination must be a `TrackKind::Send` track; self-routes
    /// and routes to other kinds are rejected on the audio thread.
    pub fn add_send(&self, track: usize, target: usize, amount_db: f32, mode: SendMode) {
        self.nudge(Command::AddSend {
            track,
            target,
            amount_db,
            mode,
        });
    }

    /// Remove the send slot at `send_index` on `track`.
    pub fn remove_send(&self, track: usize, send_index: usize) {
        self.nudge(Command::RemoveSend { track, send_index });
    }

    /// Set the dB amount of one send slot.
    pub fn set_send_amount(&self, track: usize, send_index: usize, amount_db: f32) {
        self.nudge(Command::SetSendAmount {
            track,
            send_index,
            amount_db,
        });
    }

    /// Switch one send slot between Pre- and Post-fader tap.
    pub fn set_send_mode(&self, track: usize, send_index: usize, mode: SendMode) {
        self.nudge(Command::SetSendMode {
            track,
            send_index,
            mode,
        });
    }

    /// Enable or disable a send slot without losing its amount.
    pub fn set_send_enabled(&self, track: usize, send_index: usize, enabled: bool) {
        self.nudge(Command::SetSendEnabled {
            track,
            send_index,
            enabled,
        });
    }

    /// Append an insert effect slot to `track`'s pre-fader chain. The
    /// audio thread rebuilds the track's effect chain on the next block
    /// so the slot processes immediately.
    pub fn add_effect(&self, track: usize, slot: EffectSlot) {
        self.nudge(Command::AddEffect {
            track,
            slot: Box::new(slot),
        });
    }

    /// Remove the insert effect at `index` on `track`.
    pub fn remove_effect(&self, track: usize, index: usize) {
        self.nudge(Command::RemoveEffect { track, index });
    }

    /// Enable or disable one insert effect slot without losing its
    /// stored parameters.
    pub fn set_effect_enabled(&self, track: usize, index: usize, enabled: bool) {
        self.nudge(Command::SetEffectEnabled {
            track,
            index,
            enabled,
        });
    }

    /// Append a new VCA / submix group to the live session.
    pub fn add_group(&self, group: crate::session::Group) {
        self.nudge(Command::AddGroup {
            group: Box::new(group),
        });
    }

    /// Remove the group at `index`.
    pub fn remove_group(&self, index: usize) {
        self.nudge(Command::RemoveGroup { index });
    }

    /// Set the group's fader.
    pub fn set_group_volume(&self, index: usize, db: f32) {
        self.nudge(Command::SetGroupVolume { index, db });
    }

    /// Set the group's pan.
    pub fn set_group_pan(&self, index: usize, pan: f32) {
        self.nudge(Command::SetGroupPan { index, pan });
    }

    /// Toggle the group's mute flag.
    pub fn toggle_group_mute(&self, index: usize) {
        self.nudge(Command::ToggleGroupMute { index });
    }

    /// Toggle the group's solo flag.
    pub fn toggle_group_solo(&self, index: usize) {
        self.nudge(Command::ToggleGroupSolo { index });
    }

    /// Prepare every state and resource required by a topology-changing full
    /// reload. This method is control-side and has no audible side effects.
    /// The returned owner can be admitted exactly once through
    /// [`Self::commit_session_load`].
    pub fn prepare_session_load(
        &self,
        mut session: Session,
        mut plugins: LivePlugins,
        revision_timing: Option<LiveRevisionTiming>,
    ) -> Result<PreparedSessionLoad, SessionLoadPrepareError> {
        let registry = load_device_registry(&self.device_profile_dir)?;
        resolve_session_devices(&mut session, &registry).map_err(|error| match error {
            RuntimeError::DeviceRegistry(error) => SessionLoadPrepareError::DeviceRegistry(error),
            RuntimeError::DeviceRoute { profile, direction } => {
                SessionLoadPrepareError::DeviceRoute { profile, direction }
            }
            _ => unreachable!("device resolution returns only registry or route errors"),
        })?;
        session.resolve_group_state()?;

        let (playing_capacity, pending_capacity, mix_track_capacity) = {
            let world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            let (playing, pending) = world.launcher.projection_cardinality();
            (playing, pending, world.session.tracks.len())
        };
        let mut launcher_projection =
            LauncherStateProjection::with_capacity(playing_capacity, pending_capacity);
        let mut mix_runtime_projection =
            MixDownRuntimeStateProjection::with_capacity(mix_track_capacity);

        let source = {
            let world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            let projection_report = world.launcher.project_state(&mut launcher_projection);
            if projection_report.playing_overflow != 0 || projection_report.pending_overflow != 0 {
                return Err(SessionLoadPrepareError::LauncherProjectionOverflow {
                    playing: projection_report.playing_overflow,
                    pending: projection_report.pending_overflow,
                });
            }
            let mix_projection_report = world
                .mixdown
                .project_runtime_state(&mut mix_runtime_projection);
            if mix_projection_report.overflow != 0 {
                return Err(SessionLoadPrepareError::MixDownProjectionOverflow {
                    active_audio_clips: mix_projection_report.overflow,
                });
            }
            let parameter_mappings = world.plugins.parameter_mapping_states(&world.session)?;
            let parameter_mapping_slots = world.plugins.parameter_mapping_slots(&world.session)?;
            let synth_programs = world
                .synth_opt
                .as_ref()
                .map_or_else(BTreeMap::new, |synth| {
                    (0..16_u8)
                        .map(|channel| (channel, synth.program_name(channel).to_owned()))
                        .collect()
                });
            let synth_tunings = std::array::from_fn(|channel| {
                world
                    .synth_opt
                    .as_ref()
                    .and_then(|synth| synth.channel_tuning(channel as u8))
                    .cloned()
            });
            let manual_state = ManualLiveState {
                bpm: Some(self.transport.bpm()),
                meter: Some((self.transport.beats_per_bar(), self.transport.beat_unit())),
                launch_quantize: Some(world.session.launch_quantize),
                click: self.click_state(),
                synth_programs,
                synth_tunings: world
                    .synth_tuning_ids
                    .iter()
                    .enumerate()
                    .filter_map(|(channel, identity)| {
                        identity
                            .as_ref()
                            .map(|identity| (channel as u8, identity.clone()))
                    })
                    .collect(),
            };
            SessionLoadSourceSnapshot {
                session: world.session.clone(),
                authored: world.authored.clone(),
                plugin_instances: world.plugins.plugin_instances().to_vec(),
                parameter_mappings,
                parameter_mapping_slots,
                manual_state,
                manual_provenance: world.manual_override_provenance,
                synth_tunings,
                launcher_projection,
                mix_projection: world.mixdown.project_state(),
                mix_runtime_projection,
                preconditions: SessionLoadPreconditions {
                    session_revision: world.session_revision,
                    state_epoch: world.state_epoch,
                    plugin_generation: world.plugins_generation,
                    plugin_gui_epoch: world.plugin_gui_epoch,
                    launcher_revision: world.launcher.state_revision(),
                    active_recording: world.active_recording,
                },
                midi_topology: MidiTopology::capture(&world.session),
                audio_intent: derive_audio_source_intent(&world.session),
                audio_input_channels: self.audio_recovery.active_plan().input.as_ref().map(
                    |endpoint| {
                        world
                            .hardware_input_map
                            .as_ref()
                            .map_or(endpoint.channels, |map| {
                                map.channel_map().logical_channels()
                            })
                    },
                ),
                osc_topology: OscTopology::capture(&world.session),
                plugin_available: world
                    .plugins
                    .instruments
                    .iter()
                    .map(Option::is_some)
                    .collect(),
                plugin_gui_windows: world.plugin_gui_windows.clone(),
                extra_routes: world.extra_routes.clone(),
                world_snapshot: self.world_snapshot.load_full(),
            }
        };

        if source.midi_topology != MidiTopology::capture(&session) {
            return Err(SessionLoadPrepareError::RestartRequired(
                SessionLoadRestartReason::MidiTopology,
            ));
        }
        if source.audio_intent != derive_audio_source_intent(&session) {
            return Err(SessionLoadPrepareError::RestartRequired(
                SessionLoadRestartReason::AudioTopology,
            ));
        }
        if source.osc_topology != OscTopology::capture(&session) {
            return Err(SessionLoadPrepareError::RestartRequired(
                SessionLoadRestartReason::OscTopology,
            ));
        }

        let sample_rate = source.mix_projection.sample_rate;
        let max_frames = source.mix_projection.max_frames;
        plugins.prepare_for_device(session.tracks.len(), sample_rate, max_frames)?;
        let mut plugins = CandidatePluginOwner::new(plugins);
        validate_session_routes(
            &session,
            &plugins,
            session.routes.iter().chain(&source.extra_routes),
        )?;
        let candidate_mapping_states = plugins.parameter_mapping_states(&session)?;
        let plugin_instances = plugins.plugin_instances().to_vec();

        let mut project = crate::project::Project::from_session(
            &source.session,
            source.world_snapshot.as_ref(),
            "<live>",
            "<prepared-revision>",
        );
        project.transport.bpm = source.manual_state.bpm;
        project.meter = source.manual_state.meter;
        project.click.clone_from(&source.manual_state.click);
        project.synth_programs = source
            .manual_state
            .synth_programs
            .iter()
            .map(|(&channel, program)| (channel, program.clone()))
            .collect();

        let PreparedStateTransfer {
            mut session,
            plugin_parameters: _,
            parameter_mappings,
            preserved_parameter_mappings,
            manual_state,
            manual_provenance,
            report,
            authored,
        } = prepare_state_transfer(
            StateTransferSource {
                session: &source.session,
                project: &project,
                authored: &source.authored,
                parameter_mappings: &source.parameter_mappings,
                manual_state: &source.manual_state,
                manual_provenance: source.manual_provenance,
            },
            StateTransferCandidate {
                session,
                plugin_instances,
                parameter_mappings: candidate_mapping_states,
            },
        )?;
        plugins.apply_parameter_mapping_states(&session, &parameter_mappings)?;
        let parameter_mapping_transfer = plugins.prepare_parameter_mapping_transfer(
            &session,
            &source.parameter_mapping_slots,
            &preserved_parameter_mappings,
        )?;

        let active_recording = if let Some(source_track) = source.preconditions.active_recording {
            let current = source.session.tracks.get(source_track).ok_or_else(|| {
                SessionLoadPrepareError::ActiveRecordingIncompatible {
                    track: format!("index {source_track}"),
                }
            })?;
            let Some(candidate_track) = session.tracks.iter().position(|track| {
                track.name == current.name
                    && track.kind == current.kind
                    && track.output == current.output
                    && track.midi_channel == current.midi_channel
            }) else {
                return Err(SessionLoadPrepareError::ActiveRecordingIncompatible {
                    track: current.name.clone(),
                });
            };
            Some(candidate_track)
        } else {
            None
        };

        let mut plugin_reuse = Vec::with_capacity(plugins.plugin_instances().len());
        for candidate_plugin in plugins.plugin_instances() {
            let Some(source_plugin) = source
                .plugin_instances
                .iter()
                .find(|source_plugin| *source_plugin == candidate_plugin)
            else {
                continue;
            };
            let source_track = source
                .session
                .tracks
                .iter()
                .position(|track| track.name == source_plugin.track_name)
                .expect("state planning validated plugin source track");
            if !source.plugin_available[source_track] {
                return Err(SessionLoadPrepareError::PluginGuiBusy {
                    track: source_plugin.track_name.clone(),
                });
            }
            let candidate_track = session
                .tracks
                .iter()
                .position(|track| track.name == candidate_plugin.track_name)
                .expect("state planning validated plugin candidate track");
            plugin_reuse.push(PluginReuse {
                source_track,
                candidate_track,
            });
        }

        let mut plugin_gui_windows = HashMap::with_capacity(source.plugin_gui_windows.len());
        let mut retained_gui_ids = Vec::with_capacity(source.plugin_gui_windows.len());
        for reuse in &plugin_reuse {
            if let Some(&window_id) = source.plugin_gui_windows.get(&reuse.source_track) {
                plugin_gui_windows.insert(reuse.candidate_track, window_id);
                retained_gui_ids.push(window_id);
            }
        }

        let mut candidate_snapshot = build_world_snapshot_from_plugins(&plugins);
        for reuse in &plugin_reuse {
            if let (Some(candidate), Some(source_view)) = (
                candidate_snapshot.plugins.get_mut(reuse.candidate_track),
                source.world_snapshot.plugins.get(reuse.source_track),
            ) {
                candidate.clone_from(source_view);
            }
        }

        let mut synth = self
            .deps
            .enable_synth
            .then(|| prepare_session_synth(&session, sample_rate))
            .transpose()?;
        if let Some(synth) = synth.as_mut() {
            for (&channel, program) in &manual_state.synth_programs {
                synth.set_program(channel, program).map_err(|preset| {
                    SessionLoadPrepareError::Synth(SynthProgramPrepareError {
                        track: "<manual override>".to_owned(),
                        channel,
                        preset,
                    })
                })?;
            }
            for channel in 0..16_u8 {
                if manual_provenance.contains_synth_tuning_channel(channel) {
                    synth.set_channel_tuning(
                        channel,
                        source.synth_tunings[channel as usize].clone(),
                    );
                }
            }
        }

        let mut synth_tuning_ids = std::array::from_fn(|_| session.tuning.clone());
        for (&channel, identity) in &manual_state.synth_tunings {
            synth_tuning_ids[channel as usize] = Some(identity.clone());
        }

        if let Some(quantize) = manual_state.launch_quantize {
            session.launch_quantize = quantize;
        }
        let meter = manual_state
            .meter
            .unwrap_or((session.meter.beats_per_bar, session.meter.beat_unit));
        let launch_quantize = session.launch_quantize;
        let click = apply_manual_click_state(
            session.click_default_enabled,
            manual_state.click.as_ref(),
            manual_provenance,
        );
        let tempo_map = manual_state.bpm.map_or_else(
            || build_runtime_tempo_map(&session.tempo_map),
            RtTempoMap::constant,
        );
        let evidence_tempo_map = tempo_map.clone();
        let tempo = self.transport.prepare_tempo_map(tempo_map);

        // Rejoin the immutable audio profile bindings to the candidate's
        // stable owners before any callback-visible state is admitted. The
        // maps move with the prepared session and commit in the same swap.
        let active_plan = self.audio_recovery.active_plan();
        let hardware_output_map = resolve_hardware_output_map(&session, &active_plan.output)?;
        let hardware_input_map = self
            .audio_recovery
            .active_plan()
            .input
            .as_ref()
            .map(|input| resolve_hardware_input_map(&session, input))
            .transpose()?
            .flatten();
        let candidate_input_channels = active_plan.input.as_ref().map(|endpoint| {
            hardware_input_map
                .as_ref()
                .map_or(endpoint.channels, |map| {
                    map.channel_map().logical_channels()
                })
        });
        if candidate_input_channels != source.audio_input_channels {
            return Err(SessionLoadPrepareError::RestartRequired(
                SessionLoadRestartReason::AudioTopology,
            ));
        }

        let mut mixdown = MixDown::new(sample_rate, max_frames);
        mixdown.rebuild(&session);
        let mixdown_transfer = MixDown::prepare_state_transfer(
            &source.session,
            &session,
            source.mix_projection,
            mixdown.project_state(),
            &source.mix_runtime_projection,
        )?;
        let mut evidence_launcher_owner = Launcher::new();
        let mut evidence_launcher_transfer = evidence_launcher_owner
            .prepare_state_transfer_for_generation_cut(
                &source.session,
                &session,
                &source.launcher_projection,
                self.transport.tick(),
                |track, scene| mixdown_transfer.preserves_source_audio_cell(track, scene),
            )?;
        evidence_launcher_owner.apply_state_transfer(&mut evidence_launcher_transfer);
        let evidence_launcher = (0..session.tracks.len())
            .map(|track| LauncherTrackState {
                track,
                playing_scene: evidence_launcher_owner.playing_scene(track),
            })
            .collect();
        let launcher = Launcher::with_pulse(self.pulse.clone());
        let launcher_transfer = launcher.prepare_state_transfer_for_generation_cut(
            &source.session,
            &session,
            &source.launcher_projection,
            self.transport.tick(),
            |track, scene| mixdown_transfer.preserves_source_audio_cell(track, scene),
        )?;
        let event_capacity = self
            .deps
            .engine
            .dispatch_buffer_capacity()
            .saturating_add(plugins.param_mappings.len())
            .saturating_add(16);
        let scratch = prepare_audio_scratch(session.tracks.len(), max_frames, event_capacity);
        let report = Arc::new(SessionLoadReport {
            state: report,
            launcher: launcher_transfer.report().clone(),
            mixdown: mixdown_transfer.report().clone(),
        });
        let receipt = Arc::new(SessionLoadReceiptInner {
            status: AtomicU8::new(SessionLoadStatus::Pending as u8),
            expected_revision: source.preconditions.session_revision,
            committed_revision: AtomicU64::new(0),
            committed_tick: AtomicI64::new(0),
            report,
        });
        let plugins = plugins.into_inner();

        Ok(PreparedSessionLoad {
            preconditions: source.preconditions,
            session: Box::new(session),
            plugins: Box::new(plugins),
            synth: Box::new(synth),
            launcher: Box::new(launcher),
            launcher_transfer,
            mixdown: Box::new(mixdown),
            mixdown_transfer,
            hardware_output_map,
            hardware_input_map,
            parameter_mapping_transfer,
            scratch,
            plugin_reuse,
            active_recording,
            authored,
            manual_provenance,
            tempo,
            meter,
            launch_quantize,
            click,
            synth_tuning_ids,
            world_snapshot: Some(Arc::new(candidate_snapshot)),
            retired_world_snapshot: None,
            plugin_gui_windows,
            retained_gui_ids,
            window_handle: self.window_handle.clone(),
            receipt,
            revision_timing,
            revision_id: None,
            evidence_tempo_map,
            evidence_launcher,
        })
    }

    /// Prepare a topology-changing reload correlated with one accepted
    /// performance-log revision.
    pub fn prepare_session_load_recorded(
        &self,
        session: Session,
        plugins: LivePlugins,
        revision_id: RevisionId,
        timing: LiveRevisionTiming,
    ) -> Result<PreparedSessionLoad, SessionLoadPrepareError> {
        let mut prepared = self.prepare_session_load(session, plugins, Some(timing))?;
        prepared.revision_id = Some(revision_id);
        Ok(prepared)
    }

    /// Admit one prepared owner as the only full-reload command. Admission
    /// returns a correlated receipt; a must-deliver failure returns the same
    /// receipt in a terminal admission state.
    pub fn commit_session_load(
        &self,
        prepared: PreparedSessionLoad,
    ) -> Result<SessionLoadReceipt, SessionLoadAdmissionError> {
        if let Some(timing) = &prepared.revision_timing {
            let admitted = timing.record_admitted_now(LiveRevisionClassification::FullReload);
            debug_assert!(admitted, "full-reload timing must be ready for admission");
        }
        let receipt = SessionLoadReceipt {
            inner: Arc::clone(&prepared.receipt),
        };
        let revision_id = prepared.revision_id.clone();
        if let (Some(revision_id), Some(timing)) =
            (revision_id.as_ref(), prepared.revision_timing.as_ref())
        {
            let state = RevisionCommitEvidence::FullReload {
                session: prepared.session.clone(),
                runtime_tempo_map: prepared.evidence_tempo_map.clone(),
                launcher: prepared.evidence_launcher.clone(),
                transfer: TransferReportEvidence::from(receipt.report()),
            };
            if !self.register_pending_revision(
                revision_id.clone(),
                timing.clone(),
                RevisionClassification::FullReload,
                self.cmd_tx.len().saturating_add(1),
                PendingRevisionOutcome::FullReload(Arc::clone(&prepared.receipt)),
                state,
            ) {
                receipt.inner.status.store(
                    SessionLoadStatus::AdmissionChannelFull as u8,
                    Ordering::Release,
                );
                timing.reject_failed_admission();
                return Err(SessionLoadAdmissionError {
                    source: DeliveryError::ChannelFull,
                    receipt,
                });
            }
        }
        let retained_timing = prepared.revision_timing.clone();
        match self.deliver(Command::CommitSessionLoad(Box::new(prepared))) {
            Ok(()) => Ok(receipt),
            Err(source) => {
                let status = match source {
                    DeliveryError::ChannelFull => SessionLoadStatus::AdmissionChannelFull,
                    DeliveryError::StreamDead => SessionLoadStatus::AdmissionStreamDead,
                };
                receipt.inner.status.store(status as u8, Ordering::Release);
                if let Some(timing) = retained_timing {
                    timing.reject_failed_admission();
                }
                if let Some(revision_id) = revision_id {
                    self.cancel_pending_revision(
                        &revision_id,
                        format!("full reload admission failed: {source}"),
                    );
                }
                Err(SessionLoadAdmissionError { source, receipt })
            }
        }
    }

    /// Re-assign the synth preset on a MIDI channel.
    pub fn set_synth_program(&self, channel: u8, preset: impl Into<String>) {
        let _ = self.try_set_synth_program(channel, preset);
    }

    /// Try to admit a synth-program change without blocking.
    #[must_use]
    pub fn try_set_synth_program(&self, channel: u8, preset: impl Into<String>) -> bool {
        self.nudge(Command::SetSynthProgram {
            channel,
            preset: preset.into(),
        })
    }

    /// Re-assign a resolved synth tuning table on a MIDI channel.
    pub fn set_synth_tuning(&self, channel: u8, tuning: Option<Arc<TuningTable>>) {
        self.nudge(Command::SetSynthTuning { channel, tuning });
    }

    /// Fire an `on cue 'name'` handler.
    pub fn fire_cue(&self, name: impl Into<String>) {
        self.nudge(Command::FireCue { name: name.into() });
    }

    /// Non-blocking receive of a finished take. Returns `None` when
    /// no recording has been finalised since the last call. The UI
    /// drains this each tick and places each take into the
    /// corresponding track's first empty clip slot.
    #[must_use]
    pub fn try_recv_recording(&self) -> Option<FinishedRecording> {
        self.recordings_rx.try_recv().ok()
    }

    /// Drain the single bounded typed runtime diagnostic authority.
    ///
    /// The call never waits. Records retain queue admission order while their
    /// sequence values remain correlation identities, not a delivery-order
    /// authority. The batch reports coalescing and overflow since the previous
    /// drain together with cumulative values captured by this drain.
    #[must_use]
    pub fn drain_diagnostics(&self) -> RuntimeDiagnosticBatch {
        self.metrics.diagnostics.drain()
    }

    /// `true` if the runtime opened an audio input device on start.
    /// `false` when the option was disabled or the input could not
    /// be opened.
    #[must_use]
    pub fn audio_input_open(&self) -> bool {
        self.audio_input.is_some()
    }

    /// Latest normalized physical input level for patching and calibration.
    #[must_use]
    pub fn audio_input_level(&self, channel: u16) -> Option<f32> {
        let input = self
            .audio_input
            .as_ref()
            .filter(|input| !input.stream_failed())?;
        input.levels().latest(channel).map(|(sample, _)| sample)
    }

    /// Requested, negotiated, and fallback facts retained from startup or the
    /// most recent exact reopen.
    #[must_use]
    pub fn audio_report(&self) -> AudioNegotiationReport {
        self.audio_recovery.active_report()
    }

    /// Active audio fault incident, if streams are stopped awaiting an exact
    /// reappearance or an explicitly approved changed candidate.
    #[must_use]
    pub fn audio_fault_incident(&self) -> Option<&neume_rt::AudioFaultIncident> {
        self.audio_recovery.active_incident()
    }

    /// Last completed structured device-fault gap report.
    #[must_use]
    pub fn audio_recovery_report(&self) -> Option<&AudioRecoveryReport> {
        self.audio_recovery.last_report()
    }

    /// Poll stream latches and a fresh factual catalog on the control side.
    ///
    /// The first fault observation pauses both streams, stops transport,
    /// silences internal, plugin, and external notes without sending a
    /// command to the dead callback, and discards commands and MIDI input
    /// events queued in the gap. Later polls retain the same incident while
    /// reporting absent, changed, or exact-reopen-ready hardware.
    pub fn poll_audio_fault(&mut self) -> Option<AudioRecoveryProbe> {
        let catalog = enumerate_audio_devices();
        self.poll_audio_fault_with_catalog(&catalog)
    }

    fn poll_audio_fault_with_catalog(
        &mut self,
        catalog: &neume_rt::AudioDeviceCatalog,
    ) -> Option<AudioRecoveryProbe> {
        let output_failed = self.audio_sink.stream_failed();
        let input_failed = self
            .audio_input
            .as_ref()
            .is_some_and(AudioInput::stream_failed);
        let probe = self.audio_recovery.probe(catalog);
        let kind = if let Some(incident) = self.audio_recovery.active_incident() {
            Some(incident.kind)
        } else {
            classify_audio_fault(&probe, output_failed, input_failed)
        }?;

        if self.audio_recovery.active_incident().is_none() {
            self.cmd_tx.admission.reset_discard_evidence_for_fault();
            self.midi_inputs.reset_discard_evidence_for_fault();
            let detected_at_ns =
                u64::try_from(self.audio_recovery_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
            if let Some(input) = self.audio_input.as_mut() {
                let _ = input.pause();
            }
            let _ = self.audio_sink.pause();
            let mut world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            let mut context = silence_audio_fault_boundary(
                &mut world,
                &self.transport,
                self.pulse.as_ref(),
                self.deps.engine.as_ref(),
            );
            drop(world);
            context.stale_commands_discarded_before_report =
                discard_stale_commands(&self.deps.cmd_rx);
            context.stale_input_events_discarded_before_report =
                discard_stale_midi_input_events(self.midi_inputs.as_ref());
            self.audio_recovery
                .begin_fault(kind, detected_at_ns, context.transport_was_playing);
            self.audio_fault_context = Some(context);
        }
        Some(probe)
    }

    /// Lock-free snapshot of the runtime state.
    #[must_use]
    pub fn snapshot(&self) -> RuntimeSnapshot {
        let mut snapshot = self.metrics.snapshot();
        let audio = self.audio_sink.telemetry_snapshot();
        snapshot.audio_dropouts = audio.dropout_count;
        snapshot.audio_cpu_load = audio.cpu_load;
        snapshot.audio_clock_mode = self.audio_clock_plan.mode;
        snapshot.audio_clock_bridge = self
            .audio_bridge_telemetry
            .as_ref()
            .map(AsyncBridgeTelemetry::snapshot);
        snapshot.audio_output_latency = self.audio_sink.latency_snapshot();
        snapshot.audio_input_latency = self.audio_input.as_ref().map(AudioInput::latency_snapshot);
        snapshot.audio_clock_drift = self.audio_input.as_ref().and_then(|input| {
            self.audio_clock_drift.lock().ok().and_then(|mut meter| {
                meter.as_mut().and_then(|meter| {
                    meter.observe(input.frame_clock() as u64, self.transport.frame())
                })
            })
        });
        snapshot.audio_round_trip = self.audio_round_trip.lock().ok().and_then(|value| *value);
        snapshot.audio_recovery_active = self.audio_recovery.active_incident().is_some();
        snapshot.audio_recovery_report = self.audio_recovery.last_report().cloned();
        snapshot
    }

    fn record_audio_clock_evidence(&self, phase: AudioClockEvidencePhase) -> bool {
        let snapshot = self.snapshot();
        self.record_live_evidence(LiveEvidenceEvent::AudioClockMeasured {
            phase,
            evidence: AudioClockEvidence {
                mode: snapshot.audio_clock_mode,
                drift: snapshot.audio_clock_drift,
                bridge: snapshot.audio_clock_bridge,
                output_latency: snapshot.audio_output_latency,
                input_latency: snapshot.audio_input_latency,
                round_trip: snapshot.audio_round_trip,
            },
        })
    }

    /// Publish a completed physical output-to-input loopback calibration.
    ///
    /// Probe emission and detection belong to the hardware controller because
    /// they require the user to route an output back to an input. The runtime
    /// retains the measured result for snapshots and performance evidence.
    pub fn publish_round_trip_calibration(&self, calibration: RoundTripCalibration) {
        if let Ok(mut current) = self.audio_round_trip.lock() {
            *current = Some(calibration);
        }
        self.record_audio_clock_evidence(AudioClockEvidencePhase::Calibrated);
    }

    /// Control-side read of the transport time signature as
    /// `(beats_per_bar, beat_unit)`. Reads the shared transport
    /// directly, so it reflects the meter the audio thread is running
    /// under without locking the world.
    #[must_use]
    pub fn meter(&self) -> (u32, u32) {
        (self.transport.beats_per_bar(), self.transport.beat_unit())
    }

    /// Control-side snapshot of the audio-thread click state, read
    /// directly from the click synth. Returns `None` only when the
    /// click mutex is poisoned by a prior panic.
    #[must_use]
    pub fn click_state(&self) -> Option<crate::project::ClickState> {
        self.deps.engine.with_click(|c| crate::project::ClickState {
            enabled: c.enabled(),
            volume_db: c.volume_db(),
            regular_hz: c.frequency_hz(),
            accent_hz: c.accent_frequency_hz(),
            accent_beat: c.accent_on(),
        })
    }

    /// Control-side read of the built-in synth's per-channel preset
    /// assignments as `(midi_channel, preset_name)`. One entry per
    /// distinct channel used by a `synth:`-routed track, sorted by
    /// channel. Empty when the built-in synth is disabled or has not
    /// yet been initialised on the first audio block.
    #[must_use]
    pub fn synth_programs(&self) -> Vec<(u8, String)> {
        let world = match self.world.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some(synth) = world.synth_opt.as_ref() else {
            return Vec::new();
        };
        let mut channels: Vec<u8> = world
            .session
            .tracks
            .iter()
            .filter(|t| t.output.starts_with("synth:"))
            .map(|t| t.midi_channel.min(15))
            .collect();
        channels.sort_unstable();
        channels.dedup();
        channels
            .into_iter()
            .map(|ch| (ch, synth.program_name(ch).to_owned()))
            .collect()
    }

    /// Install (or replace) the audio-thread's [`MonitorTaps`]. The
    /// caller is expected to keep the matching
    /// [`crate::monitors::MonitorReaders`] for the UI side. The control
    /// thread briefly locks the audio world to swap the producer in;
    /// no audio block is dropped because the swap happens between
    /// callbacks.
    pub fn install_monitor_taps(&self, taps: MonitorTaps) {
        let mut guard = match self.world.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.monitor_taps = Some(taps);
    }

    /// Take the audio-thread's [`MonitorTaps`] back, freeing the
    /// per-block tap path. Returns `None` when none were installed.
    pub fn take_monitor_taps(&self) -> Option<MonitorTaps> {
        let mut guard = match self.world.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.monitor_taps.take()
    }

    /// Replace the optional live output tap between callbacks. Returns the
    /// previous tap so the caller can drop or reuse it on the control thread.
    pub fn replace_audio_output_tap(
        &self,
        tap: Option<LiveAudioOutputTap>,
    ) -> Option<LiveAudioOutputTap> {
        let mut world = match self.world.lock() {
            Ok(world) => world,
            Err(error) => error.into_inner(),
        };
        std::mem::replace(&mut world.audio_output_tap, tap)
    }

    /// Enrol a per-track audio tap on the currently-installed
    /// [`MonitorTaps`]. Returns the matching consumer for the UI thread
    /// to drain, or `None` when no taps are installed or `track_idx`
    /// is out of range.
    pub fn enroll_track_monitor(
        &self,
        track_idx: usize,
        sample_capacity: usize,
    ) -> Option<ringbuf::HeapCons<f32>> {
        let mut guard = match self.world.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard
            .monitor_taps
            .as_mut()
            .and_then(|t| t.enroll_track(track_idx, sample_capacity))
    }

    /// Drop a per-track audio tap. No-op when no taps are installed.
    pub fn drop_track_monitor(&self, track_idx: usize) {
        let mut guard = match self.world.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if let Some(taps) = guard.monitor_taps.as_mut() {
            taps.drop_track(track_idx);
        }
    }

    /// Audio device sample rate.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.audio_sink.sample_rate()
    }

    /// Output channel count chosen by cpal.
    #[must_use]
    pub fn channels(&self) -> u16 {
        self.audio_sink.channels()
    }

    /// External MIDI port substrings the runtime is using.
    #[must_use]
    pub fn external_midi_ports(&self) -> &[String] {
        &self.external_midi_ports
    }

    /// Set a plugin parameter on `track_idx` to a constant value. The audio
    /// callback queues a frame-zero [`PluginEvent::ParamValue`] and the host
    /// receives it through its ordinary process event slice. No-op when the
    /// track has no plugin instrument.
    pub fn set_plugin_param(&self, track_idx: usize, param_id: u32, value: f32) {
        let _ = self.try_set_plugin_param(track_idx, param_id, value);
    }

    /// Try to admit a plugin-parameter change without blocking.
    #[must_use]
    pub fn try_set_plugin_param(&self, track_idx: usize, param_id: u32, value: f32) -> bool {
        self.nudge(Command::SetPluginParam {
            track_idx,
            param_id,
            value,
        })
    }

    /// Install (or replace) a compiled parameter-mapping evaluator on
    /// `(track_idx, param_id)`. The audio thread evaluates the
    /// mapping per block and emits the resulting `ParamValue` event
    /// into the plugin host.
    pub fn set_plugin_param_mapping(
        &self,
        track_idx: usize,
        param_id: u32,
        range: (f32, f32),
        evaluator: Evaluator,
        host_name: impl Into<String>,
        param_name: impl Into<String>,
    ) {
        self.nudge(Command::SetPluginParamMapping {
            track_idx,
            param_id,
            range,
            evaluator,
            host_name: host_name.into(),
            param_name: param_name.into(),
        });
    }

    /// Remove the parameter mapping on `(track_idx, param_id)`. No-op
    /// when nothing is bound.
    pub fn remove_plugin_param_mapping(&self, track_idx: usize, param_id: u32) {
        self.nudge(Command::RemovePluginParamMapping {
            track_idx,
            param_id,
        });
    }

    /// Open the plugin GUI for the plugin instrument on `track_idx`.
    /// Routes through the runtime's window-manager handle; no-op when
    /// the runtime was started without one or the track has no plugin
    /// host.
    ///
    /// Runs on the control thread: it takes a brief `AudioWorld` lock to
    /// read the host's available editor metadata and post the request.
    /// Editor creation and embedding run later on the
    /// main-thread window manager without holding the audio-world lock
    /// (see `dispatch_open_plugin_gui`), so it never blocks the cpal
    /// callback. The audio thread does no GUI work.
    pub fn open_plugin_gui(&self, track_idx: usize) {
        let mut world = match self.world.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        dispatch_open_plugin_gui(track_idx, &mut world, &self.deps);
    }

    /// Close the plugin GUI on `track_idx`. No-op when no window is
    /// open. Posts a request to detach the editor on the window thread.
    pub fn close_plugin_gui(&self, track_idx: usize) {
        let mut world = match self.world.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        dispatch_close_plugin_gui(track_idx, &mut world, &self.deps);
    }

    /// Count of currently-open plugin GUI windows across every track.
    /// Used by the TUI status bar.
    #[must_use]
    pub fn plugin_gui_open_count(&self) -> usize {
        self.world_snapshot.load().gui_open_count()
    }

    /// `true` iff `track_idx`'s plugin GUI is currently open.
    #[must_use]
    pub fn plugin_gui_is_open(&self, track_idx: usize) -> bool {
        self.world_snapshot.load().gui_is_open(track_idx)
    }

    /// Snapshot the plugin parameters on `track_idx`. Returns `None`
    /// when the track has no plugin instrument; returns an empty vec
    /// when the plugin exposes no parameter introspection.
    ///
    /// Threading: this reads the lock-free [`WorldSnapshot`] published
    /// by the audio thread, so it never takes the world mutex and
    /// cannot stall the audio callback. Parameter ranges / names are as
    /// of the last snapshot publish (structural change); each `value` is
    /// the host's last-processed reading pulled live from its lock-free
    /// cache, with no COM call and no audio-world lock.
    #[must_use]
    pub fn plugin_params(&self, track_idx: usize) -> Option<Vec<PluginParam>> {
        self.world_snapshot.load().params(track_idx)
    }

    /// Display name + vendor of the plugin instrument on `track_idx`,
    /// if any.
    #[must_use]
    pub fn plugin_info(&self, track_idx: usize) -> Option<(String, String)> {
        self.world_snapshot.load().info(track_idx)
    }

    /// Resolve a parameter name to its plugin-stable id on
    /// `track_idx`.
    #[must_use]
    pub fn plugin_lookup_param_id(&self, track_idx: usize, name: &str) -> Option<u32> {
        self.world_snapshot.load().lookup_param_id(track_idx, name)
    }

    /// Plain `(min, max)` range of a parameter on `track_idx`.
    #[must_use]
    pub fn plugin_param_range(&self, track_idx: usize, param_id: u32) -> Option<(f32, f32)> {
        self.world_snapshot.load().param_range(track_idx, param_id)
    }

    /// Resolved MIDI -> plugin-parameter mapping for the plugin on
    /// `track_idx`. Returns `None` when the track has no plugin or
    /// when the plugin does not expose `IMidiMapping`.
    #[must_use]
    pub fn plugin_midi_mapping_summary(
        &self,
        track_idx: usize,
    ) -> Option<neume_rt::plugin_host::MidiMappingSummary> {
        self.world_snapshot.load().midi_mapping(track_idx)
    }

    /// Run `f` against a snapshot of the audio-thread state. The
    /// closure receives the [`Session`] by reference and a lock-free
    /// plugin-parameter source ([`crate::project::TrackPluginParams`]);
    /// mutations made through them are *not* surfaced back to the audio
    /// thread (use the [`Command`] channel for that). Returns `None`
    /// only when the world mutex is poisoned (audio-thread panic).
    ///
    /// Threading: the world mutex is held only for a bounded copy-out
    /// (a [`Session`] clone); the caller's closure runs *after* the
    /// lock is released, against the copy and the published
    /// [`WorldSnapshot`]. An arbitrary caller closure therefore never
    /// runs while the audio thread's lock is held. The project-capture
    /// path uses this once per save.
    pub fn with_world<F, T>(&self, f: F) -> Option<T>
    where
        F: FnOnce(&Session, &dyn crate::project::TrackPluginParams) -> T,
    {
        // Bounded critical section: clone the session out, then drop the
        // lock before running the caller's closure.
        let session = {
            let world = match self.world.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            world.session.clone()
        };
        let snapshot = self.world_snapshot.load_full();
        Some(f(&session, snapshot.as_ref()))
    }

    /// Capture a [`crate::project::Project`] snapshot of the live
    /// state. `source_file` and `source_sha256` are recorded verbatim
    /// into the project header so the loader can detect drift.
    /// Returns `None` only on a poisoned audio-thread mutex.
    #[must_use]
    pub fn capture_project(
        &self,
        source_file: &str,
        source_sha256: &str,
    ) -> Option<crate::project::Project> {
        crate::project::Project::from_runtime(self, source_file, source_sha256)
    }

    /// Capture a project plus visible opaque-plugin-state diagnostics.
    ///
    /// Native CLAP and VST3 state callbacks are never invoked by the audio
    /// callback. This control-side operation takes exclusive world ownership
    /// while the host callback runs, so the audio callback waits rather than
    /// racing a plugin's state stream. Callers should treat project save as an
    /// explicit operation that may briefly interrupt live audio.
    #[must_use]
    pub fn capture_project_with_plugin_state(
        &self,
        source_file: &str,
        source_sha256: &str,
    ) -> Option<(
        crate::project::Project,
        Vec<crate::project::PluginStateDiagnostic>,
    )> {
        let bpm = self.snapshot().bpm;
        let meter = self.meter();
        let click = self.click_state();
        let synth_programs = self.synth_programs();
        let Ok(mut world) = self.world.lock() else {
            return None;
        };
        let session = world.session.clone();
        let mut project = crate::project::Project::from_session(
            &session,
            &world.plugins,
            source_file,
            source_sha256,
        );
        let diagnostics = project.capture_plugin_states(&session, &mut world.plugins);
        project.transport.bpm = Some(bpm);
        project.meter = Some(meter);
        project.click = click;
        project.synth_programs = synth_programs;
        Some((project, diagnostics))
    }

    /// Restore bounded opaque plugin state against the currently published
    /// session on the calling control thread.
    ///
    /// The world lock excludes the audio callback while native CLAP or VST3
    /// state entry points run. Every payload has already passed the project's
    /// schema, digest, size, authored-identity, and native-identity checks.
    /// Failures are returned per track and never hide parameter-only restore.
    #[must_use]
    pub fn restore_project_plugin_states(
        &self,
        project: &crate::project::Project,
    ) -> Vec<crate::project::PluginStateDiagnostic> {
        let mut world = match self.world.lock() {
            Ok(world) => world,
            Err(poisoned) => poisoned.into_inner(),
        };
        let session = world.session.clone();
        let diagnostics = project.restore_plugin_states(&session, &mut world.plugins);
        self.world_snapshot
            .store(Arc::new(build_world_snapshot(&world)));
        diagnostics
    }

    /// `true` once either half of the active duplex pair has faulted. The
    /// control side treats the pair as one transaction and refuses new
    /// commands until recovery replaces it.
    #[must_use]
    pub fn audio_stream_failed(&self) -> bool {
        self.audio_sink.stream_failed()
            || self
                .audio_input
                .as_ref()
                .is_some_and(AudioInput::stream_failed)
    }

    fn audio_command_path_unavailable(&self) -> bool {
        self.audio_stream_failed() || self.audio_recovery.active_incident().is_some()
    }

    /// Hand a droppable interactive gesture to the audio thread.
    ///
    /// These are one-shot user actions (transport, fader, mute, launch,
    /// plugin-param nudge, ...). If the 256-slot command channel is
    /// momentarily saturated the gesture is simply not applied and the
    /// user repeats it; blocking the UI thread on a full channel would
    /// be worse than dropping one idempotent nudge. Correctness-critical
    /// bursts and undo inverses use [`Self::send`] / [`Self::deliver`]
    /// instead, which block briefly and surface a typed error.
    fn nudge(&self, cmd: Command) -> bool {
        let logged = LoggedCommand::from_command(&cmd);
        // Droppable by design: single interactive gesture, user repeats
        // if the channel is transiently full.
        if try_admit_nudge(&self.cmd_tx, || self.audio_command_path_unavailable(), cmd) {
            self.record_delivered_command(logged);
            true
        } else {
            false
        }
    }

    /// Hand a must-deliver [`Command`] to the audio thread, blocking
    /// briefly against the draining audio thread. Returns a typed
    /// [`DeliveryError`] when the stream is dead or the channel stays
    /// saturated past [`MUST_DELIVER_TIMEOUT`], so callers can surface
    /// the failure instead of silently losing state.
    fn deliver(&self, cmd: Command) -> Result<(), DeliveryError> {
        let logged = LoggedCommand::from_command(&cmd);
        let result = deliver_command(
            &self.cmd_tx,
            || self.audio_command_path_unavailable(),
            MUST_DELIVER_TIMEOUT,
            cmd,
        );
        if result.is_ok() {
            self.record_delivered_command(logged);
        }
        result
    }

    /// Send a raw [`Command`] with must-deliver semantics. Use the
    /// typed helpers above when you can; this exists so higher-level
    /// code that already has a [`Command`] value (notably
    /// [`crate::project::Project::apply`]) can forward it and observe
    /// whether it reached the audio thread. Returns [`DeliveryError`]
    /// when the command could not be delivered.
    pub fn send(&self, cmd: Command) -> Result<(), DeliveryError> {
        self.deliver(cmd)
    }

    /// Force the stream-failed flag for tests that exercise the
    /// dead-stream must-deliver path without a real device fault.
    #[cfg(test)]
    pub(crate) fn simulate_stream_failure(&self) {
        self.audio_sink
            .stream_failed_flag()
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Push a user-initiated mutation through the command channel
    /// while recording its inverse on the undo manager. `label` is
    /// shown in the `:undo-list` modal and is otherwise opaque.
    ///
    /// The runtime locks the audio-thread world long enough to read
    /// the prior session / plugin state, computes the inverse, then
    /// releases the lock and dispatches the forward command. The
    /// audio thread sees an ordinary command identical to what the
    /// typed `set_volume` / `set_pan` / ... helpers send.
    ///
    /// Returns `false` when the command refers to indices that are out
    /// of range or to a launcher state that cannot be captured (the
    /// forward command still reaches the audio thread in that case so
    /// the user-visible effect matches the non-undoable path), or when
    /// the forward command could not be delivered (a dead stream or a
    /// channel saturated past the deadline); in the delivery-failure
    /// case no inverse is recorded, so the undo manager never holds an
    /// inverse for a command that never took effect.
    pub fn push_command_undoable(&self, cmd: UndoableCommand, label: impl Into<String>) -> bool {
        let label = label.into();
        // Capture the inverse on the control side. Holding the world
        // lock here is fine because the audio thread only locks it for
        // the duration of a block; the lock is uncontended in practice.
        let inverse = {
            let world = match self.world.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            Self::compute_inverse(&cmd, &world)
        };
        // Forward the command after dropping the lock so the audio
        // thread can immediately drain it on its next block. This is a
        // must-deliver path: record the inverse only once the forward
        // command actually reached the audio thread, so the undo
        // manager never holds an inverse for a command that never took
        // effect.
        let forward_cmd: Command = cmd.clone().into();
        if self.deliver(forward_cmd).is_err() {
            return false;
        }
        match inverse {
            Some(inv) => {
                if let Ok(mut mgr) = self.undo_manager.lock() {
                    mgr.push_undoable(cmd, inv, label);
                }
                true
            }
            None => false,
        }
    }

    /// Record a transport / cue command in the edit log without
    /// pairing it with an inverse. The forward command is delivered
    /// with must-deliver semantics; when delivery fails (a dead stream
    /// or a saturated channel) the record is not written, so the edit
    /// log never shows a command the audio thread never applied.
    pub fn push_visibility(&self, cmd: VisibilityCommand, label: impl Into<String>) {
        let forward = cmd.to_command();
        if self.deliver(forward).is_err() {
            return;
        }
        if let Ok(mut mgr) = self.undo_manager.lock() {
            mgr.push_visibility(cmd, label);
        }
    }

    /// Reverse the most recent undoable record by dispatching its
    /// stored inverse. Returns `true` when something was undone.
    ///
    /// A dead stream is checked before the undo manager advances, so a
    /// failed inverse never leaves the manager pointing past a change
    /// the audio thread never reversed.
    pub fn undo(&self) -> bool {
        if self.audio_command_path_unavailable() {
            return false;
        }
        let Some(inverse) = self.undo_manager.lock().ok().and_then(|mut m| m.undo()) else {
            return false;
        };
        self.deliver(inverse).is_ok()
    }

    /// Re-apply the most recently undone record. Returns `true` when
    /// something was redone. As with [`Self::undo`], a dead stream is
    /// checked before the manager advances.
    pub fn redo(&self) -> bool {
        if self.audio_command_path_unavailable() {
            return false;
        }
        let Some(forward) = self.undo_manager.lock().ok().and_then(|mut m| m.redo()) else {
            return false;
        };
        self.deliver(forward).is_ok()
    }

    /// Snapshot the current edit log (oldest first). The clones are
    /// cheap (string label + small enums); the manager is not held
    /// across the call.
    #[must_use]
    pub fn undo_log(&self) -> Vec<EditRecord> {
        self.undo_manager
            .lock()
            .map(|m| m.done_iter().cloned().collect())
            .unwrap_or_default()
    }

    /// `(done_len, redo_len, capacity)` triple for the undo manager.
    #[must_use]
    pub fn undo_stats(&self) -> (usize, usize, usize) {
        self.undo_manager
            .lock()
            .map_or((0, 0, 0), |m| (m.done_len(), m.redo_len(), m.capacity()))
    }

    /// Clear both undo + redo stacks. Called from the control thread
    /// when a fresh session is swapped in; the runtime does not do
    /// this automatically on a full-session commit because users sometimes
    /// want to undo back across a session swap.
    pub fn clear_undo(&self) {
        if let Ok(mut m) = self.undo_manager.lock() {
            m.clear();
        }
    }

    fn compute_inverse(cmd: &UndoableCommand, world: &AudioWorld) -> Option<UndoableCommand> {
        match cmd {
            UndoableCommand::SetPluginParam {
                track_idx,
                param_id,
                ..
            } => {
                let host = world
                    .plugins
                    .instruments
                    .get(*track_idx)
                    .and_then(|slot| slot.as_ref())?;
                let prior = host.get_param(*param_id)?;
                Some(plugin_param_inverse(*track_idx, *param_id, prior))
            }
            UndoableCommand::SetPluginParamMapping {
                track_idx,
                param_id,
                ..
            }
            | UndoableCommand::RemovePluginParamMapping {
                track_idx,
                param_id,
            } => {
                let prior = world
                    .plugins
                    .param_mappings
                    .iter()
                    .find(|m| m.track_idx == *track_idx && m.param_id == *param_id)
                    .map(|m| ParamMappingSnapshot {
                        track_idx: m.track_idx,
                        param_id: m.param_id,
                        range: m.range,
                        evaluator: m.evaluator.clone(),
                        host_name: m.host_name.clone(),
                        param_name: m.param_name.clone(),
                    });
                Some(plugin_mapping_inverse(*track_idx, *param_id, prior))
            }
            UndoableCommand::LaunchClip { track, .. } | UndoableCommand::StopTrack { track } => {
                let state = LauncherTrackState {
                    track: *track,
                    playing_scene: world.launcher.playing_scene(*track),
                };
                inverse_against_session(cmd, &world.session, Some(&state))
            }
            UndoableCommand::LaunchScene { scene } => {
                // A full-scene launch fires every non-empty cell in the
                // column, so its inverse must restore each affected
                // track's prior playing scene (or stop it if none was
                // playing), not just one. Capture one state per track
                // that carries a clip for `scene`, reading the prior
                // playing scene from the launcher before the forward
                // command mutates it.
                let states = world
                    .session
                    .tracks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.has_clip(*scene))
                    .map(|(track, _)| LauncherTrackState {
                        track,
                        playing_scene: world.launcher.playing_scene(track),
                    })
                    .collect();
                Some(UndoableCommand::RestoreLauncher { states })
            }
            _ => inverse_against_session(cmd, &world.session, None),
        }
    }

    /// Drop the runtime, stopping the audio thread.
    pub fn shutdown(self) {
        drop(self);
    }

    /// Reopen the exact persistent device and configuration facts retained in
    /// the current plan.
    ///
    /// A fresh catalog is used only to revalidate the saved facts. This method
    /// never renegotiates or selects a name-matched replacement. Any device or
    /// configuration drift returns a field-specific profile diagnostic before
    /// the old stream or transport is touched.
    pub fn reopen_audio(
        &mut self,
        profile: &AudioProfile,
        overrides: &AudioInvocationOverrides,
    ) -> Result<(), RuntimeError> {
        if self.audio_recovery.active_incident().is_some() || self.audio_stream_failed() {
            self.recover_audio_exact(profile, overrides).map(|_| ())
        } else {
            self.reopen_audio_transaction(profile, overrides, false)
        }
    }

    /// Recover a previously observed fault onto the exact original device and
    /// configuration.
    ///
    /// Call [`Self::poll_audio_fault`] from the application control loop. This
    /// method refuses absent or changed hardware, prepares the replacement off
    /// the callback, discards commands and MIDI events accumulated during the
    /// gap, commits through the existing duplex transaction, and resumes only
    /// if transport had been playing when the incident began.
    pub fn recover_audio_exact(
        &mut self,
        profile: &AudioProfile,
        overrides: &AudioInvocationOverrides,
    ) -> Result<AudioRecoveryReport, RuntimeError> {
        if self.audio_recovery.active_incident().is_none() && self.poll_audio_fault().is_none() {
            return Err(AudioRecoveryError::NoActiveIncident.into());
        }
        let catalog = enumerate_audio_devices();
        let permit = self.audio_recovery.authorize_exact(&catalog)?;
        let plan = self.audio_recovery.active_plan().clone();
        let intent = {
            let world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            derive_audio_source_intent(&world.session)
        };
        let refreshed = resolve_and_negotiate(&intent, profile, overrides, &catalog)?;
        ensure_same_reopen_request(&plan.requested, &refreshed.requested)?;
        self.reopen_audio_plan_transaction(&plan, true)?;
        self.complete_audio_recovery(permit)
    }

    /// Recover onto one explicitly approved fallback device while preserving
    /// the active processing configuration.
    ///
    /// `candidate` must be a complete plan already resolved by the ordinary
    /// profile negotiator and displayed to the operator. `approval` must have
    /// been created for the active incident and this exact candidate. In-place
    /// recovery permits device identity changes, but rejects sample-rate,
    /// buffer, format, channel, role, input-presence, and clock-policy changes
    /// because those require a deliberate runtime rebuild rather than a hidden
    /// state reset.
    pub fn recover_audio_with_approval(
        &mut self,
        candidate: &AudioOpenPlan,
        approval: &AudioRecoveryApproval,
    ) -> Result<AudioRecoveryReport, RuntimeError> {
        if self.audio_recovery.active_incident().is_none() && self.poll_audio_fault().is_none() {
            return Err(AudioRecoveryError::NoActiveIncident.into());
        }
        let catalog = enumerate_audio_devices();
        let permit = self
            .audio_recovery
            .authorize_changed(candidate, &catalog, Some(approval))?;
        ensure_recovery_processing_compatible(self.audio_recovery.active_plan(), candidate)?;
        self.reopen_audio_plan_transaction(candidate, true)?;
        self.complete_audio_recovery(permit)
    }

    fn complete_audio_recovery(
        &mut self,
        permit: AudioRecoveryPermit,
    ) -> Result<AudioRecoveryReport, RuntimeError> {
        if self.audio_fault_context.is_none() {
            return Err(AudioRecoveryError::NoActiveIncident.into());
        }
        let session_revision_after = {
            let world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            world.session_revision
        };
        let recovered_at_ns =
            u64::try_from(self.audio_recovery_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
        // Finalize both callback counters only after every other report fact
        // has been captured. The atomic swaps below are the report evidence
        // horizon: every stale discard linearizes wholly before or after it.
        self.fold_replacement_discards_into_fault_context();
        let context = self
            .audio_fault_context
            .expect("fault context was checked before report finalization");
        let report = self
            .audio_recovery
            .complete(
                permit,
                AudioRecoveryCompletion {
                    recovered_at_ns,
                    transport_tick_before: context.transport_tick,
                    transport_tick_after: self.transport.tick(),
                    session_revision_before: context.session_revision,
                    session_revision_after,
                    stale_commands_discarded_before_report: context
                        .stale_commands_discarded_before_report,
                    stale_input_events_discarded_before_report: context
                        .stale_input_events_discarded_before_report,
                    notes_silenced: context.notes_silenced,
                    transport_resumed: context.transport_was_playing,
                },
            )?
            .clone();
        self.audio_fault_context = None;
        if context.transport_was_playing {
            self.pulse.start_active();
            self.transport.play();
        }
        Ok(report)
    }

    /// Stop one replacement callback's discard observation and preserve its
    /// evidence in the incident context. Failed reopen attempts may establish
    /// multiple cutoffs before one succeeds, so each attempt must fold rather
    /// than reset its observed gap work.
    fn fold_replacement_discards_into_fault_context(&mut self) {
        let commands = self.cmd_tx.admission.take_discarded_before_report();
        self.cmd_tx.admission.finish_replacement_without_report();
        self.midi_inputs.finish_replacement_cutoff_observation();
        let inputs = self.midi_inputs.take_discarded_before_cutoff();
        if let Some(context) = self.audio_fault_context.as_mut() {
            accumulate_audio_fault_discards(context, commands, inputs);
        }
    }

    fn reopen_audio_transaction(
        &mut self,
        profile: &AudioProfile,
        overrides: &AudioInvocationOverrides,
        discard_gap_events: bool,
    ) -> Result<(), RuntimeError> {
        let catalog = enumerate_audio_devices();
        let plan = self.audio_recovery.active_plan().clone();
        plan.revalidate(&catalog)?;
        let intent = {
            let world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            derive_audio_source_intent(&world.session)
        };
        let refreshed = resolve_and_negotiate(&intent, profile, overrides, &catalog)?;
        ensure_same_reopen_request(&plan.requested, &refreshed.requested)?;
        self.reopen_audio_plan_transaction(&plan, discard_gap_events)
    }

    fn reopen_audio_plan_transaction(
        &mut self,
        plan: &AudioOpenPlan,
        discard_gap_events: bool,
    ) -> Result<(), RuntimeError> {
        let (hardware_output_map, hardware_input_map) = {
            let world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            let output = resolve_hardware_output_map(&world.session, &plan.output)?;
            let input = plan
                .input
                .as_ref()
                .map(|endpoint| resolve_hardware_input_map(&world.session, endpoint))
                .transpose()?
                .flatten();
            (output, input)
        };
        let clock_plan = plan.clock_plan()?;
        let logical_input_channels = plan.input.as_ref().map(|endpoint| {
            hardware_input_map
                .as_ref()
                .map_or(endpoint.channels, |map| {
                    map.channel_map().logical_channels()
                })
        });
        let maximum_output_frames = plan.output.buffer_frames.unwrap_or(4096) as usize;
        let PreparedInputClockBridge {
            producer: input_bridge_producer,
            consumer: input_clock_bridge,
            telemetry: audio_bridge_telemetry,
            logical_channels: bridged_input_channels,
        } = prepare_input_clock_bridge(&clock_plan, logical_input_channels, maximum_output_frames)?;
        let mut bridged_recorder = bridged_input_channels
            .map(|channels| LoopRecorder::new_push(channels, clock_plan.output_rate_hz))
            .transpose()?;
        let next_audio_clock_drift = clock_plan
            .input_rate_hz
            .map(|input_rate| ClockDriftMeter::new(input_rate, clock_plan.output_rate_hz))
            .transpose()?;
        let (recovery_cutoff_ack_tx, recovery_cutoff_ack_rx) = if discard_gap_events {
            let (sender, receiver) = bounded(1);
            (Some(sender), Some(receiver))
        } else {
            (None, None)
        };
        let block_fn = make_block_fn(
            self.world.clone(),
            self.deps.clone(),
            recovery_cutoff_ack_tx,
        );
        let prepared = PreparedAudioIo::prepare_negotiated_with_channel_maps(
            plan,
            &self.transport,
            block_fn,
            self.audio_sink.telemetry(),
            self.audio_input_buffer_frames,
            hardware_output_map.is_some(),
            hardware_input_map
                .as_ref()
                .map(|map| map.channel_map().clone()),
            input_bridge_producer,
        )?;

        self.transport.stop();
        if let Some(input) = self.audio_input.as_mut() {
            input.pause()?;
        }
        self.audio_sink.pause()?;
        let mut world = match self.world.lock() {
            Ok(world) => world,
            Err(error) => error.into_inner(),
        };
        if let Some(synth) = world.synth_opt.as_mut() {
            synth.all_notes_off();
        }
        let mut rollback = stage_audio_reopen(
            &mut world,
            input_clock_bridge,
            hardware_output_map,
            hardware_input_map,
        );
        drop(world);
        if discard_gap_events {
            let commands = discard_stale_commands(&self.deps.cmd_rx);
            let inputs = discard_stale_midi_input_events(self.midi_inputs.as_ref());
            if let Some(context) = self.audio_fault_context.as_mut() {
                accumulate_audio_fault_discards(context, commands, inputs);
            }
        }
        let mut active = match prepared.start() {
            Ok(active) => active,
            Err(error) => {
                let mut world = match self.world.lock() {
                    Ok(world) => world,
                    Err(error) => error.into_inner(),
                };
                rollback_audio_reopen(&mut world, rollback);
                drop(world);
                if let Some(input) = self.audio_input.as_mut() {
                    let _ = input.start();
                }
                let _ = self.audio_sink.start();
                if discard_gap_events {
                    self.fold_replacement_discards_into_fault_context();
                }
                return Err(error.into());
            }
        };
        if let Some(ack) = recovery_cutoff_ack_rx
            && ack
                .recv_timeout(std::time::Duration::from_millis(500))
                .is_err()
        {
            let mut world = match self.world.lock() {
                Ok(world) => world,
                Err(error) => error.into_inner(),
            };
            rollback_audio_reopen(&mut world, rollback);
            drop(world);
            drop(active);
            if let Some(input) = self.audio_input.as_mut() {
                let _ = input.start();
            }
            let _ = self.audio_sink.start();
            if discard_gap_events {
                self.fold_replacement_discards_into_fault_context();
            }
            return Err(RuntimeError::AudioRecoveryCallbackTimeout { timeout_ms: 500 });
        }
        let new_recorder = if let Some(consumer) = active.input_consumer.take() {
            let sample_rate = active
                .input
                .as_ref()
                .expect("input consumer is paired with an input stream")
                .sample_rate();
            Some(LoopRecorder::new(consumer, sample_rate))
        } else if bridged_input_channels.is_some() {
            bridged_recorder.take()
        } else {
            None
        };
        let mut world = match self.world.lock() {
            Ok(world) => world,
            Err(error) => error.into_inner(),
        };
        if let Err(error) = commit_audio_reopen_state(&mut world, new_recorder, &mut rollback) {
            rollback_audio_reopen(&mut world, rollback);
            drop(world);
            drop(active);
            if let Some(input) = self.audio_input.as_mut() {
                let _ = input.start();
            }
            let _ = self.audio_sink.start();
            if discard_gap_events {
                self.fold_replacement_discards_into_fault_context();
            }
            return Err(error.into());
        }
        world.input_levels = active.input.as_ref().map(AudioInput::levels);
        for route in &mut world.session.performance_routes {
            route.inputs.fill(GestureInput::default());
        }
        drop(world);
        self.audio_sink = active.output;
        self.audio_input = active.input;
        self.audio_clock_plan = active.clock_plan;
        self.audio_bridge_telemetry = audio_bridge_telemetry;
        self.audio_clock_drift = Mutex::new(next_audio_clock_drift);
        self.audio_round_trip = Mutex::new(None);
        self.record_audio_clock_evidence(AudioClockEvidencePhase::Reopened);
        Ok(())
    }
}

fn ensure_same_reopen_request(
    previous: &neume_rt::ResolvedAudioRequest,
    refreshed: &neume_rt::ResolvedAudioRequest,
) -> Result<(), AudioProfileError> {
    ensure_same_reopen_stream("output", &previous.output, &refreshed.output)?;
    match (&previous.input, &refreshed.input) {
        (Some(previous), Some(refreshed)) => {
            ensure_same_reopen_stream("input", previous, refreshed)?;
        }
        (None, None) => {}
        _ => {
            return Err(AudioProfileError::InvalidField {
                field: "reopen.input".to_owned(),
                detail: "application-loaded profile changed whether input is enabled".to_owned(),
            });
        }
    }
    if previous.clock != refreshed.clock {
        return Err(AudioProfileError::InvalidField {
            field: "reopen.clock".to_owned(),
            detail: "application-loaded duplex clock policy changed".to_owned(),
        });
    }
    if previous.fallback != refreshed.fallback {
        return Err(AudioProfileError::InvalidField {
            field: "reopen.fallback".to_owned(),
            detail: "application-loaded fallback policy changed".to_owned(),
        });
    }
    Ok(())
}

fn ensure_same_reopen_stream(
    direction: &str,
    previous: &neume_rt::ResolvedAudioStreamRequest,
    refreshed: &neume_rt::ResolvedAudioStreamRequest,
) -> Result<(), AudioProfileError> {
    macro_rules! same_field {
        ($field:ident) => {
            if previous.$field != refreshed.$field {
                return Err(AudioProfileError::InvalidField {
                    field: format!("reopen.{direction}.{}", stringify!($field)),
                    detail: "application-loaded request changed".to_owned(),
                });
            }
        };
    }
    same_field!(device);
    same_field!(sample_rate_hz);
    same_field!(buffer_frames);
    same_field!(sample_format);
    same_field!(channels);
    same_field!(minimum_channels);
    same_field!(roles);
    Ok(())
}

impl Drop for LiveRuntime {
    fn drop(&mut self) {
        // Quitting drops the runtime directly (the TUI's quit path and
        // [`shutdown`](Self::shutdown) both just drop `self`). Flush
        // note-offs to external MIDI here, on the control thread, while
        // the engine and its `MidiSink` are still alive: this runs
        // before any field teardown, so the CC120 / CC123 panic is
        // posted to the sink's queue and the sink's drain thread
        // forwards it before the port connections close. Without this,
        // a quit mid-note leaves external gear holding the note.
        self.deps.engine.flush_external_notes_off();

        // Signal the teardown thread to finish draining any handed-over
        // session state and exit, then join it so it never outlives the
        // runtime. The audio sink (and its callback's `teardown_tx`
        // clone) drops with the remaining fields after this returns; the
        // thread stops on the shutdown flag rather than on channel
        // disconnection, so no session swap can be lost to a dropped
        // sender race during quit.
        self.teardown_shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.teardown_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Render `session` + `plugins` to an interleaved stereo `f32` buffer
/// without opening a cpal device.
///
/// The function builds the same audio-thread state that
/// [`LiveRuntime::start_with_plugins`] builds, manually stamps
/// `sample_rate` onto the transport, starts the transport, and calls
/// [`audio_tick`] in a tight loop until `total_frames` frames have
/// been rendered. The returned buffer has length
/// `2 * total_frames`.
///
/// The arrangement is pre-queued the same way the live path does it;
/// `auto_start_arrangement` and `loop_arrangement` from `options` are
/// honoured. The built-in synth is included unless
/// `options.enable_builtin_synth` is `false`. External MIDI / audio
/// input options are ignored: this entry point is meant for headless
/// rendering and explicitly drops them.
///
/// Errors only surface if `frames_per_block` is `0`. A plugin process failure
/// silences the offending track for that block. The live runtime exposes the
/// corresponding typed diagnostic through [`LiveRuntime::drain_diagnostics`].
pub fn render_offline(
    session: Session,
    plugins: LivePlugins,
    options: &RuntimeOptions,
    sample_rate: u32,
    frames_per_block: u32,
    total_frames: u64,
) -> Result<Vec<f32>, RuntimeError> {
    let mut noop = |_: u64, _: u64| {};
    render_offline_with_progress(
        session,
        plugins,
        options,
        sample_rate,
        frames_per_block,
        total_frames,
        &mut noop,
    )
}

/// Like [`render_offline`], reporting completed and total frames after
/// every rendered block.
pub fn render_offline_with_progress(
    session: Session,
    plugins: LivePlugins,
    options: &RuntimeOptions,
    sample_rate: u32,
    frames_per_block: u32,
    total_frames: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<f32>, RuntimeError> {
    render_offline_inner(
        session,
        plugins,
        OfflineRenderContext {
            options,
            sample_rate,
            frames_per_block,
            total_frames,
            gather_stats: false,
            stem_selection: None,
            progress,
        },
    )
    .map(|render| render.samples)
}

/// Render the existing final master and optional offline stem taps in one
/// scheduler and mixer traversal per block.
///
/// `selection` is validated against the frozen session before transport,
/// plugin, scheduler, or mixer work begins. Every returned buffer shares the
/// same frame and transport origin.
pub fn render_offline_with_stems(
    session: Session,
    plugins: LivePlugins,
    options: &RuntimeOptions,
    sample_rate: u32,
    frames_per_block: u32,
    total_frames: u64,
    selection: &StemSelection,
) -> Result<OfflineStemRender, RuntimeError> {
    let mut noop = |_: u64, _: u64| {};
    render_offline_with_stems_and_progress(
        session,
        plugins,
        options,
        sample_rate,
        frames_per_block,
        total_frames,
        selection,
        &mut noop,
    )
}

/// Like [`render_offline_with_stems`], reporting completed and total frames
/// after every block.
#[allow(clippy::too_many_arguments)]
pub fn render_offline_with_stems_and_progress(
    session: Session,
    plugins: LivePlugins,
    options: &RuntimeOptions,
    sample_rate: u32,
    frames_per_block: u32,
    total_frames: u64,
    selection: &StemSelection,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<OfflineStemRender, RuntimeError> {
    let render = render_offline_inner(
        session,
        plugins,
        OfflineRenderContext {
            options,
            sample_rate,
            frames_per_block,
            total_frames,
            gather_stats: false,
            stem_selection: Some(selection),
            progress,
        },
    )?;
    let (stems, manifest) = render
        .stems
        .expect("stem selection always installs an offline capture");
    Ok(OfflineStemRender {
        master: render.samples,
        stems,
        manifest,
    })
}

/// One track's loudness summary, gathered at the end of an offline
/// render. Used by `neume meter --analyze` to report per-bus mix
/// balance without having to render and analyze each track as its
/// own WAV.
#[derive(Clone, Debug)]
pub struct TrackStats {
    /// Display name of the track.
    pub name: String,
    /// Track kind (Midi / Audio / Send / Master) as a string for the
    /// reporting layer.
    pub kind: String,
    /// EBU R128 gated integrated loudness across the entire render.
    pub integrated_lufs: f32,
    /// Short-term (3 s window) loudness at the end of the render.
    pub short_term_lufs: f32,
    /// True peak left in dBTP across the render.
    pub true_peak_l_db: f32,
    /// True peak right in dBTP across the render.
    pub true_peak_r_db: f32,
}

/// Like [`render_offline`] but additionally returns per-track loudness
/// summaries gathered from the mixdown's per-track LUFS meters at the
/// end of the render. The returned `track_stats` is parallel to the
/// session's `tracks` vector. Use this for headless mix-balance
/// analysis (CI assertions, the `neume meter --analyze` CLI); during
/// live playback the TUI's meter strip reads the same data per-block
/// from [`RuntimeSnapshot::track_lufs_short_term`].
pub fn render_offline_with_stats(
    session: Session,
    plugins: LivePlugins,
    options: &RuntimeOptions,
    sample_rate: u32,
    frames_per_block: u32,
    total_frames: u64,
) -> Result<(Vec<f32>, Vec<TrackStats>), RuntimeError> {
    let mut noop = |_: u64, _: u64| {};
    render_offline_with_stats_and_progress(
        session,
        plugins,
        options,
        sample_rate,
        frames_per_block,
        total_frames,
        &mut noop,
    )
}

/// Like [`render_offline_with_stats`], reporting completed and total
/// frames after every rendered block.
pub fn render_offline_with_stats_and_progress(
    session: Session,
    plugins: LivePlugins,
    options: &RuntimeOptions,
    sample_rate: u32,
    frames_per_block: u32,
    total_frames: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(Vec<f32>, Vec<TrackStats>), RuntimeError> {
    let render = render_offline_inner(
        session,
        plugins,
        OfflineRenderContext {
            options,
            sample_rate,
            frames_per_block,
            total_frames,
            gather_stats: true,
            stem_selection: None,
            progress,
        },
    )?;
    Ok((render.samples, render.stats))
}

/// Shared offline-render implementation. Sets up an [`AudioWorld`],
/// drives the audio loop block by block, and (when `gather_stats` is
/// `true`) drains the mixdown's per-track loudness meters at the end.
/// The two public entry points are thin wrappers over this.
struct OfflineRenderContext<'a> {
    options: &'a RuntimeOptions,
    sample_rate: u32,
    frames_per_block: u32,
    total_frames: u64,
    gather_stats: bool,
    stem_selection: Option<&'a StemSelection>,
    progress: &'a mut dyn FnMut(u64, u64),
}

struct OfflineRenderResult {
    samples: Vec<f32>,
    stats: Vec<TrackStats>,
    stems: Option<(Vec<crate::stems::RenderedStem>, crate::stems::StemManifest)>,
}

fn render_offline_inner(
    session: Session,
    mut plugins: LivePlugins,
    context: OfflineRenderContext<'_>,
) -> Result<OfflineRenderResult, RuntimeError> {
    let OfflineRenderContext {
        options,
        sample_rate,
        frames_per_block,
        total_frames,
        gather_stats,
        stem_selection,
        progress,
    } = context;
    if frames_per_block == 0 {
        return Err(RuntimeError::Audio(AudioError::Cpal(
            "frames_per_block must be > 0".to_owned(),
        )));
    }
    let stem_capture = stem_selection
        .map(|selection| {
            StemCapture::new(
                &session,
                selection,
                sample_rate,
                frames_per_block,
                total_frames,
            )
        })
        .transpose()?;
    let transport = Transport::new();
    transport.set_meter(session.meter.beats_per_bar, session.meter.beat_unit);
    transport.set_cycle_ticks(session.bar_ticks(transport.ppq()));
    let session_tempo = build_runtime_tempo_map(&session.tempo_map);
    if session_tempo.point_count() > 1
        || session_tempo
            .points()
            .next()
            .is_some_and(|p| (p.bpm - neume_engine::DEFAULT_BPM).abs() > 1e-9)
    {
        transport.set_tempo_map(session_tempo);
    }
    if options.initial_bpm > 0.0 {
        transport.set_bpm(options.initial_bpm);
    }
    transport.set_sample_rate(sample_rate);

    // Offline rendering never opens external MIDI; the audio thread
    // routes synth: / vst3: / clap: destinations entirely inside this
    // process.
    let engine_builder = Engine::new(transport.clone());
    let engine: Arc<Engine> = Arc::new(engine_builder);
    engine.set_click_enabled(session.click_default_enabled);

    let metrics = Arc::new(Metrics::new());
    metrics
        .track_count
        .store(session.tracks.len(), Ordering::Relaxed);

    let (cmd_tx, cmd_rx) = command_channel(256);
    // Establish the transport's play / count-in state before the render
    // loop. The loop advances the transport ahead of each `audio_tick`
    // (the driver ordering), so the play-head must already be running by
    // the first block; queuing these as commands would only take effect
    // after the first advance and prepend a block of leading silence.
    // `Command::Play` / `Command::ArmCountIn` are pure transport calls,
    // so applying them directly is equivalent.
    if session.count_in_bars > 0 {
        transport.arm_count_in(session.count_in_bars);
    }
    transport.play();

    let pulse = Arc::new(PulseClock::new(transport.clone()));
    let mut launcher = Launcher::with_pulse(pulse.clone());

    if options.auto_start_arrangement && !session.arrangement.is_empty() {
        let bar_ticks = session.bar_ticks(transport.ppq());
        for sect in session.arrangement.clone() {
            let _ = launcher.launch_scene_at(
                &session,
                sect.scene_index,
                Ticks::from(sect.start_bar) * bar_ticks,
                sect.intensity,
            );
        }
        if options.loop_arrangement {
            let total = session
                .arrangement
                .iter()
                .map(|s| s.end_bar)
                .max()
                .unwrap_or(0);
            if total > 0 {
                let total_ticks = Ticks::from(total) * bar_ticks;
                for sect in session.arrangement.clone() {
                    let _ = launcher.launch_scene_at(
                        &session,
                        sect.scene_index,
                        Ticks::from(sect.start_bar) * bar_ticks + total_ticks,
                        sect.intensity,
                    );
                }
            }
        }
    }

    let mut mixdown = MixDown::new(sample_rate as f32, frames_per_block as usize);
    mixdown.rebuild(&session);
    if let Some(capture) = stem_capture {
        mixdown.set_offline_stem_capture(capture);
    }

    let track_count = session.tracks.len();
    plugins.prepare_for_device(track_count, sample_rate as f32, frames_per_block as usize)?;
    let mapping_states = plugins.parameter_mapping_states(&session)?;
    let authored = AuthoredState::capture(&session, plugins.plugin_instances(), &mapping_states)?;
    let synth_opt = options
        .enable_builtin_synth
        .then(|| prepare_session_synth(&session, sample_rate as f32))
        .transpose()?;
    let scratch = prepare_audio_scratch(
        track_count,
        frames_per_block as usize,
        engine
            .dispatch_buffer_capacity()
            .saturating_add(mapping_states.len())
            .saturating_add(16),
    );
    let synth_tuning_ids = std::array::from_fn(|_| session.tuning.clone());

    let (rec_tx, _rec_rx) = crossbeam_channel::bounded::<FinishedRecording>(32);

    let mut world = AudioWorld {
        synth_opt,
        out_buf: scratch.out_buf,
        dispatch_scratch: Vec::with_capacity(engine.dispatch_buffer_capacity()),
        kernel_event_scratch: Vec::with_capacity(engine.dispatch_buffer_capacity()),
        mixdown,
        mixdown_sample_rate: sample_rate as f32,
        hardware_output_map: None,
        hardware_input_map: None,
        input_clock_bridge: None,
        input_levels: None,
        launcher,
        pending_swaps: Vec::with_capacity(MAX_PENDING_SCHEDULE_SWAPS),
        deferred_session_load: None,
        session,
        session_revision: 0,
        state_epoch: 0,
        authored,
        manual_override_provenance: ManualOverrideProvenance::default(),
        synth_tuning_ids,
        audio_recorder: None,
        active_recording: None,
        take_counter: 0,
        plugins,
        plugin_track_bufs: scratch.plugin_track_bufs,
        plugin_event_scratch: scratch.plugin_event_scratch,
        plugin_silent_input: scratch.plugin_silent_input,
        send_effect_scratch: scratch.send_effect_scratch,
        pending_plugin_silence: false,
        monitor_taps: None,
        audio_output_tap: None,
        extra_routes: Vec::new(),
        plugin_gui_windows: std::collections::HashMap::new(),
        pending_plugin_gui_windows: HashMap::new(),
        plugin_gui_epoch: 0,
        clock_out: None,
        plugins_generation: 0,
        deferred_teardown: Vec::with_capacity(MAX_DEFERRED_TEARDOWNS),
    };
    // Offline rendering never swaps sessions, so no teardown thread runs
    // here; the receiver is dropped and the sender is never used.
    let (offline_teardown_tx, _) = bounded::<TeardownItem>(1);
    let deps = AudioDeps {
        transport: transport.clone(),
        pulse,
        engine,
        metrics,
        cmd_rx,
        cmd_tx_self: cmd_tx.clone(),
        rec_tx,
        enable_synth: options.enable_builtin_synth,
        external_midi_open: false,
        midi_inputs: Arc::new(MidiInputs::new()),
        window_handle: None,
        world: None,
        world_snapshot: Arc::new(WorldSnapshotCell::from_pointee(WorldSnapshot::default())),
        teardown_tx: offline_teardown_tx,
    };

    let total_samples = (total_frames as usize) * 2;
    let mut out = Vec::with_capacity(total_samples);
    let mut remaining = total_frames;
    // Reused per-block scratch that `audio_tick` fills in place; grown
    // only if a larger block ever arrives.
    let mut block_scratch: Vec<f32> = vec![0.0; (frames_per_block as usize) * 2];
    let mut transport_advances = 0_u64;
    let mut rendered_blocks = 0_u64;
    while remaining > 0 {
        let this_block = remaining.min(u64::from(frames_per_block)) as u32;
        let need = (this_block as usize) * 2;
        if block_scratch.len() < need {
            block_scratch.resize(need, 0.0);
        }
        // Advance the transport first so the block window is the single
        // source of truth (matching the cpal driver's ordering): the
        // count-in freeze, its metronome frame span, and the tempo-map
        // ramp are resolved here, not re-derived inside `audio_tick`.
        let adv = transport.advance_block(this_block);
        transport_advances += 1;
        audio_tick(
            &mut world,
            &deps,
            &mut block_scratch[..need],
            BlockWindow {
                start_tick: adv.start,
                end_tick: adv.end,
                frames: this_block,
                count_in_elapsed: adv.count_in_elapsed,
                count_in_frames: adv.count_in_frames,
            },
        );
        rendered_blocks += 1;
        world
            .mixdown
            .finish_offline_stem_block(&block_scratch[..need]);
        out.extend_from_slice(&block_scratch[..need]);
        remaining -= u64::from(this_block);
        progress(total_frames - remaining, total_frames);
    }

    let stats = if gather_stats {
        let mut s = Vec::with_capacity(world.session.tracks.len());
        for (idx, track) in world.session.tracks.iter().enumerate() {
            let kind = format!("{:?}", track.kind);
            let (integrated, short_term, tp_l, tp_r) =
                world.mixdown.track_loudness.get_mut(idx).map_or(
                    (f32::NEG_INFINITY, f32::NEG_INFINITY, -120.0, -120.0),
                    |m| {
                        (
                            m.integrated_lufs(),
                            m.short_term_lufs(),
                            m.true_peak_l_db(),
                            m.true_peak_r_db(),
                        )
                    },
                );
            s.push(TrackStats {
                name: track.name.clone(),
                kind,
                integrated_lufs: integrated,
                short_term_lufs: short_term,
                true_peak_l_db: tp_l,
                true_peak_r_db: tp_r,
            });
        }
        s
    } else {
        Vec::new()
    };
    let stems = world
        .mixdown
        .take_offline_stem_capture()
        .map(|capture| capture.finish(transport_advances, rendered_blocks))
        .transpose()?;
    Ok(OfflineRenderResult {
        samples: out,
        stats,
        stems,
    })
}

/// Write an interleaved stereo `f32` buffer to a 16-bit PCM WAV file
/// at `path`. Samples outside `[-1.0, 1.0]` are clamped.
///
/// Used by `neume play --output ...` and by integration tests that
/// want to assert against rendered audio.
pub fn write_stereo_wav(
    path: &std::path::Path,
    samples: &[f32],
    sample_rate: u32,
) -> std::io::Result<()> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)
        .map_err(|e| std::io::Error::other(format!("hound: {e}")))?;
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        w.write_sample(v)
            .map_err(|e| std::io::Error::other(format!("hound write: {e}")))?;
    }
    w.finalize()
        .map_err(|e| std::io::Error::other(format!("hound finalize: {e}")))?;
    Ok(())
}

/// Build a cpal callback that locks `world` once per block and runs
/// [`audio_tick`] against the captured [`AudioDeps`]. The same world
/// can be shared between successive callbacks across device swaps.
/// Open one MIDI input port for a single session input declaration.
/// Failure to open the OS subsystem or the matched port is non-fatal and is
/// retained by the runtime diagnostic authority.
fn open_input_bundle(
    name: &str,
    port: &str,
    channel: Option<u8>,
    event_clock: MidiInputEventClock,
    metrics: &Metrics,
) -> MidiInputBundle {
    let res = MidiInput::open_with_event_clock(&[port], 4096, event_clock);
    let input = match res {
        Ok(input) => {
            if input.open_ports().is_empty() {
                metrics
                    .diagnostics
                    .record_control(RuntimeDiagnostic::EndpointDegraded {
                        endpoint: RuntimeEndpointIdentity::MidiInput {
                            source: name.to_owned(),
                            requested_port: port.to_owned(),
                        },
                        stage: RuntimeStartupStage::Resolve,
                        reason: RuntimeDegradationReason::NoMatch,
                        fallback: RuntimeFallback::DropEvents,
                    });
                Some(input)
            } else {
                Some(input)
            }
        }
        Err(error) => {
            let (stage, reason) = match error {
                MidiInError::Init(_) => (
                    RuntimeStartupStage::Initialize,
                    RuntimeDegradationReason::SubsystemUnavailable,
                ),
                MidiInError::Connect(_) => (
                    RuntimeStartupStage::Connect,
                    RuntimeDegradationReason::ConnectFailed,
                ),
                MidiInError::NoPort(_) => (
                    RuntimeStartupStage::Resolve,
                    RuntimeDegradationReason::NoMatch,
                ),
            };
            metrics
                .diagnostics
                .record_control(RuntimeDiagnostic::EndpointDegraded {
                    endpoint: RuntimeEndpointIdentity::MidiInput {
                        source: name.to_owned(),
                        requested_port: port.to_owned(),
                    },
                    stage,
                    reason,
                    fallback: RuntimeFallback::DropEvents,
                });
            None
        }
    };
    MidiInputBundle {
        name: name.to_owned(),
        requested_port: port.to_owned(),
        input,
        channel_filter: channel,
        activity: AtomicU64::new(0),
    }
}

/// Translate a routed MIDI input event into the runtime side effects
/// requested by the route table. Called from the audio thread once
/// per dispatched event.
#[allow(clippy::too_many_arguments)]
fn dispatch_routed_event(
    cc_map: Option<(&[u8], &mut u8)>,
    msg: &MidiInputMessage,
    target: &neume_dsl::ast::RouteTarget,
    session: &Session,
    engine: &Engine,
    launcher: &mut Launcher,
    plugin_snapshot: &WorldSnapshot,
    plugin_event_scratch: &mut [Vec<PluginEvent>],
    diagnostics: &RuntimeDiagnosticAuthority,
    plugin_generation: u64,
    cmd_tx_for_self: &CommandSender,
    frame_offset: u32,
) {
    use neume_dsl::ast::RouteTarget;
    match target {
        RouteTarget::Bus { name } => {
            // Find the track whose name matches the bus / voice name
            // and re-emit the message as a SchedEvent at the current
            // tick. We use `engine.schedule` so the event flows
            // through the regular dispatch path.
            let dest = session
                .tracks
                .iter()
                .find(|t| &t.name == name)
                .map_or(neume_engine::Destination::EMPTY, |t| t.output);
            let channel = session
                .tracks
                .iter()
                .find(|t| &t.name == name)
                .map_or(0, |t| t.midi_channel);
            let sched = match msg {
                MidiInputMessage::NoteOn { key, velocity, .. } => Some(SchedEvent::NoteOn {
                    channel,
                    key: *key,
                    velocity: *velocity,
                    destination: dest,
                }),
                MidiInputMessage::NoteOff { key, velocity, .. } => Some(SchedEvent::NoteOff {
                    channel,
                    key: *key,
                    velocity: *velocity,
                    destination: dest,
                }),
                MidiInputMessage::Cc { cc, value, .. } => Some(SchedEvent::Cc {
                    channel,
                    cc: *cc,
                    value: *value,
                    destination: dest,
                }),
                MidiInputMessage::PitchBend { value, .. } => Some(SchedEvent::PitchBend {
                    channel,
                    value: *value,
                    destination: dest,
                }),
                MidiInputMessage::ChannelPressure { value, .. } => {
                    Some(SchedEvent::ChannelPressure {
                        channel,
                        value: *value,
                        destination: dest,
                    })
                }
                MidiInputMessage::PolyAftertouch { key, value, .. } => {
                    Some(SchedEvent::PolyAftertouch {
                        channel,
                        key: *key,
                        value: *value,
                        destination: dest,
                    })
                }
                _ => None,
            };
            if let Some(ev) = sched {
                engine.schedule(engine.transport().tick(), ev);
            }
        }
        RouteTarget::Param { host, name } => {
            // Resolve immutable parameter metadata captured before callback
            // ownership, then queue the scaled value through PluginEvent. Host
            // introspection and PluginHost::set_param are both control-side
            // operations and never run here.
            let Some(track_idx) = session.tracks.iter().position(|t| &t.name == host) else {
                return;
            };
            let Some(view) = plugin_snapshot.view(track_idx) else {
                return;
            };
            let Some(param) = view
                .params
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name))
            else {
                return;
            };
            let mut state_change = None;
            let value = match msg {
                MidiInputMessage::Cc { value, .. } => {
                    let mapped = match cc_map {
                        Some((table, state)) => {
                            let Some((mapped, next)) = map_cc(table, *state, *value) else {
                                return;
                            };
                            state_change = Some((state, next));
                            mapped
                        }
                        None => *value,
                    };
                    f32::from(mapped) / 127.0
                }
                MidiInputMessage::ChannelPressure { value, .. } => f32::from(*value) / 127.0,
                MidiInputMessage::PitchBend { value, .. } => (f32::from(*value) + 8192.0) / 16383.0,
                MidiInputMessage::NoteOn { velocity, .. } => f32::from(*velocity) / 127.0,
                _ => return,
            };
            let scaled = param.min + value * (param.max - param.min);
            let Some(events) = plugin_event_scratch.get_mut(track_idx) else {
                return;
            };
            if events.len() < events.capacity() {
                events.push(PluginEvent::ParamValue {
                    id: param.id,
                    value: scaled,
                    frame: frame_offset,
                });
                if let Some((state, next)) = state_change {
                    *state = next;
                }
            } else {
                diagnostics.record_plugin_callback(
                    RuntimePluginFailure::ParameterQueueFull,
                    track_idx,
                    plugin_generation,
                    Some(param.id),
                );
            }
        }
        RouteTarget::Command { name } => {
            let cmd = match name.to_ascii_lowercase().as_str() {
                "play" => Command::Play,
                "stop" => Command::Stop,
                "rewind" => Command::Rewind,
                _ => return,
            };
            // Droppable `try_send`: this is a route-fired transport
            // nudge re-queued from the audio thread onto its own
            // command channel; if the channel is momentarily full the
            // transport simply does not toggle on this event, which is
            // acceptable for a live performance gesture and must never
            // block the audio callback.
            let _ = cmd_tx_for_self.try_send(cmd);
        }
        RouteTarget::Scene { index } => {
            // A route firing a scene is a live, session-view gesture: it
            // carries no arrangement intensity even when the scene also
            // appears in the arrangement.
            let _ = launcher.launch_scene_at(session, *index, 0, None);
        }
        RouteTarget::SceneBank { .. } => {}
        RouteTarget::LaunchClip { track, scene } => {
            if let Some(idx) = session.tracks.iter().position(|t| &t.name == track) {
                let _ = launcher.launch_clip(session, idx, *scene, 0);
            }
        }
    }
}

fn map_cc(table: &[u8], state: u8, value: u8) -> Option<(u8, u8)> {
    use neume_dsl::schedule::{MIDI_CC_TRANSITION_BYTES, MIDI_CC_VALUES};
    if !value.is_ascii() || !state.is_ascii() {
        return None;
    }
    if table.len() == MIDI_CC_TRANSITION_BYTES {
        let offset = (usize::from(state) * MIDI_CC_VALUES + usize::from(value)) * 2;
        let output = table[offset];
        let next = table[offset + 1];
        return (output.is_ascii() && next.is_ascii()).then_some((output, next));
    }
    if table.len() != MIDI_CC_VALUES {
        return None;
    }
    let output = table[usize::from(value)];
    output.is_ascii().then_some((output, state))
}

fn dispatch_scene_bank(
    route: &mut crate::session::InputRoute,
    route_index: usize,
    message: &MidiInputMessage,
    session: &Session,
    launcher: &mut Launcher,
    now: Ticks,
) -> bool {
    let neume_dsl::ast::RouteTarget::SceneBank { scenes } = &route.target else {
        return false;
    };
    let MidiInputMessage::Cc { value, .. } = message else {
        return true;
    };
    let Some((slot, next)) = route
        .cc_map
        .as_deref()
        .and_then(|table| map_cc(table, route.cc_state, *value))
    else {
        return true;
    };
    if select_scene_bank(
        scenes,
        slot,
        &mut route.cc_selection,
        SceneBankOrigin::MidiRoute(route_index),
        session,
        launcher,
        now,
        false,
    ) {
        route.cc_state = next;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn select_scene_bank(
    scenes: &[String],
    slot: u8,
    last: &mut Option<u8>,
    origin: SceneBankOrigin,
    session: &Session,
    launcher: &mut Launcher,
    now: Ticks,
    exact: bool,
) -> bool {
    if !exact && *last == Some(slot) {
        return true;
    }
    let Some(name) = scenes.get(usize::from(slot)) else {
        return false;
    };
    let Some(index) = session.scenes.iter().position(|scene| scene.name == *name) else {
        return false;
    };
    let launch = if exact {
        launcher.launch_scene_from_at(session, index, now, now, Some(origin))
    } else {
        launcher.launch_scene_from(session, index, now, Some(origin))
    };
    if launch.is_ok() {
        *last = Some(slot);
        return true;
    }
    false
}

#[allow(
    clippy::too_many_arguments,
    reason = "dispatch uses the same prepared owners as ordinary routes"
)]
fn dispatch_performance_route(
    route: &mut crate::session::PerformanceRoute,
    binding: usize,
    message: &MidiInputMessage,
    source_channel: Option<u8>,
    session: &Session,
    engine: &Engine,
    launcher: &mut Launcher,
    plugin_snapshot: &WorldSnapshot,
    plugin_event_scratch: &mut [Vec<PluginEvent>],
    diagnostics: &RuntimeDiagnosticAuthority,
    plugin_generation: u64,
    commands: &CommandSender,
    now: Ticks,
) {
    let MidiInputMessage::Cc { value, .. } = *message else {
        return;
    };
    let Some((index, control)) = route.controls.iter().enumerate().find(|(_, control)| {
        control.cv.is_none() && route_matches(message, source_channel, &control.filter)
    }) else {
        return;
    };
    if control.on_downbeat() {
        route.inputs[index].midi = Some(value);
        return;
    }
    dispatch_performance_value(
        route,
        binding,
        index,
        value,
        session,
        engine,
        launcher,
        plugin_snapshot,
        plugin_event_scratch,
        diagnostics,
        plugin_generation,
        commands,
        now,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn dispatch_performance_value(
    route: &mut crate::session::PerformanceRoute,
    binding: usize,
    control_index: usize,
    value: u8,
    session: &Session,
    engine: &Engine,
    launcher: &mut Launcher,
    plugin_snapshot: &WorldSnapshot,
    plugin_event_scratch: &mut [Vec<PluginEvent>],
    diagnostics: &RuntimeDiagnosticAuthority,
    plugin_generation: u64,
    commands: &CommandSender,
    now: Ticks,
    downbeat_frame: Option<u32>,
) {
    let control = &route.controls[control_index];
    let Some((next, outputs)) = route.table.step(&control.gesture, route.state, value) else {
        return;
    };
    // One transition for the gesture, with every lane read from the same row.
    route.state = next;
    for (lane, (target, &output)) in route.outputs.iter().zip(outputs).enumerate() {
        if let neume_dsl::ast::RouteTarget::SceneBank { scenes } = target {
            select_scene_bank(
                scenes,
                output,
                &mut route.selections[lane],
                SceneBankOrigin::PerformanceLane { binding, lane },
                session,
                launcher,
                now,
                downbeat_frame.is_some(),
            );
        } else {
            dispatch_routed_event(
                None,
                &MidiInputMessage::Cc {
                    channel: 0,
                    cc: 0,
                    value: output,
                },
                target,
                session,
                engine,
                launcher,
                plugin_snapshot,
                plugin_event_scratch,
                diagnostics,
                plugin_generation,
                commands,
                downbeat_frame.unwrap_or(0),
            );
        }
    }
}

fn downbeat_in_window(window: BlockWindow, bar_ticks: Ticks) -> Option<Ticks> {
    let offset = window.start_tick.rem_euclid(bar_ticks);
    let boundary = if offset == 0 {
        window.start_tick
    } else {
        window.start_tick.checked_add(bar_ticks - offset)?
    };
    (boundary < window.end_tick).then_some(boundary)
}

fn dispatch_downbeat_macros(world: &mut AudioWorld, deps: &AudioDeps, window: BlockWindow) {
    let bar_ticks = world.session.bar_ticks(deps.transport.ppq());
    let Some(mut tick) = downbeat_in_window(window, bar_ticks) else {
        return;
    };
    if !world.session.performance_routes.iter().any(|route| {
        route
            .controls
            .iter()
            .any(neume_dsl::ast::PerformanceControl::on_downbeat)
    }) {
        return;
    }
    let mut routes = std::mem::take(&mut world.session.performance_routes);
    let snapshot = deps.world_snapshot.load();
    while tick < window.end_tick {
        let downbeat_frame = neume_engine::scheduler::frame_in_block(
            window.start_tick,
            window.end_tick,
            window.frames,
            tick,
        );
        if downbeat_frame.is_none() {
            break;
        }
        let mut dispatched = false;
        for (binding, route) in routes.iter_mut().enumerate() {
            for index in 0..route.controls.len() {
                let control = &route.controls[index];
                if !control.on_downbeat() {
                    continue;
                }
                let input = &mut route.inputs[index];
                let value = if let Some(cv) = control.cv {
                    world
                        .input_levels
                        .as_ref()
                        .and_then(|levels| levels.latest(cv.channel))
                        .filter(|&(_, revision)| revision != input.capture_revision)
                        .and_then(|(sample, revision)| {
                            input.capture_revision = revision;
                            cv.measure(sample)
                        })
                } else {
                    input.midi
                };
                if let Some(value) = value {
                    dispatch_performance_value(
                        route,
                        binding,
                        index,
                        value,
                        &world.session,
                        &deps.engine,
                        &mut world.launcher,
                        &snapshot,
                        &mut world.plugin_event_scratch,
                        &deps.metrics.diagnostics,
                        world.plugins_generation,
                        &deps.cmd_tx_self,
                        tick,
                        downbeat_frame,
                    );
                    dispatched = true;
                }
            }
        }
        if dispatched {
            world.launcher.flush(&world.session, &deps.engine, tick);
        }
        let Some(next) = tick.checked_add(bar_ticks) else {
            break;
        };
        tick = next;
    }
    world.session.performance_routes = routes;
}

/// Open a dedicated [`MidiSink`] on the master clock's port and
/// build a [`ClockOutScheduler`]. Returns `None` if the MIDI
/// subsystem is unavailable or no port matched.
fn open_master_clock(cfg: &MidiClockSessionConfig, metrics: &Metrics) -> Option<MasterClockState> {
    let port = cfg.port.clone();
    let port_refs: Vec<&str> = vec![port.as_str()];
    match MidiSink::open(&port_refs) {
        Ok(sink) => {
            if sink.open_ports().is_empty() {
                metrics
                    .diagnostics
                    .record_control(RuntimeDiagnostic::EndpointDegraded {
                        endpoint: RuntimeEndpointIdentity::MidiClockOutput {
                            requested_port: port,
                        },
                        stage: RuntimeStartupStage::Resolve,
                        reason: RuntimeDegradationReason::NoMatch,
                        fallback: RuntimeFallback::Disabled,
                    });
                return None;
            }
            let scheduler = ClockOutScheduler::new(port, cfg.send_transport, cfg.offset_ms);
            Some(MasterClockState {
                scheduler,
                sink,
                block_frame: 0,
            })
        }
        Err(_error) => {
            metrics
                .diagnostics
                .record_control(RuntimeDiagnostic::EndpointDegraded {
                    endpoint: RuntimeEndpointIdentity::MidiClockOutput {
                        requested_port: port,
                    },
                    stage: RuntimeStartupStage::Open,
                    reason: RuntimeDegradationReason::OpenFailed,
                    fallback: RuntimeFallback::Disabled,
                });
            None
        }
    }
}

/// Open a midir input on the slave clock's port and spawn a PLL
/// callback that updates the transport in response to incoming
/// 0xF8 / 0xFA / 0xFB / 0xFC / 0xF2 bytes. Returns the snapshot the
/// caller can pass to the UI plus the connection handle that keeps
/// the input alive.
fn open_slave_clock(
    cfg: &MidiClockSessionConfig,
    transport: &Transport,
    cmd_tx: &CommandSender,
    metrics: &Metrics,
) -> (Option<Arc<ClockInSnapshot>>, Option<SlaveClockHandle>) {
    use midir::{Ignore, MidiInput};
    use neume_rt::midi_clock::{
        ClockInPll, DriftAction, MIDI_CLOCK, MIDI_CONTINUE, MIDI_SPP, MIDI_START, MIDI_STOP,
        decode_spp, drift_decision, spp_sixteenths_to_tick,
    };
    use std::time::Instant;

    let port_query = cfg.port.clone();
    let offset_ms = cfg.offset_ms;
    let bandwidth = cfg.pll_bandwidth;

    let mut midi_in = match MidiInput::new("neume-clock-in") {
        Ok(m) => m,
        Err(_error) => {
            metrics
                .diagnostics
                .record_control(RuntimeDiagnostic::EndpointDegraded {
                    endpoint: RuntimeEndpointIdentity::MidiClockInput {
                        requested_port: port_query,
                    },
                    stage: RuntimeStartupStage::Initialize,
                    reason: RuntimeDegradationReason::SubsystemUnavailable,
                    fallback: RuntimeFallback::Disabled,
                });
            return (None, None);
        }
    };
    // We want raw 0xF8 timing bytes - midir filters them out by
    // default via `Ignore::Sysex | Ignore::Time | Ignore::ActiveSense`.
    // Setting `Ignore::None` keeps the full stream.
    midi_in.ignore(Ignore::None);
    let ports = midi_in.ports();
    let matched = ports.iter().find(|p| {
        midi_in
            .port_name(p)
            .is_ok_and(|n| n.to_lowercase().contains(&port_query.to_lowercase()))
    });
    let Some(port) = matched.cloned() else {
        metrics
            .diagnostics
            .record_control(RuntimeDiagnostic::EndpointDegraded {
                endpoint: RuntimeEndpointIdentity::MidiClockInput {
                    requested_port: port_query,
                },
                stage: RuntimeStartupStage::Resolve,
                reason: RuntimeDegradationReason::NoMatch,
                fallback: RuntimeFallback::Disabled,
            });
        return (None, None);
    };

    let snapshot = ClockInSnapshot::new();
    let snapshot_cb = snapshot.clone();
    // The callback owns its own clones of the transport and command
    // channel so it remains `'static` for the duration of the midir
    // connection.
    let transport_for_cb: Transport = transport.clone();
    let cmd_tx_for_cb = cmd_tx.clone();

    // Build the PLL inside the callback so all mutation lives on the
    // midir-owned thread. We compute arrival timestamps using the
    // wall clock translated to audio frames via the transport's
    // sample rate; this avoids any cross-thread shared mutable state.
    let sr = transport.sample_rate().max(1);
    let start_instant = Instant::now();
    let mut pll = ClockInPll::new(sr, transport.bpm(), bandwidth);
    let ppq = transport.ppq();
    let mut last_applied_bpm = transport.bpm();

    let conn_res = midi_in.connect(
        &port,
        "neume-clock-in",
        move |_stamp_us, msg, ()| {
            if msg.is_empty() {
                return;
            }
            let status = msg[0];
            // Translate elapsed wall time to audio frames so the PLL
            // operates in the same units the master uses.
            let elapsed = start_instant.elapsed();
            let elapsed_frames = ((elapsed.as_secs_f64()) * f64::from(sr)) as i64;
            let arrival = elapsed_frames - ((f64::from(offset_ms) / 1000.0) * f64::from(sr)) as i64;
            match status {
                MIDI_CLOCK => {
                    pll.process_clock(arrival);
                    let bpm = pll.estimated_bpm();
                    snapshot_cb.update(pll.locked(), bpm, pll.samples());
                    // Apply drift-snap policy. For sub-5% changes we
                    // just nudge the transport BPM continuously; for
                    // larger excursions we snap (industry standard).
                    if pll.locked() && pll.samples() > 4 {
                        match drift_decision(last_applied_bpm, bpm) {
                            DriftAction::Track => {
                                // Smooth tracking: blend toward the
                                // estimate so we don't write the same
                                // value every byte.
                                let smoothed = last_applied_bpm * 0.9 + bpm * 0.1;
                                last_applied_bpm = smoothed;
                                transport_for_cb.set_bpm(smoothed);
                            }
                            DriftAction::Snap { new_bpm } => {
                                last_applied_bpm = new_bpm;
                                transport_for_cb.set_bpm(new_bpm);
                            }
                        }
                    }
                }
                MIDI_START => {
                    snapshot_cb.note_spp(0);
                    // Rewind + play, with the offset baked in by
                    // pre-discounting wall time. Droppable `try_send`:
                    // these are MIDI-clock transport nudges from the
                    // slave-clock thread. A dropped Start/Continue/Stop
                    // is corrected by the next clock message; blocking
                    // the clock thread on a full channel would stall PLL
                    // tracking, so dropping is the safe choice here.
                    let _ = cmd_tx_for_cb.try_send(Command::Rewind);
                    let _ = cmd_tx_for_cb.try_send(Command::Play);
                }
                MIDI_CONTINUE => {
                    // Droppable transport nudge; see MIDI_START above.
                    let _ = cmd_tx_for_cb.try_send(Command::Play);
                }
                MIDI_STOP => {
                    // Droppable transport nudge; see MIDI_START above.
                    let _ = cmd_tx_for_cb.try_send(Command::Stop);
                }
                MIDI_SPP if msg.len() >= 3 => {
                    let sixteenths = decode_spp(msg[1], msg[2]);
                    let tick = spp_sixteenths_to_tick(sixteenths, ppq);
                    snapshot_cb.note_spp(tick);
                    transport_for_cb.set_tick(tick);
                }
                _ => {}
            }
        },
        (),
    );
    match conn_res {
        Ok(conn) => (
            Some(snapshot),
            Some(SlaveClockHandle {
                _conn: Mutex::new(conn),
            }),
        ),
        Err(_error) => {
            metrics
                .diagnostics
                .record_control(RuntimeDiagnostic::EndpointDegraded {
                    endpoint: RuntimeEndpointIdentity::MidiClockInput {
                        requested_port: port_query,
                    },
                    stage: RuntimeStartupStage::Connect,
                    reason: RuntimeDegradationReason::ConnectFailed,
                    fallback: RuntimeFallback::Disabled,
                });
            (None, None)
        }
    }
}

/// Return `true` when the route's filter matches the message.
fn route_matches(
    msg: &MidiInputMessage,
    source_channel_filter: Option<u8>,
    filter: &neume_dsl::ast::RouteFilter,
) -> bool {
    use neume_dsl::ast::RouteFilter;
    // The source-level channel filter applies first: messages on
    // other channels are dropped before any route considers them.
    if let (Some(ch_one_based), Some(msg_ch)) = (source_channel_filter, msg.channel()) {
        let want = ch_one_based.saturating_sub(1);
        if want != msg_ch {
            return false;
        }
    }
    match filter {
        RouteFilter::Any => matches!(
            msg,
            MidiInputMessage::NoteOn { .. }
                | MidiInputMessage::NoteOff { .. }
                | MidiInputMessage::Cc { .. }
                | MidiInputMessage::PitchBend { .. }
                | MidiInputMessage::ChannelPressure { .. }
                | MidiInputMessage::PolyAftertouch { .. }
                | MidiInputMessage::ProgramChange { .. }
        ),
        RouteFilter::Note { range, channel } => {
            let (key, msg_ch) = match msg {
                MidiInputMessage::NoteOn {
                    key, channel: c, ..
                }
                | MidiInputMessage::NoteOff {
                    key, channel: c, ..
                } => (*key, *c),
                _ => return false,
            };
            if let Some(want) = channel
                && want.saturating_sub(1) != msg_ch
            {
                return false;
            }
            if let Some((lo, hi)) = range
                && (key < *lo || key > *hi)
            {
                return false;
            }
            true
        }
        RouteFilter::Cc { number, channel } => {
            let (cc, msg_ch) = match msg {
                MidiInputMessage::Cc { cc, channel: c, .. } => (*cc, *c),
                _ => return false,
            };
            if cc != *number {
                return false;
            }
            if let Some(want) = channel
                && want.saturating_sub(1) != msg_ch
            {
                return false;
            }
            true
        }
    }
}

/// Drive the master-side clock scheduler for one audio block.
/// Updates the master's `block_frame` to the transport's current
/// frame so timing stays sample-accurate across blocks.
fn pump_master_clock(state: &mut MasterClockState, transport: &Transport, frames: u32) {
    let start = transport.frame() as i64;
    state.block_frame = start;
    let _ =
        neume_rt::pump_master_block(&mut state.scheduler, &state.sink, start, frames, transport);
}

fn make_block_fn(
    world: Arc<AudioWorldCell>,
    deps: AudioDeps,
    mut recovery_cutoff_ack: Option<Sender<()>>,
) -> BlockFn {
    let mut recovery_cutoff_marked = false;
    Box::new(move |out: &mut [f32], window: BlockWindow| {
        if recovery_cutoff_ack.is_some() && !recovery_cutoff_marked {
            // This is the recovery linearization point. Producers reserve
            // order at receipt time, before their queue lock, so even a
            // delayed pre-cutoff insertion remains stale on a later block.
            deps.cmd_tx_self.admission.begin_replacement_callback();
            deps.midi_inputs.begin_replacement_callback();
            recovery_cutoff_marked = true;
        }
        if let Ok(mut guard) = world.try_lock() {
            if let Some(mut tap) = guard.audio_output_tap.take() {
                let mut render = |output: &mut [f32]| audio_tick(&mut guard, &deps, output, window);
                let mut block = LiveAudioBlock {
                    window,
                    output: out,
                    render: &mut render,
                    rendered: false,
                };
                tap(&mut block);
                let _ = block.render();
                guard.audio_output_tap = Some(tap);
            } else {
                audio_tick(&mut guard, &deps, out, window);
            }
            if let Some(ack) = recovery_cutoff_ack.take() {
                let _ = ack.try_send(());
            }
        } else {
            out.fill(0.0);
        }
    })
}

fn schedule_swap_fire_tick(
    policy: SwapPolicy,
    launcher: &Launcher,
    session: &Session,
    ppq: u32,
    now: Ticks,
) -> Ticks {
    match policy {
        SwapPolicy::Cut | SwapPolicy::Crossfade { .. } => now,
        SwapPolicy::Boundary(quantize) => launcher.next_boundary(quantize, session.meter, ppq, now),
    }
}

/// Prepare every ownership replacement for one sparse edit on the control
/// thread.
///
/// A crossfade is two sequential materializations: its finish step is derived
/// from the staged transition session, not independently from the live
/// endpoint. That preserves the exact `transition.compose(finish)` semantics
/// of [`ScheduleDelta::crossfade_steps`].
#[allow(clippy::too_many_arguments)]
fn apply_delta_to_world_observed(
    world: &mut AudioWorld,
    transport: &Transport,
    metrics: &Metrics,
    delta: &ScheduleDelta,
    policy: SwapPolicy,
    timing: Option<LiveRevisionTiming>,
    revision_id: Option<RevisionId>,
    mut record_rejected: impl FnMut(RevisionId, &'static str),
    mut register_pending: impl FnMut(
        RevisionId,
        LiveRevisionTiming,
        RevisionClassification,
        usize,
        PendingRevisionOutcome,
        RevisionCommitEvidence,
    ) -> bool,
    mut cancel_pending: impl FnMut(&RevisionId, String),
) -> Result<Option<Arc<SparseRevisionReceipt>>, ()> {
    if delta.is_identity() {
        if let Some(timing) = timing {
            timing.record_rejected_now();
        }
        if let Some(revision_id) = revision_id {
            record_rejected(revision_id, "identity sparse delta");
        }
        return Err(());
    }
    let now = transport.tick();
    let mut prepared = prepare_schedule_swaps(
        &world.session,
        &world.launcher,
        delta,
        policy,
        transport.ppq(),
        now,
    );
    if let (Some(first), Some(timing)) = (prepared.first_mut(), timing.as_ref()) {
        first.revision_timing = Some(timing.clone());
    }
    if prepared.is_empty() {
        if let Some(timing) = timing {
            timing.record_rejected_now();
        }
        if let Some(revision_id) = revision_id {
            record_rejected(revision_id, "sparse delta changed no live track");
        }
        return Err(());
    }
    if let Some(timing) = timing.as_ref()
        && !timing.record_admitted_now(LiveRevisionClassification::Sparse)
    {
        if let Some(revision_id) = revision_id {
            record_rejected(revision_id, "sparse timing admission failed");
        }
        return Err(());
    }
    let revision_receipt = revision_id
        .as_ref()
        .map(|_| Arc::new(SparseRevisionReceipt::new(prepared.len())));
    let revision_state = revision_id
        .as_ref()
        .map(|_| RevisionCommitEvidence::Sparse {
            steps: prepared
                .iter()
                .map(|swap| SparseCommitStepEvidence {
                    tick: swap.fire_at,
                    tracks: swap
                        .track_swaps
                        .iter()
                        .filter_map(|track_swap| {
                            world.session.tracks.get(track_swap.track).map(|track| {
                                SparseTrackCommitEvidence {
                                    track_name: track.name.clone(),
                                    clip_slots: track_swap.clip_slots.clone(),
                                }
                            })
                        })
                        .collect(),
                })
                .collect(),
        });
    if let Some(receipt) = revision_receipt.as_ref() {
        for swap in &mut prepared {
            swap.revision_receipt = Some(Arc::clone(receipt));
        }
    }
    let queue_depth = world.pending_swaps.len().saturating_add(prepared.len());
    if let (Some(revision_id), Some(receipt), Some(state), Some(timing)) = (
        revision_id.as_ref(),
        revision_receipt.as_ref(),
        revision_state,
        timing.as_ref(),
    ) && !register_pending(
        revision_id.clone(),
        timing.clone(),
        RevisionClassification::Sparse,
        queue_depth,
        PendingRevisionOutcome::Sparse(Arc::clone(receipt)),
        state,
    ) {
        timing.reject_failed_admission();
        return Err(());
    }
    let rejected = enqueue_prepared_schedule_swaps(world, prepared);
    if rejected > 0 {
        metrics
            .schedule_swap_overflow_count
            .fetch_add(rejected, Ordering::Relaxed);
        if let Some(timing) = timing {
            timing.reject_failed_admission();
        }
        if let Some(revision_id) = revision_id {
            cancel_pending(&revision_id, "sparse schedule queue is full".to_owned());
        }
        return Err(());
    }
    Ok(revision_receipt)
}

fn prepare_schedule_swaps(
    session: &Session,
    launcher: &Launcher,
    delta: &ScheduleDelta,
    policy: SwapPolicy,
    ppq: u32,
    now: Ticks,
) -> Vec<PreparedScheduleSwap> {
    let mut staged = session.clone();
    let mut prepared = Vec::with_capacity(2);
    if let SwapPolicy::Crossfade { over } = policy
        && over > 0
    {
        let (transition, finish) = delta.crossfade_steps(over);
        if let Some(step) = prepare_schedule_swap(&mut staged, &transition, now) {
            prepared.push(step);
        }
        if let Some(step) = prepare_schedule_swap(&mut staged, &finish, now.saturating_add(over)) {
            prepared.push(step);
        }
    } else {
        let fire_at = schedule_swap_fire_tick(policy, launcher, &staged, ppq, now);
        if let Some(step) = prepare_schedule_swap(&mut staged, delta, fire_at) {
            prepared.push(step);
        }
    }
    if let Some(first) = prepared.first_mut() {
        first.advances_session_revision = true;
    }
    prepared
}

/// Materialize one delta against `staged`, retaining only changed clip-slot
/// vectors and exact note-off dispatch data.
fn prepare_schedule_swap(
    staged: &mut Session,
    delta: &ScheduleDelta,
    fire_at: Ticks,
) -> Option<PreparedScheduleSwap> {
    if delta.is_identity() {
        return None;
    }
    let changed_tracks = delta.apply_to_session(staged);
    if changed_tracks.is_empty() {
        return None;
    }

    let mut note_keys = std::collections::BTreeSet::new();
    for &track_index in &changed_tracks {
        let track = &staged.tracks[track_index];
        if let Some(voice_delta) = delta.per_voice.get(&track.name) {
            for event in voice_delta.removed.events() {
                note_keys.insert((event.channel(), event.pitch(), track.output));
            }
        }
    }
    let note_offs = note_keys
        .into_iter()
        .map(|(channel, key, destination)| PreparedNoteOff {
            channel,
            key,
            destination,
        })
        .collect();
    let track_swaps = changed_tracks
        .into_iter()
        .map(|track| PreparedTrackSwap {
            track,
            clip_slots: staged.tracks[track].clip_slots.clone(),
        })
        .collect();
    Some(PreparedScheduleSwap {
        fire_at,
        track_swaps,
        note_offs,
        revision_timing: None,
        revision_receipt: None,
        advances_session_revision: false,
    })
}

/// Insert a control-thread-prepared edit into the bounded queue.
///
/// Returns the number of rejected steps. The rejection is atomic for a
/// crossfade: neither step is inserted unless both fit.
fn enqueue_prepared_schedule_swaps(
    world: &mut AudioWorld,
    prepared: Vec<PreparedScheduleSwap>,
) -> usize {
    let count = prepared.len();
    if world.pending_swaps.len().saturating_add(count) > MAX_PENDING_SCHEDULE_SWAPS {
        return count;
    }
    for swap in prepared {
        // Insert after existing swaps at the same tick so crossfade steps and
        // successive edits preserve control-thread order. Capacity was
        // reserved at world construction, so insertion only moves elements.
        let index = world
            .pending_swaps
            .partition_point(|queued| queued.fire_at <= swap.fire_at);
        world.pending_swaps.insert(index, swap);
    }
    // Admission and the precondition bump share the same world lock. A full
    // load prepared before this sparse edit must therefore observe a stale
    // epoch, while a later full-load preparation may intentionally supersede
    // and retire this already-captured pending queue.
    world.state_epoch = world.state_epoch.wrapping_add(1);
    0
}

/// Apply due ownership exchanges without allocating or dropping owning
/// schedule values in the callback.
fn apply_due_schedule_swaps(world: &mut AudioWorld, deps: &AudioDeps, engine: &Engine, now: Ticks) {
    flush_deferred_teardown(world, deps);
    while world
        .pending_swaps
        .first()
        .is_some_and(|swap| swap.fire_at <= now)
    {
        // Applying a swap retires at least one clip-slot vector. If the
        // worker and the preallocated overflow buffer are both saturated,
        // leave the due swap queued rather than dropping its old ownership
        // on this thread.
        if world.deferred_teardown.len() >= MAX_DEFERRED_TEARDOWNS {
            break;
        }
        let mut swap = world.pending_swaps.remove(0);
        for note_off in &swap.note_offs {
            engine.schedule(
                now,
                SchedEvent::NoteOff {
                    channel: note_off.channel,
                    key: note_off.key,
                    velocity: 0,
                    destination: note_off.destination,
                },
            );
        }
        for track_swap in &mut swap.track_swaps {
            let Some(track) = world.session.tracks.get_mut(track_swap.track) else {
                continue;
            };
            let playing_scene = world.launcher.playing_scene(track_swap.track);
            std::mem::swap(&mut track.clip_slots, &mut track_swap.clip_slots);
            if let Some(scene) = playing_scene {
                world.launcher.stop_track(track_swap.track);
                let _ = world
                    .launcher
                    .launch_clip_at(&world.session, track_swap.track, scene, now);
            }
        }
        if let Some(timing) = &swap.revision_timing {
            timing.record_boundary_committed_now();
        }
        if swap.advances_session_revision {
            world.session_revision = world.session_revision.wrapping_add(1);
        }
        if let Some(receipt) = &swap.revision_receipt {
            receipt.publish_step(world.session_revision, now);
        }
        // Capacity was checked above; failure would indicate the teardown
        // channel disconnected and the overflow bound changed underneath us.
        if let Err(item) = try_offload_teardown(world, deps, TeardownItem::ScheduleSwap(swap)) {
            world.deferred_teardown.push(item);
        }
    }
}

/// Move every not-yet-fired prepared swap to the teardown worker before a
/// full session replacement invalidates its track indices.
///
/// Returns `false` only when both bounded retirement destinations are
/// saturated; the caller then requeues the session command for a later block.
fn retire_pending_schedule_swaps(world: &mut AudioWorld, deps: &AudioDeps) -> bool {
    flush_deferred_teardown(world, deps);
    while !world.pending_swaps.is_empty() {
        if world.deferred_teardown.len() >= MAX_DEFERRED_TEARDOWNS {
            return false;
        }
        let swap = world.pending_swaps.remove(0);
        if let Some(receipt) = &swap.revision_receipt {
            receipt.supersede();
        }
        if let Err(item) = try_offload_teardown(world, deps, TeardownItem::ScheduleSwap(swap)) {
            world.deferred_teardown.push(item);
        }
    }
    true
}

/// Ensure one retired owner can be retained if the teardown channel rejects
/// the next non-blocking send.
fn teardown_slot_available(world: &mut AudioWorld, deps: &AudioDeps) -> bool {
    flush_deferred_teardown(world, deps);
    world.deferred_teardown.len() < MAX_DEFERRED_TEARDOWNS
}

fn record_manual_override(command: &Command, provenance: &mut ManualOverrideProvenance) {
    match command {
        Command::SetBpm(_) | Command::SetTempoMap(_) => {
            provenance.set(ManualOverrideField::Tempo, true);
        }
        Command::SetMeter { .. } => provenance.set(ManualOverrideField::Meter, true),
        Command::SetLaunchQuantize(_) => {
            provenance.set(ManualOverrideField::LaunchQuantize, true);
        }
        Command::SetClickEnabled(_) => {
            provenance.set(ManualOverrideField::ClickEnabled, true);
        }
        Command::SetClickVolume(_) => {
            provenance.set(ManualOverrideField::ClickVolume, true);
        }
        Command::SetClickFrequency { .. } => {
            provenance.set(ManualOverrideField::ClickFrequencies, true);
        }
        Command::SetClickAccentOn(_) => {
            provenance.set(ManualOverrideField::ClickAccent, true);
        }
        Command::SetSynthProgram { channel, .. } => {
            let _ = provenance.set_synth_program_channel(*channel, true);
        }
        Command::SetSynthTuning { channel, .. } => {
            let _ = provenance.set_synth_tuning_channel(*channel, true);
        }
        _ => {}
    }
}

/// One audio-block step. Drains the command channel, services
/// modulations and cue triggers, dispatches events to the synth, and
/// renders the mix-down. Called from the cpal callback with `world`
/// already locked.
///
/// The `window` is the authoritative block tick range: the driver
/// advanced the transport before this call, so `window.start_tick` /
/// `window.end_tick` already reflect the count-in freeze and any
/// tempo-map ramp. This function never re-derives the range from the
/// transport.
#[allow(clippy::too_many_lines)]
fn audio_tick(world: &mut AudioWorld, deps: &AudioDeps, out: &mut [f32], window: BlockWindow) {
    let frames = window.frames;
    let transport_for_audio = &deps.transport;
    let engine_for_audio = &deps.engine;
    let metrics_for_audio = &deps.metrics;
    let cmd_rx = &deps.cmd_rx;
    let rec_tx = &deps.rec_tx;
    let external_midi_open = deps.external_midi_open;

    let stereo_len = (frames as usize).saturating_mul(2);
    let bridge_len = world.input_clock_bridge.as_ref().map_or(0, |bridge| {
        (frames as usize).saturating_mul(usize::from(bridge.consumer.channels()))
    });
    if stereo_len > world.out_buf.len()
        || stereo_len > world.plugin_silent_input.len()
        || stereo_len > world.send_effect_scratch.len()
        || world
            .input_clock_bridge
            .as_ref()
            .is_some_and(|bridge| bridge_len > bridge.scratch.len())
    {
        out.fill(0.0);
        return;
    }

    // Begin every callback with empty preallocated plugin event queues. Direct
    // parameter commands drained below then join scheduled events and mappings
    // in this block's ordinary PluginEvent pipeline.
    for events in &mut world.plugin_event_scratch {
        events.clear();
    }

    // Cross independent input clocks at the output callback boundary. This
    // runs even while disarmed so fill control stays stable and every recorded
    // sample belongs to the authoritative output frame domain.
    if let Some(bridge) = world.input_clock_bridge.as_mut() {
        let input_block = &mut bridge.scratch[..bridge_len];
        let _ = bridge.consumer.render_interleaved(input_block);
        if world.active_recording.is_some()
            && let Some(recorder) = world.audio_recorder.as_mut()
        {
            let _ = recorder.push_interleaved(input_block);
        }
    }

    // Drain control-thread commands. The recorder + active track id
    // are threaded through `apply_command` so the ToggleArm branch
    // can start / stop recording in lock step with the flag flip.
    let track_count_before = world.session.tracks.len();
    let group_count_before = world.session.groups.len();
    // Set when a command mutates the read-mostly plugin state so the
    // end-of-block publish refreshes the lock-free [`WorldSnapshot`].
    let mut plugin_state_changed = false;
    // Set when a command mutates any track's insert-effect chain so the
    // end-of-block rebuild reinstantiates the affected `EffectChain`s.
    let mut effects_changed = false;
    let mut group_topology_changed = false;
    let mut group_controls_changed = false;
    let mut full_session_committed = false;
    let mut deferred_session_load = world.deferred_session_load.take();
    loop {
        let queued = if let Some(deferred) = deferred_session_load.take() {
            SequencedCommand {
                sequence: deferred.sequence,
                command: Command::CommitSessionLoad(deferred.load),
            }
        } else {
            let Ok(queued) = cmd_rx.try_recv() else {
                break;
            };
            queued
        };
        let SequencedCommand {
            sequence: command_sequence,
            command: cmd,
        } = queued;
        if deps
            .cmd_tx_self
            .admission
            .is_at_or_before_cutoff(command_sequence)
        {
            if let Command::CommitSessionLoad(load) = cmd
                && let Err(item) =
                    try_offload_teardown(world, deps, TeardownItem::SessionLoad(load))
            {
                let TeardownItem::SessionLoad(load) = item else {
                    unreachable!("session-load teardown returned a different item")
                };
                world.deferred_session_load = Some(DeferredSessionLoad {
                    sequence: command_sequence,
                    load,
                });
                break;
            }
            deps.cmd_tx_self.admission.note_discarded_before_cutoff();
            continue;
        }
        if !matches!(&cmd, Command::CommitSessionLoad(_)) {
            record_manual_override(&cmd, &mut world.manual_override_provenance);
            world.state_epoch = world.state_epoch.wrapping_add(1);
            if let Command::SetSynthTuning { channel, tuning } = &cmd {
                world.synth_tuning_ids[(*channel).min(15) as usize] =
                    tuning.as_ref().map(|_| "manual".to_owned());
            }
        }
        // Keep the active external authority coherent with transport
        // controls before the command is consumed by the normal handler.
        match &cmd {
            Command::Play => deps.pulse.start_active(),
            Command::Stop
            | Command::Rewind
            | Command::SeekToBar { .. }
            | Command::SeekToTick { .. } => deps.pulse.stop_active(),
            Command::SetBpm(bpm) => deps.pulse.set_active_bpm(*bpm),
            Command::SetMeter {
                beats_per_bar,
                beat_unit,
            } => deps
                .pulse
                .set_quantum(f64::from(*beats_per_bar) * 4.0 / f64::from((*beat_unit).max(1))),
            _ => {}
        }
        match &cmd {
            Command::AddEffect { .. }
            | Command::RemoveEffect { .. }
            | Command::SetEffectEnabled { .. }
            | Command::ClearEffects { .. } => effects_changed = true,
            Command::AddGroup { .. } => group_topology_changed = true,
            Command::RemoveGroup { index } => {
                group_topology_changed |= *index < world.session.groups.len();
            }
            Command::SetGroupVolume { .. }
            | Command::SetGroupPan { .. }
            | Command::ToggleGroupMute { .. }
            | Command::ToggleGroupSolo { .. } => group_controls_changed = true,
            _ => {}
        }
        // Plugin-host mutations need a mutable borrow into
        // `world.plugins`, which would clash with `apply_command`'s
        // mutable borrow of `world.synth_opt` / `world.session`.
        // Route the plugin variants directly here so each command
        // holds exactly one mutable borrow at a time.
        match cmd {
            Command::SetClockAuthority(authority) => deps.pulse.set_authority(authority),
            Command::SetClockQuantum(quantum) => deps.pulse.set_quantum(quantum),
            Command::SetPluginParam {
                track_idx,
                param_id,
                value,
            } => {
                if let Some(events) = world.plugin_event_scratch.get_mut(track_idx) {
                    if events.len() < events.capacity() {
                        events.push(PluginEvent::ParamValue {
                            id: param_id,
                            value,
                            frame: 0,
                        });
                    } else {
                        deps.metrics.diagnostics.record_plugin_callback(
                            RuntimePluginFailure::ParameterQueueFull,
                            track_idx,
                            world.plugins_generation,
                            Some(param_id),
                        );
                    }
                }
                plugin_state_changed = true;
            }
            Command::SetPluginParamMapping { .. } | Command::RemovePluginParamMapping { .. } => {
                apply_plugin_command(cmd, &mut world.plugins);
                plugin_state_changed = true;
            }
            Command::Stop
            | Command::Rewind
            | Command::SeekToBar { .. }
            | Command::SeekToTick { .. } => {
                // Run the synth-side handler as usual (halts the
                // transport, sends NoteOff to every held built-in
                // synth voice so envelopes enter their release
                // phase). Then arm `pending_plugin_silence` so the
                // *next* render block injects CC#123 (All Notes Off)
                // into each plugin's event queue inline with normal
                // process(). This is the Elektron-style "soft stop":
                // active notes release per their envelope, delay /
                // reverb tails continue to decay as the audio thread
                // keeps processing post-stop blocks; only new
                // triggers are gated. A hard kill (Octatrack's
                // double-press Stop) would zero plugin output
                // immediately and is not what we want here.
                let was_rewind = matches!(cmd, Command::Rewind);
                apply_command_with_recording(
                    cmd,
                    transport_for_audio,
                    engine_for_audio,
                    &mut world.launcher,
                    &mut world.session,
                    world.synth_opt.as_mut(),
                    metrics_for_audio,
                    world.audio_recorder.as_mut(),
                    world.hardware_input_map.as_ref(),
                    &mut world.active_recording,
                    &mut world.take_counter,
                    rec_tx,
                );
                world.pending_plugin_silence = true;
                let _ = was_rewind;
            }
            Command::MidiPanic => {
                // Cut every sounding note while the transport keeps
                // rolling: send an all-notes-off to the built-in synth
                // and arm the soft plugin silence so the next render
                // block injects CC#123 into each plugin's event queue.
                // The transport is deliberately left untouched.
                if let Some(synth) = world.synth_opt.as_mut() {
                    synth.all_notes_off();
                }
                world.pending_plugin_silence = true;
            }
            Command::CommitSessionLoad(mut load) => {
                if !teardown_slot_available(world, deps)
                    || world
                        .deferred_teardown
                        .len()
                        .saturating_add(world.pending_swaps.len())
                        .saturating_add(1)
                        > MAX_DEFERRED_TEARDOWNS
                {
                    world.deferred_session_load = Some(DeferredSessionLoad {
                        sequence: command_sequence,
                        load,
                    });
                    break;
                }

                let stale = world.session_revision != load.preconditions.session_revision
                    || world.state_epoch != load.preconditions.state_epoch
                    || world.plugins_generation != load.preconditions.plugin_generation
                    || world.plugin_gui_epoch != load.preconditions.plugin_gui_epoch
                    || world.launcher.state_revision() != load.preconditions.launcher_revision
                    || world.active_recording != load.preconditions.active_recording;
                if stale {
                    load.receipt
                        .status
                        .store(SessionLoadStatus::Stale as u8, Ordering::Release);
                    if let Some(timing) = &load.revision_timing {
                        timing.record_rejected_now();
                    }
                    if let Err(item) =
                        try_offload_teardown(world, deps, TeardownItem::SessionLoad(load))
                    {
                        world.deferred_teardown.push(item);
                    }
                    continue;
                }

                if !retire_pending_schedule_swaps(world, deps) {
                    world.deferred_session_load = Some(DeferredSessionLoad {
                        sequence: command_sequence,
                        load,
                    });
                    break;
                }
                if engine_for_audio.cut_schedule_generation().is_none() {
                    load.receipt.status.store(
                        SessionLoadStatus::ScheduleGenerationExhausted as u8,
                        Ordering::Release,
                    );
                    if let Some(timing) = &load.revision_timing {
                        timing.record_rejected_now();
                    }
                    if let Err(item) =
                        try_offload_teardown(world, deps, TeardownItem::SessionLoad(load))
                    {
                        world.deferred_teardown.push(item);
                    }
                    continue;
                }

                if let Some(synth) = world.synth_opt.as_mut() {
                    synth.all_notes_off();
                }
                engine_for_audio.flush_external_notes_off();

                load.launcher
                    .apply_state_transfer(&mut load.launcher_transfer);
                world
                    .mixdown
                    .apply_state_transfer(&mut load.mixdown, &mut load.mixdown_transfer);
                load.parameter_mapping_transfer
                    .apply(&mut world.plugins, &mut load.plugins);
                for reuse in &load.plugin_reuse {
                    std::mem::swap(
                        &mut world.plugins.instruments[reuse.source_track],
                        &mut load.plugins.instruments[reuse.candidate_track],
                    );
                }
                deps.transport.swap_prepared_tempo_map(&mut load.tempo);

                std::mem::swap(&mut world.session, load.session.as_mut());
                std::mem::swap(&mut world.plugins, load.plugins.as_mut());
                std::mem::swap(&mut world.synth_opt, load.synth.as_mut());
                std::mem::swap(&mut world.launcher, load.launcher.as_mut());
                std::mem::swap(&mut world.mixdown, load.mixdown.as_mut());
                std::mem::swap(
                    &mut world.hardware_output_map,
                    &mut load.hardware_output_map,
                );
                std::mem::swap(&mut world.hardware_input_map, &mut load.hardware_input_map);
                std::mem::swap(&mut world.out_buf, &mut load.scratch.out_buf);
                std::mem::swap(
                    &mut world.plugin_track_bufs,
                    &mut load.scratch.plugin_track_bufs,
                );
                std::mem::swap(
                    &mut world.plugin_event_scratch,
                    &mut load.scratch.plugin_event_scratch,
                );
                std::mem::swap(
                    &mut world.plugin_silent_input,
                    &mut load.scratch.plugin_silent_input,
                );
                std::mem::swap(
                    &mut world.send_effect_scratch,
                    &mut load.scratch.send_effect_scratch,
                );
                std::mem::swap(&mut world.plugin_gui_windows, &mut load.plugin_gui_windows);
                world.pending_plugin_gui_windows.clear();
                world.active_recording = load.active_recording;
                std::mem::swap(&mut world.authored, &mut load.authored);
                world.manual_override_provenance = load.manual_provenance;
                std::mem::swap(&mut world.synth_tuning_ids, &mut load.synth_tuning_ids);
                world.mixdown_sample_rate = world.mixdown.project_state().sample_rate;
                world.pending_plugin_silence = true;
                world.plugins_generation = world.plugins_generation.wrapping_add(1);
                world.plugin_gui_epoch = world.plugin_gui_epoch.wrapping_add(1);
                world.state_epoch = world.state_epoch.wrapping_add(1);
                world.session_revision = world.session_revision.wrapping_add(1);

                metrics_for_audio
                    .track_count
                    .store(world.session.tracks.len(), Ordering::Relaxed);
                deps.transport.set_meter(load.meter.0, load.meter.1);
                deps.transport
                    .set_cycle_ticks(world.session.bar_ticks(deps.transport.ppq()));
                deps.pulse
                    .set_quantum(f64::from(load.meter.0) * 4.0 / f64::from(load.meter.1.max(1)));
                world.session.launch_quantize = load.launch_quantize;
                engine_for_audio.set_click_enabled(load.click.enabled);
                engine_for_audio.set_click_volume_db(load.click.volume_db);
                engine_for_audio.set_click_frequencies(load.click.regular_hz, load.click.accent_hz);
                engine_for_audio.set_click_accent_on(load.click.accent_beat);

                let next_snapshot = load
                    .world_snapshot
                    .take()
                    .expect("prepared load owns candidate world snapshot");
                load.retired_world_snapshot = Some(deps.world_snapshot.swap(next_snapshot));

                load.receipt
                    .committed_revision
                    .store(world.session_revision, Ordering::Release);
                load.receipt
                    .committed_tick
                    .store(window.start_tick, Ordering::Relaxed);
                if let Some(timing) = &load.revision_timing {
                    timing.record_boundary_committed_now();
                }
                load.receipt
                    .status
                    .store(SessionLoadStatus::Committed as u8, Ordering::Release);
                if let Err(item) =
                    try_offload_teardown(world, deps, TeardownItem::SessionLoad(load))
                {
                    world.deferred_teardown.push(item);
                }
                full_session_committed = true;
                break;
            }
            other => apply_command_with_recording(
                other,
                transport_for_audio,
                engine_for_audio,
                &mut world.launcher,
                &mut world.session,
                world.synth_opt.as_mut(),
                metrics_for_audio,
                world.audio_recorder.as_mut(),
                world.hardware_input_map.as_ref(),
                &mut world.active_recording,
                &mut world.take_counter,
                rec_tx,
            ),
        }
    }
    if !full_session_committed {
        if world.session.tracks.len() != track_count_before
            || world.session.groups.len() != group_count_before
            || group_topology_changed
            || effects_changed
        {
            world.mixdown.rebuild(&world.session);
        } else if group_controls_changed {
            world.mixdown.refresh_group_controls(&world.session);
        }
    }

    apply_due_schedule_swaps(world, deps, engine_for_audio, window.start_tick);

    // Drain every open MIDI input ring and dispatch matched routes.
    // We hold the lock only long enough to copy out the per-input
    // event vecs; route evaluation runs without it so other control
    // threads can read activity counters concurrently.
    let drained_inputs: Vec<(String, Option<u8>, MidiInputDrain)> = {
        let bundles = match deps.midi_inputs.bundles.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        let mut out = Vec::with_capacity(bundles.len());
        for bundle in bundles.iter() {
            let drain = match bundle.input.as_ref() {
                Some(input) => {
                    let drain = input.pump_after_replacement_cutoff();
                    deps.midi_inputs
                        .note_discarded_before_cutoff(drain.discarded_before_cutoff);
                    drain
                }
                None => MidiInputDrain::default(),
            };
            if !drain.is_empty() {
                bundle
                    .activity
                    .fetch_add(drain.len() as u64, Ordering::Relaxed);
            }
            out.push((bundle.name.clone(), bundle.channel_filter, drain));
        }
        out
    };
    if drained_inputs.iter().any(|(_, _, ev)| !ev.is_empty()) {
        let plugin_snapshot = deps.world_snapshot.load();
        let plugin_generation = world.plugins_generation;
        // Move the route vector so dispatch can update each controller's state
        // while sharing the session with the scene launcher.
        let mut routes = std::mem::take(&mut world.session.routes);
        let mut performance_routes = std::mem::take(&mut world.session.performance_routes);
        for (source_name, channel_filter, drain) in drained_inputs {
            for ev in drain.into_events() {
                for (route_index, route) in routes
                    .iter_mut()
                    .chain(&mut world.extra_routes)
                    .enumerate()
                    .filter(|(_, route)| route.source == source_name)
                {
                    if route_matches(&ev.message, channel_filter, &route.filter)
                        && !dispatch_scene_bank(
                            route,
                            route_index,
                            &ev.message,
                            &world.session,
                            &mut world.launcher,
                            window.start_tick,
                        )
                    {
                        dispatch_routed_event(
                            route
                                .cc_map
                                .as_deref()
                                .map(|table| (table, &mut route.cc_state)),
                            &ev.message,
                            &route.target,
                            &world.session,
                            engine_for_audio,
                            &mut world.launcher,
                            &plugin_snapshot,
                            &mut world.plugin_event_scratch,
                            &deps.metrics.diagnostics,
                            plugin_generation,
                            &deps.cmd_tx_self,
                            0,
                        );
                    }
                }
                for (binding, route) in performance_routes
                    .iter_mut()
                    .enumerate()
                    .filter(|(_, route)| route.source == source_name && !route.uses_cv())
                {
                    dispatch_performance_route(
                        route,
                        binding,
                        &ev.message,
                        channel_filter,
                        &world.session,
                        engine_for_audio,
                        &mut world.launcher,
                        &plugin_snapshot,
                        &mut world.plugin_event_scratch,
                        &deps.metrics.diagnostics,
                        plugin_generation,
                        &deps.cmd_tx_self,
                        window.start_tick,
                    );
                }
            }
        }
        world.session.routes = routes;
        world.session.performance_routes = performance_routes;
    }

    // Per-block: drain the input ring into the active recorder.
    if world.active_recording.is_some()
        && let Some(rec) = world.audio_recorder.as_mut()
    {
        let _ = rec.pump();
    }

    // Master-side MIDI clock: pump once per block so 0xF8 cadence
    // tracks the transport sample-accurately, and Start/Stop/
    // Continue/SPP go out at the same block as the local transport
    // edge. Runs whether or not the transport is playing so STOP
    // emission isn't lost when the user halts mid-block.
    if let Some(state) = world.clock_out.as_mut() {
        pump_master_clock(state, transport_for_audio, frames);
    }

    // The driver already advanced the transport and handed us the
    // authoritative block window, so `start`/`end` come straight from
    // it (single source of truth, including the count-in freeze and
    // tempo-map ramps). `playing` still reflects the transport's run
    // state, which the count-in does not change.
    let start = window.start_tick;
    let end = window.end_tick;
    let playing = transport_for_audio.is_playing();

    // Per-section click override: when an arrangement section spans
    // the current tick, its `click` field replaces the session
    // default. Outside any section, the session default applies.
    if playing {
        let bar_ticks = world.session.bar_ticks(transport_for_audio.ppq());
        let section_click = world.session.arrangement.iter().find_map(|sect| {
            let s_tick = Ticks::from(sect.start_bar) * bar_ticks;
            let e_tick = Ticks::from(sect.end_bar) * bar_ticks;
            if start >= s_tick && start < e_tick {
                sect.click
            } else {
                None
            }
        });
        let effective = section_click.unwrap_or(world.session.click_default_enabled);
        engine_for_audio.set_click_enabled(effective);
    }

    if playing {
        world
            .launcher
            .flush(&world.session, engine_for_audio, start);
        dispatch_downbeat_macros(world, deps, window);
    }

    // Apply the audio-clip playback edits the launcher produced this
    // block: activations from `flush`, stops / evictions from the
    // command drain above. Building a `ClipSource` clones the take's
    // PCM into a shared buffer; clip launches are infrequent, so this
    // never touches the hot per-sample path.
    for ev in world.launcher.take_audio_events() {
        match ev {
            crate::launcher::AudioClipEvent::Activate { track, scene, .. } => {
                let voice = world.session.tracks.get(track).and_then(|t| {
                    match t.clip_slots.get(scene).and_then(Option::as_ref) {
                        Some(crate::clip::Clip::Audio {
                            samples,
                            channels,
                            sample_rate,
                            looping,
                            ..
                        }) if !samples.is_empty() => {
                            ClipSource::new(samples.clone(), *channels, *sample_rate)
                                .ok()
                                .map(|src| (src, *looping))
                        }
                        _ => None,
                    }
                });
                if let Some((src, looping)) = voice {
                    world
                        .mixdown
                        .activate_audio_clip_cell(track, scene, src, looping);
                }
            }
            crate::launcher::AudioClipEvent::Stop { track } => {
                world.mixdown.stop_audio_clip(track);
            }
            crate::launcher::AudioClipEvent::StopAll => {
                world.mixdown.clear_all_audio_clips();
            }
        }
    }

    // Sample every `mod name = lfo ...` declaration once per block
    // and emit a SchedEvent::Cc on its configured CC.
    if playing && !world.session.modulations.is_empty() {
        let sr = transport_for_audio.sample_rate();
        if sr > 0 {
            let sr_f = f64::from(sr);
            let now_seconds = transport_for_audio.frame() as f64 / sr_f;
            for plan in world.session.modulations.values() {
                let cc_val = plan.sample_cc(now_seconds);
                engine_for_audio.schedule(
                    start,
                    SchedEvent::Cc {
                        channel: plan.channel,
                        cc: plan.cc,
                        value: cc_val,
                        destination: neume_engine::Destination::from_static("synth:default"),
                    },
                );
            }
        }
    }

    // Auto-fire cue triggers.
    if playing {
        let mut solver_cue_fires = Vec::<(String, Ticks)>::new();
        for (name, trigger_pat) in &world.session.cue_triggers {
            let response = world.session.cues.get(name);
            if response.is_none() && !world.session.solver_cues.contains_key(name) {
                continue;
            }
            let period = trigger_pat.duration_ticks().max(Ticks::from(1u32));
            let mut t = start;
            while t < end {
                let phase = ((t % period) + period) % period;
                let block_end = (t + (period - phase)).min(end);
                let window = block_end - t;
                for ev in trigger_pat.events() {
                    let ev_tick = Ticks::from(ev.start_tick());
                    if ev_tick >= phase && ev_tick < (phase + window) {
                        let offset = ev_tick - phase;
                        let fired_at = t + offset;
                        if let Some(response) = response {
                            engine_for_audio.schedule_pattern(response, fired_at, "synth:default");
                        }
                        if world.session.solver_cues.contains_key(name) {
                            solver_cue_fires.push((name.clone(), fired_at));
                        }
                    }
                }
                t = block_end;
            }
        }
        for (name, fired_at) in solver_cue_fires {
            let commands = world
                .session
                .solver_cues
                .get(&name)
                .cloned()
                .unwrap_or_default();
            for command in commands {
                for edit in command.edits() {
                    let _ = world.launcher.edit_anytime_solver(
                        &world.session,
                        command.voice(),
                        fired_at,
                        edit,
                    );
                }
            }
        }
    }

    // Pull the current certified anytime incumbents through their
    // session-owned StreamSources before dispatching this block. The
    // resulting note pairs enter the same bounded engine feed as clips,
    // preserving destination routing and NoteOff scheduling.
    if playing && !world.session.anytime_solvers.is_empty() {
        world.session.advance_anytime_solvers(engine_for_audio, end);
    }

    // Temporarily take the caller-owned dispatch buffer so the rest of
    // this function can freely borrow `world`. It is restored before
    // returning and retains its allocation across callbacks.
    let mut batch = std::mem::take(&mut world.dispatch_scratch);
    batch.clear();
    if playing {
        engine_for_audio.pump_block_window_into(start, end, frames, &mut batch);
    }

    // Live improv-kernel dispatch. Each kernel fires on every beat
    // boundary that falls inside `[start, end)`; the resulting events
    // are merged into the dispatched batch with `frame_offset = 0` so
    // they ride the current block. Each kernel routes to the first
    // bound voice's track destination; kernels with no bound voice or
    // no matching track fall back to `synth:default`.
    if playing && !world.session.kernels.is_empty() {
        let mut kernel_buf = std::mem::take(&mut world.kernel_event_scratch);
        kernel_buf.clear();
        for kernel in &mut world.session.kernels {
            let dest = kernel
                .voices
                .first()
                .and_then(|vname| {
                    world
                        .session
                        .tracks
                        .iter()
                        .find(|t| &t.name == vname)
                        .map(|t| t.output)
                })
                .unwrap_or_else(|| neume_engine::Destination::from_static("synth:default"));
            kernel.step(start, end, dest);
            kernel.drain_into(&mut kernel_buf);
        }
        for ev in kernel_buf.drain(..) {
            // Preserve the scheduler's bounded-buffer contract when
            // improv kernels share the same callback-local storage.
            if batch.len() < batch.capacity() {
                batch.push(neume_engine::scheduler::DispatchedEvent {
                    frame_offset: 0,
                    tick: start,
                    event: ev,
                });
            }
        }
        world.kernel_event_scratch = kernel_buf;
    }

    let sr_now = transport_for_audio.sample_rate();

    // Render audio.
    for s in world.out_buf.iter_mut().take(stereo_len) {
        *s = 0.0;
    }

    // Drive plugin-instrument tracks. Build a per-track event list,
    // inject parameter-mapping points, call `process`, and stash each
    // track's stereo output into `plugin_track_bufs[idx]`; the mixer
    // routes those buffers through the per-track fader / pan / sends.
    let plugin_active = world.plugins.instruments.iter().any(Option::is_some);
    let plugins_now_seconds = if sr_now > 0 {
        transport_for_audio.frame() as f64 / f64::from(sr_now)
    } else {
        0.0
    };
    if plugin_active {
        let track_count = world.session.tracks.len();
        debug_assert_eq!(world.plugin_track_bufs.len(), track_count);
        debug_assert_eq!(world.plugin_event_scratch.len(), track_count);
        for buf in &mut world.plugin_track_bufs[..track_count] {
            debug_assert!(buf.len() >= stereo_len);
            for s in &mut buf[..stereo_len] {
                *s = 0.0;
            }
        }
        for s in &mut world.plugin_silent_input[..stereo_len] {
            *s = 0.0;
        }

        // Inject soft all-notes-off if Command::Stop / Command::Rewind
        // armed it on the previous command-drain pass. One CC#123 per
        // MIDI channel into each live plugin's event scratch; the
        // plugin processes them inline with this block's render so
        // held voices enter their release phase. Tails (delay,
        // reverb, plugin-internal smoothing) continue to decay across
        // subsequent stopped blocks because the audio thread keeps
        // calling `host.process` regardless of transport state.
        if world.pending_plugin_silence {
            for (idx, slot) in world.plugins.instruments.iter().enumerate() {
                if slot.is_none() {
                    continue;
                }
                let scratch = &mut world.plugin_event_scratch[idx];
                for channel in 0..16u8 {
                    scratch.push(PluginEvent::Cc {
                        channel,
                        cc: 123,
                        value: 0,
                        frame: 0,
                    });
                }
            }
            world.pending_plugin_silence = false;
        }

        // Route each MIDI-ish dispatched event whose destination
        // resolves to a track with an installed plugin host into that
        // track's event scratch. The routing is data-driven (does the
        // track have a host installed?) rather than string-prefix-
        // driven, so VST3, CLAP, and built-in synth tracks all dispatch
        // through the same path.
        for ev in &batch {
            let Some((dest, _sched_channel)) = sched_event_destination(&ev.event) else {
                continue;
            };
            let Some(track_idx) = find_track_for_output(&world.session, dest) else {
                continue;
            };
            if world
                .plugins
                .instruments
                .get(track_idx)
                .and_then(Option::as_ref)
                .is_none()
            {
                continue;
            }
            // ROBUST CHANNEL ROUTING: events arriving at a plugin
            // host MUST carry the track's declared `midi_channel`
            // (the value set by `bus X @ ch=N` in the DSL), NOT
            // whatever channel the SchedEvent happened to be built
            // with. The host's internal synth has been pre-loaded
            // with its preset on `track.midi_channel`; events on
            // any other channel would either silence (no preset on
            // that channel) or dispatch to the wrong preset (the
            // `default` saw-based patch is on channel 0).
            let track_channel = world.session.tracks.get(track_idx).map(|t| t.midi_channel);
            if let Some(pe) =
                sched_event_to_plugin_event_on_channel(&ev.event, ev.frame_offset, track_channel)
            {
                world.plugin_event_scratch[track_idx].push(pe);
            }
        }

        // Evaluate parameter mappings at this block's start tick and
        // emit a `ParamValue` event for each into its track's queue.
        // One sample-per-block is sufficient for parameter smoothing
        // since CLAP / VST3 hosts interpolate downstream.
        for mapping in &world.plugins.param_mappings {
            let value = mapping.evaluator.sample(plugins_now_seconds, mapping.range);
            world.plugin_event_scratch[mapping.track_idx].push(PluginEvent::ParamValue {
                id: mapping.param_id,
                value,
                frame: 0,
            });
        }

        // Evaluate drum-modifier mappings the same way. These write
        // directly into Track::drum_modifiers, which the synth's
        // drum-trigger path reads at note-on time.
        for mapping in &world.plugins.drum_mod_mappings {
            let value = mapping.evaluator.sample(plugins_now_seconds, mapping.range);
            if let Some(track) = world.session.tracks.get_mut(mapping.track_idx) {
                use crate::param_runtime::DrumModField;
                match mapping.field {
                    DrumModField::Tune => track.drum_modifiers.tune_semis = value,
                    DrumModField::Brightness => track.drum_modifiers.brightness = value,
                    DrumModField::Resonance => track.drum_modifiers.resonance = value,
                    DrumModField::DecayScale => track.drum_modifiers.decay_scale = value,
                    DrumModField::ClickLevel => track.drum_modifiers.click_level = value,
                    DrumModField::NoiseLevel => track.drum_modifiers.noise_level = value,
                    DrumModField::DriveScale => track.drum_modifiers.drive_scale = value,
                    DrumModField::GainScale => track.drum_modifiers.gain_scale = value,
                    DrumModField::PanOffset => track.drum_modifiers.pan_offset = value,
                }
            }
        }

        // Drive each live plugin host. Send-return tracks (kind ==
        // Send) are skipped here: their host is invoked inside the
        // mixdown's send-return loop where the actual summed bus
        // audio is the input, not the empty silent buffer. They
        // still receive their per-block ParamValue events through
        // the standard plugin pipeline because those events were
        // queued in plugin_event_scratch above and we hand the
        // hosts (with their event queues) to mixdown.
        for idx in 0..track_count {
            if world.plugins.instruments[idx].is_none() {
                continue;
            }
            if matches!(
                world.session.tracks.get(idx).map(|t| t.kind),
                Some(crate::track::TrackKind::Send),
            ) {
                continue;
            }
            // Sort events by frame offset so the host receives a
            // monotonic non-decreasing event stream (CLAP / VST3 both
            // require this).
            world.plugin_event_scratch[idx].sort_by_key(plugin_event_frame);
            let events_len = world.plugin_event_scratch[idx].len();
            let host = world.plugins.instruments[idx]
                .as_mut()
                .expect("checked above");
            let track = &world.session.tracks[idx];
            if track.midi_channel == neume_synth::DRUM_CHANNEL {
                host.set_drum_modifiers(track.drum_modifiers);
            }
            let parameter_id = world.plugin_event_scratch[idx].iter().find_map(|event| {
                if let PluginEvent::ParamValue { id, .. } = event {
                    Some(*id)
                } else {
                    None
                }
            });
            let res = host.process(
                &world.plugin_silent_input[..stereo_len],
                &mut world.plugin_track_bufs[idx][..stereo_len],
                &world.plugin_event_scratch[idx][..events_len],
            );
            if res.is_err() {
                deps.metrics.diagnostics.record_plugin_callback(
                    RuntimePluginFailure::Process,
                    idx,
                    world.plugins_generation,
                    None,
                );
                if let Some(parameter_id) = parameter_id {
                    deps.metrics.diagnostics.record_plugin_callback(
                        RuntimePluginFailure::ParameterDelivery,
                        idx,
                        world.plugins_generation,
                        Some(parameter_id),
                    );
                }
                for s in &mut world.plugin_track_bufs[idx][..stereo_len] {
                    *s = 0.0;
                }
            }
        }
    }

    if let Some(synth) = world.synth_opt.as_mut() {
        for ev in &batch {
            if !event_goes_to_synth(&ev.event, external_midi_open) {
                continue;
            }
            // Skip the central synth path when the event's destination
            // is a track with a dedicated plugin host (VST3, CLAP, or
            // built-in synth via BuiltinSynthHost): the host already
            // received the event in the routing pass above. Without
            // this skip, both the host and the central synth would
            // double-trigger the note.
            if let Some(dest) = sched_event_destination(&ev.event).map(|p| p.0)
                && let Some(idx) = find_track_for_output(&world.session, dest)
                && world
                    .plugins
                    .instruments
                    .get(idx)
                    .and_then(Option::as_ref)
                    .is_some()
            {
                continue;
            }
            dispatch_synth_event_with_kit(synth, ev, |destination, key| {
                let track = find_track_for_output(&world.session, destination)
                    .and_then(|index| world.session.tracks.get(index));
                let kind = track
                    .and_then(|track| track.drum_kit.get(&key).copied())
                    .unwrap_or_else(|| neume_synth::gm_map(key));
                let modifiers = track.map_or(neume_synth::DrumModifiers::IDENTITY, |track| {
                    track.drum_modifiers
                });
                (kind, modifiers)
            });
        }
        let track_count = world.session.tracks.len();
        let plugin_outputs: Vec<Option<&[f32]>> = (0..track_count)
            .map(|idx| {
                let is_send = matches!(
                    world.session.tracks.get(idx).map(|t| t.kind),
                    Some(crate::track::TrackKind::Send),
                );
                if !is_send
                    && world
                        .plugins
                        .instruments
                        .get(idx)
                        .is_some_and(Option::is_some)
                {
                    world
                        .plugin_track_bufs
                        .get(idx)
                        .map(|b| &b[..stereo_len.min(b.len())])
                } else {
                    None
                }
            })
            .collect();
        let send_kinds: Vec<bool> = (0..track_count)
            .map(|idx| {
                matches!(
                    world.session.tracks.get(idx).map(|t| t.kind),
                    Some(crate::track::TrackKind::Send),
                )
            })
            .collect();
        // Send-return plugins consume the same ordered PluginEvent pipeline as
        // ordinary instrument plugins. Parameter changes therefore stay on the
        // callback-safe process path and never call PluginHost::set_param.
        for idx in 0..track_count {
            if !send_kinds.get(idx).copied().unwrap_or(false) {
                continue;
            }
            world.plugin_event_scratch[idx].sort_by_key(plugin_event_frame);
        }
        // Reserve scratch big enough for one block of stereo audio so
        // the send-effect hook can keep an input copy while writing
        // back to the work buffer in place.
        let instruments = &mut world.plugins.instruments;
        let plugin_events = &world.plugin_event_scratch;
        let scratch = &mut world.send_effect_scratch[..stereo_len];
        let plugin_generation = world.plugins_generation;
        let diagnostics = &deps.metrics.diagnostics;
        world.mixdown.render_with_send_effect_hook(
            &world.session,
            Some(synth),
            &plugin_outputs,
            |idx, work_buf| {
                if !send_kinds.get(idx).copied().unwrap_or(false) {
                    return false;
                }
                let Some(slot) = instruments.get_mut(idx) else {
                    return false;
                };
                let Some(host) = slot.as_deref_mut() else {
                    return false;
                };
                let events = plugin_events.get(idx).map_or(&[][..], Vec::as_slice);
                let parameter_id = events.iter().find_map(|event| {
                    if let PluginEvent::ParamValue { id, .. } = event {
                        Some(*id)
                    } else {
                        None
                    }
                });
                scratch[..work_buf.len()].copy_from_slice(work_buf);
                let res = host.process(&scratch[..work_buf.len()], work_buf, events);
                if res.is_err() {
                    diagnostics.record_plugin_callback(
                        RuntimePluginFailure::Process,
                        idx,
                        plugin_generation,
                        None,
                    );
                    if let Some(parameter_id) = parameter_id {
                        diagnostics.record_plugin_callback(
                            RuntimePluginFailure::ParameterDelivery,
                            idx,
                            plugin_generation,
                            Some(parameter_id),
                        );
                    }
                }
                res.is_ok()
            },
            frames,
            &mut world.out_buf[..stereo_len],
        );
        metrics_for_audio
            .voice_count
            .store(synth.voice_count(), Ordering::Relaxed);
        let (mpl, mpr) = master_peak(world.mixdown.master_buffer(), stereo_len);
        metrics_for_audio
            .peak_l_bits
            .store(mpl.to_bits(), Ordering::Relaxed);
        metrics_for_audio
            .peak_r_bits
            .store(mpr.to_bits(), Ordering::Relaxed);
        publish_meters(metrics_for_audio, &world.mixdown);
    } else {
        // Synth disabled: mix any plugin-instrument buffers plus the
        // per-track audio-clip voices through the routing engine
        // directly. Runs even with no plugins so an audio-only session
        // (audio clips, no synth, no plugins) still renders its clips.
        let track_count = world.session.tracks.len();
        let plugin_outputs: Vec<Option<&[f32]>> = (0..track_count)
            .map(|idx| {
                if world
                    .plugins
                    .instruments
                    .get(idx)
                    .is_some_and(Option::is_some)
                {
                    world
                        .plugin_track_bufs
                        .get(idx)
                        .map(|b| &b[..stereo_len.min(b.len())])
                } else {
                    None
                }
            })
            .collect();
        world.mixdown.render_with_plugin_buffers(
            &world.session,
            None,
            &plugin_outputs,
            frames,
            &mut world.out_buf[..stereo_len],
        );
        let (mpl, mpr) = master_peak(world.mixdown.master_buffer(), stereo_len);
        metrics_for_audio
            .peak_l_bits
            .store(mpl.to_bits(), Ordering::Relaxed);
        metrics_for_audio
            .peak_r_bits
            .store(mpr.to_bits(), Ordering::Relaxed);
        publish_meters(metrics_for_audio, &world.mixdown);
    }

    // Click track. Pumps any count-in beat triggers (count_in keeps
    // the play-head frozen, so pump_block_window's beat detector does
    // not fire during count-in), then mixes the click voice into the
    // master out_buf. The count-in span comes straight from the block
    // window the driver computed, so the metronome fires for every beat
    // boundary the block covers - including the block that finishes the
    // count-in - and never drops the frame-0 downbeat. The click runs
    // both when playing and during count-in; while stopped outright it
    // is silent because trigger is never called.
    if window.count_in_frames > 0 {
        engine_for_audio.pump_count_in_clicks(window.count_in_elapsed, window.count_in_frames);
    }
    engine_for_audio.process_click_into(&mut world.out_buf[..stereo_len], frames);

    metrics_for_audio
        .transport_tick
        .store(transport_for_audio.tick(), Ordering::Relaxed);
    metrics_for_audio.playing.store(playing, Ordering::Relaxed);
    metrics_for_audio
        .bpm_bits
        .store(transport_for_audio.bpm().to_bits(), Ordering::Relaxed);
    let (ramp_target_bits, ramp_remaining) = match transport_for_audio.active_ramp() {
        Some(r) => (r.target_bpm.to_bits(), r.ticks_remaining),
        None => (0u64, 0i64),
    };
    metrics_for_audio
        .ramp_target_bpm_bits
        .store(ramp_target_bits, Ordering::Relaxed);
    metrics_for_audio
        .ramp_ticks_remaining
        .store(ramp_remaining, Ordering::Relaxed);
    metrics_for_audio
        .block_count
        .fetch_add(1, Ordering::Relaxed);

    let track_count = world.session.tracks.len().min(64);
    let mut mask = 0_u64;
    for i in 0..track_count {
        if world.launcher.playing_scene(i).is_some() {
            mask |= 1_u64 << i;
        }
    }
    metrics_for_audio
        .tracks_playing
        .store(mask, Ordering::Relaxed);
    metrics_for_audio
        .track_count
        .store(world.session.tracks.len(), Ordering::Relaxed);

    // Monitor taps (waveform scope + MIDI monitor).
    //
    // All writes are lock-free `try_push` into ring buffers; on
    // overrun the producer drops the oldest sample / event so the
    // audio thread never blocks on a sluggish UI consumer. The
    // event-resolution path borrows `world.session` immutably while
    // the producer half is borrowed mutably, so we use split borrows.
    if world.monitor_taps.is_some() {
        let now = std::time::SystemTime::now();
        // Resolve every event's track / destination first (immutable
        // borrow on `world.session`) so we hold no `&world` borrows
        // when we touch `world.monitor_taps` mutably.
        let resolved: Vec<(Option<usize>, String, String)> = batch
            .iter()
            .map(|ev| resolve_event_source(&ev.event, &world.session))
            .collect();
        // Take ownership of the producer slot, push, then put back.
        let mut taps = world.monitor_taps.take().expect("checked above");
        taps.push_master(&world.out_buf[..stereo_len]);
        if taps.any_track_enrolled() {
            for (idx, buf) in world.plugin_track_bufs.iter().enumerate() {
                if buf.len() >= stereo_len {
                    taps.push_track(idx, &buf[..stereo_len]);
                }
            }
        }
        for (ev, (source_track, source_name, destination)) in batch.iter().zip(resolved) {
            taps.push_event(MonitorEvent {
                tick: ev.tick,
                frame_offset: ev.frame_offset,
                wall_clock: now,
                source_track,
                source_name,
                destination,
                event: ev.event.clone(),
            });
        }
        world.monitor_taps = Some(taps);
    }

    // Republish the lock-free plugin snapshot only when a command
    // changed the plugin set this block. Continuously-automated
    // parameter values no longer need a periodic republish: each plugin
    // host stores its last-processed value into a lock-free
    // per-parameter cache during `process`, and control-side readers
    // pull the live value from that cache (captured in the snapshot as a
    // cheap `Arc` handle). The audio thread therefore never reintrospects
    // the hosts (`host.params()` COM / allocation) on a timer.
    if plugin_state_changed {
        deps.world_snapshot
            .store(Arc::new(build_world_snapshot(world)));
    }

    // Route the rendered mix into the caller-owned buffer. The audio
    // path allocates nothing here: `out` is the device buffer (or the
    // sink's reused scratch) and `world.out_buf` is a preallocated
    // field.
    if let Some(map) = world.hardware_output_map.as_ref() {
        map.write_from_mixer(
            &world.mixdown,
            &world.session,
            &world.out_buf[..stereo_len],
            frames,
            out,
        );
    } else {
        let copy_len = stereo_len.min(out.len());
        out[..copy_len].copy_from_slice(&world.out_buf[..copy_len]);
        for sample in &mut out[copy_len..] {
            *sample = 0.0;
        }
    }
    world.dispatch_scratch = batch;
}

/// Translate a [`SessionTempoMap`] (the on-disk shape) into a
/// runtime [`RtTempoMap`].
fn build_runtime_tempo_map(map: &SessionTempoMap) -> RtTempoMap {
    if map.points.is_empty() {
        return RtTempoMap::default_constant();
    }
    let points: Vec<RtTempoPoint> = map
        .points
        .iter()
        .map(|p| RtTempoPoint {
            tick: p.tick,
            bpm: p.bpm,
            ramp: p.ramp.as_ref().map(|r| RtRampSegment {
                target_tick: r.target_tick,
                target_bpm: r.target_bpm,
                curve: parse_curve_token(&r.curve),
            }),
        })
        .collect();
    RtTempoMap::new(map.ppq.max(1), points)
}

fn parse_curve_token(token: &str) -> RtEase {
    match token {
        "hold" => RtEase::Hold,
        "ease-in" => RtEase::EaseIn,
        "ease-out" => RtEase::EaseOut,
        "ease-in-out" => RtEase::EaseInOut,
        _ => RtEase::Linear,
    }
}

fn load_device_registry(path: &std::path::Path) -> Result<DeviceRegistry, RegistryError> {
    let mut registry = DeviceRegistry::new();
    if path.is_dir() {
        registry.load_dir(path)?;
    }
    Ok(registry)
}

fn resolve_device_profile(
    registry: &DeviceRegistry,
    profile_or_port: &str,
) -> Result<DeviceProfile, RegistryError> {
    let key = profile_or_port.replace('.', "/");
    if registry.get(&key).is_some() {
        return registry.compose(&key);
    }

    let detected = resolve_profile(
        registry,
        &DeviceDescriptors {
            port_name: Some(profile_or_port),
            ..DeviceDescriptors::default()
        },
    );
    if detected.name == neume_devices::GENERIC_PROFILE_NAME
        && key != neume_devices::GENERIC_PROFILE_NAME
    {
        return Err(RegistryError::Unknown(key));
    }
    Ok(detected)
}

fn profile_port(profile: &DeviceProfile, input: bool) -> Option<&str> {
    profile
        .ports
        .role
        .iter()
        .find(|role| {
            let direction = role.direction.to_ascii_lowercase();
            direction == "duplex" || (input && direction == "in") || (!input && direction == "out")
        })
        .map(|role| role.name_glob.as_str())
        .filter(|name| !name.is_empty())
}

fn profile_channel(profile: &DeviceProfile) -> Option<u8> {
    let layout = profile.channel_layout.as_ref()?;
    layout
        .auto_channel_default
        .or_else(|| {
            layout
                .per_track
                .first()
                .map(|assignment| assignment.channel)
        })
        .filter(|channel| *channel <= 15)
}

/// Resolve the session's retained device declarations and `device:`
/// track destinations through one runtime-owned registry. Explicit
/// declaration attributes win over profile defaults.
fn resolve_session_devices(
    session: &mut Session,
    registry: &DeviceRegistry,
) -> Result<(), RuntimeError> {
    for source in &mut session.inputs {
        let Some(profile_key) = source.profile.as_deref() else {
            continue;
        };
        let profile = resolve_device_profile(registry, profile_key)?;
        if source.port.is_empty() {
            profile_port(&profile, true)
                .ok_or_else(|| RuntimeError::DeviceRoute {
                    profile: profile.name.clone(),
                    direction: "input",
                })?
                .clone_into(&mut source.port);
        }
        if source.channel.is_none() {
            source.channel = profile_channel(&profile).map(|channel| channel + 1);
        }
    }

    for track in &mut session.tracks {
        let Some(target) = track.output.strip_prefix("device:") else {
            continue;
        };
        let binding = session
            .devices
            .iter()
            .find(|binding| binding.name == target)
            .cloned();
        let profile_key = binding
            .as_ref()
            .map_or_else(|| target.to_owned(), |binding| binding.profile.clone());
        let profile = resolve_device_profile(registry, &profile_key)?;
        let port = binding
            .as_ref()
            .and_then(|binding| binding.port.as_deref())
            .or_else(|| profile_port(&profile, false))
            .ok_or_else(|| RuntimeError::DeviceRoute {
                profile: profile.name.clone(),
                direction: "output",
            })?;
        if let Some(channel) = binding
            .as_ref()
            .and_then(|binding| binding.channel)
            .and_then(|channel| channel.checked_sub(1))
            .or_else(|| profile_channel(&profile))
        {
            track.midi_channel = channel;
        }
        track.output = format!("midi:{port}").into();
    }
    Ok(())
}

fn derive_midi_ports(session: &Session, requested: &[String]) -> Vec<String> {
    if !requested.is_empty() {
        return requested.to_vec();
    }
    let mut auto = Vec::new();
    for t in &session.tracks {
        if let Some(port) = t.output.strip_prefix("midi:")
            && !auto.iter().any(|p: &String| p == port)
        {
            auto.push(port.to_owned());
        }
    }
    auto
}

/// Group the session's osc-bus outputs by remote `host:port`. Each osc
/// track output has the shape `osc:<host>:<port><addr>` (built by
/// `from_program`); the remote is the substring between the `osc:`
/// scheme and the first `/` of the address. The returned pairs list, per
/// distinct remote in first-seen order, every full output string routed
/// to it so one [`OscSink`] backs all buses sharing an endpoint while the
/// engine still resolves each note to its own address.
fn collect_osc_buses(session: &Session) -> Vec<(String, Vec<String>)> {
    let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
    for t in &session.tracks {
        let Some(rest) = t.output.strip_prefix("osc:") else {
            continue;
        };
        let Some(slash) = rest.find('/') else {
            continue;
        };
        let remote = rest[..slash].to_owned();
        match grouped.iter_mut().find(|(r, _)| *r == remote) {
            Some((_, dests)) => {
                if !dests.iter().any(|dest| dest == t.output.as_str()) {
                    dests.push(t.output.to_string());
                }
            }
            None => grouped.push((remote, vec![t.output.to_string()])),
        }
    }
    grouped
}

/// Wrap [`apply_command`] with the audio-thread's recording state.
/// Intercepts `ToggleArm` to start/stop the [`LoopRecorder`] in
/// lock step with the flag flip; everything else passes through.
#[allow(clippy::too_many_arguments)]
fn apply_command_with_recording(
    cmd: Command,
    transport: &Transport,
    engine: &Engine,
    launcher: &mut Launcher,
    session: &mut Session,
    synth: Option<&mut DefaultSynth>,
    metrics: &Metrics,
    recorder: Option<&mut LoopRecorder>,
    hardware_input_map: Option<&ResolvedHardwareInputMap>,
    active_recording: &mut Option<usize>,
    take_counter: &mut u32,
    rec_tx: &crossbeam_channel::Sender<FinishedRecording>,
) {
    if let Command::ToggleArm { track } = cmd {
        if track < session.tracks.len() {
            session.tracks[track].armed = !session.tracks[track].armed;
            let now_armed = session.tracks[track].armed;
            if let Some(rec) = recorder {
                if now_armed {
                    // Disarm any previously-armed track so only one
                    // recorder is active at a time. This matches the
                    // single-input cpal device's SPSC constraints.
                    if let Some(prev) = active_recording.take() {
                        if let Ok(source) = rec.stop() {
                            *take_counter += 1;
                            // Droppable `try_send` on the finished-take
                            // hand-off channel (not the command channel):
                            // it is 32 deep and the UI drains it every
                            // tick, so it never fills at the human pace
                            // arm toggles fire; the audio thread must not
                            // block here regardless.
                            let _ = rec_tx.try_send(FinishedRecording {
                                track: prev,
                                name: format!("take {}", *take_counter),
                                source,
                            });
                        }
                        if let Some(prev_t) = session.tracks.get_mut(prev) {
                            prev_t.armed = false;
                        }
                    }
                    let started = if let Some(map) = hardware_input_map {
                        map.bus_for_track(track).is_some_and(|bus| {
                            rec.start_channel_range(bus.first_channel, bus.channels)
                                .is_ok()
                        })
                    } else {
                        rec.start();
                        true
                    };
                    if started {
                        *active_recording = Some(track);
                    } else {
                        session.tracks[track].armed = false;
                        metrics
                            .recording_input_route_rejections
                            .fetch_add(1, Ordering::Relaxed);
                    }
                } else if active_recording.as_ref() == Some(&track) {
                    // Drain whatever was queued before finalising so
                    // the take captures the most recent samples.
                    let _ = rec.pump();
                    if let Ok(source) = rec.stop() {
                        *take_counter += 1;
                        // Droppable finished-take hand-off; see the
                        // matching `rec_tx.try_send` above.
                        let _ = rec_tx.try_send(FinishedRecording {
                            track,
                            name: format!("take {}", *take_counter),
                            source,
                        });
                    }
                    *active_recording = None;
                }
            }
        }
        return;
    }
    apply_command(cmd, transport, engine, launcher, session, synth, metrics);
}

fn apply_command(
    cmd: Command,
    transport: &Transport,
    engine: &Engine,
    launcher: &mut Launcher,
    session: &mut Session,
    synth: Option<&mut DefaultSynth>,
    _metrics: &Metrics,
) {
    match cmd {
        Command::Play => {
            // Session-authored count-in and transport start are one callback
            // command, so bounded admission cannot arm without playing. An
            // explicitly queued `ArmCountIn` remains authoritative.
            if transport.count_in_total_frames() == 0 && session.count_in_bars > 0 {
                transport.arm_count_in(session.count_in_bars);
            }
            transport.play();
        }
        Command::Stop => {
            transport.stop();
            if let Some(s) = synth {
                s.all_notes_off();
            }
            engine.flush_external_notes_off();
        }
        Command::Rewind => {
            if session.seek_anytime_solvers(0).is_err() {
                return;
            }
            transport.stop();
            transport.rewind();
            if let Some(s) = synth {
                s.all_notes_off();
            }
            engine.flush_external_notes_off();
            // Re-arm the arrangement: every scene the auto-launcher
            // would have fired at session start is requeued so a
            // subsequent Play actually plays again. Without this, a
            // user who rewinds after the arrangement has fully
            // played gets silence: the launcher queue drained as
            // the playhead moved through the timeline, and the
            // transport rewinding past those positions doesn't
            // restore them.
            launcher.clear();
            let bar_ticks = session.bar_ticks(transport.ppq());
            for sect in session.arrangement.clone() {
                let _ = launcher.launch_scene_at(
                    session,
                    sect.scene_index,
                    Ticks::from(sect.start_bar) * bar_ticks,
                    sect.intensity,
                );
            }
        }
        Command::SeekToBar { bar } => {
            let bar_ticks = session.bar_ticks(transport.ppq());
            let tick = Ticks::from(bar) * bar_ticks;
            if session.seek_anytime_solvers(tick).is_err() {
                return;
            }
            transport.stop();
            transport.set_tick(tick);
            if let Some(s) = synth {
                s.all_notes_off();
            }
            engine.flush_external_notes_off();
            launcher.clear();
            for sect in session.arrangement.clone() {
                if sect.end_bar <= bar {
                    continue;
                }
                let fire_at = Ticks::from(sect.start_bar.max(bar)) * bar_ticks;
                let _ =
                    launcher.launch_scene_at(session, sect.scene_index, fire_at, sect.intensity);
            }
        }
        Command::SeekToTick { tick } => {
            let bar_ticks = session.bar_ticks(transport.ppq());
            let bar = (tick.max(0) / bar_ticks) as u32;
            if session.seek_anytime_solvers(tick).is_err() {
                return;
            }
            transport.stop();
            transport.set_tick(tick);
            if let Some(s) = synth {
                s.all_notes_off();
            }
            engine.flush_external_notes_off();
            launcher.clear();
            for sect in session.arrangement.clone() {
                if sect.end_bar <= bar {
                    continue;
                }
                let fire_at = Ticks::from(sect.start_bar.max(bar)) * bar_ticks;
                let _ =
                    launcher.launch_scene_at(session, sect.scene_index, fire_at, sect.intensity);
            }
        }
        Command::SetBpm(bpm) => transport.set_bpm(bpm),
        Command::SetTempoMap(map) => transport.set_tempo_map(map),
        Command::SetMeter {
            beats_per_bar,
            beat_unit,
        } => {
            let meter = neume_core::Meter::new(beats_per_bar.max(1), beat_unit.max(1));
            session.set_meter(meter, transport.ppq());
            transport.set_meter(meter.beats_per_bar, meter.beat_unit);
            transport.set_cycle_ticks(session.bar_ticks(transport.ppq()));
        }
        Command::SetLaunchQuantize(q) => session.launch_quantize = q,
        Command::LaunchClip { track, scene } => {
            if track < session.tracks.len() && !session.tracks[track].mute {
                let _ = launcher.launch_clip(session, track, scene, transport.tick());
            }
        }
        Command::LaunchScene { scene } => {
            let _ = launcher.launch_scene(session, scene, transport.tick());
            // Suppress muted tracks from the freshly queued batch.
            let muted: Vec<usize> = session
                .tracks
                .iter()
                .enumerate()
                .filter_map(|(i, t)| if t.mute { Some(i) } else { None })
                .collect();
            for i in muted {
                launcher.stop_track(i);
            }
        }
        Command::StopTrack { track } => {
            launcher.stop_track(track);
            if let Some(s) = synth
                && let Some(t) = session.tracks.get(track)
            {
                s.cc(t.midi_channel, 120, 0, 0);
            }
        }
        Command::RestoreLauncher { states } => {
            // Positional inverse of a full-scene launch: for each
            // captured track relaunch its prior scene, or stop it when
            // nothing was playing. `launch_clip` re-applies the launch
            // quantization and single-clip-per-track eviction, so the
            // restored clip lands on the grid exactly as a fresh launch.
            let now = transport.tick();
            for state in states {
                match state.playing_scene {
                    Some(scene) => {
                        let _ = launcher.launch_clip(session, state.track, scene, now);
                    }
                    None => launcher.stop_track(state.track),
                }
            }
        }
        Command::ToggleMute { track } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.mute = !t.mute;
                if t.mute {
                    launcher.stop_track(track);
                    if let Some(s) = synth {
                        s.cc(t.midi_channel, 120, 0, 0);
                    }
                }
            }
        }
        Command::ToggleSolo { track } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.solo = !t.solo;
            }
            // When any track is soloed, suppress non-solo tracks by
            // clearing their pending launches. Held notes release at
            // their scheduled note-offs.
            let any_solo = session.tracks.iter().any(|t| t.solo);
            if any_solo {
                let non_solo: Vec<usize> = session
                    .tracks
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| (!t.solo).then_some(i))
                    .collect();
                for i in non_solo {
                    launcher.stop_track(i);
                }
            }
        }
        Command::ToggleArm { track } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.armed = !t.armed;
            }
        }
        Command::SetMute { track, mute } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.mute = mute;
                if mute {
                    launcher.stop_track(track);
                    if let Some(s) = synth {
                        s.cc(t.midi_channel, 120, 0, 0);
                    }
                }
            }
        }
        Command::SetSolo { track, solo } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.solo = solo;
            }
            let any_solo = session.tracks.iter().any(|t| t.solo);
            if any_solo {
                let non_solo: Vec<usize> = session
                    .tracks
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| (!t.solo).then_some(i))
                    .collect();
                for i in non_solo {
                    launcher.stop_track(i);
                }
            }
        }
        Command::SetArm { track, arm } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.armed = arm;
            }
        }
        Command::ClearSends { track } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.sends.clear();
            }
        }
        Command::SetSendEnabledByLast { track, enabled } => {
            if let Some(t) = session.tracks.get_mut(track)
                && let Some(slot) = t.sends.last_mut()
            {
                slot.enabled = enabled;
            }
        }
        Command::SetVolume { track, db } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.volume_db = db;
                if let Some(s) = synth {
                    let v = volume_db_to_cc(db);
                    s.cc(t.midi_channel, 7, v, 0);
                }
            }
        }
        Command::SetPan { track, pan } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.pan = pan.clamp(-1.0, 1.0);
                if let Some(s) = synth {
                    let p = pan_to_cc(t.pan);
                    s.cc(t.midi_channel, 10, p, 0);
                }
            }
        }
        Command::AddSend {
            track,
            target,
            amount_db,
            mode,
        } => {
            // Reject self-routing and out-of-range targets. The
            // routing engine also drops sends to non-`Send` tracks at
            // audio time; this early check keeps the session state
            // tidy and lets the UI show the slot immediately.
            if track == target {
                return;
            }
            let target_kind = session.tracks.get(target).map(|t| t.kind);
            if target_kind != Some(crate::track::TrackKind::Send) {
                return;
            }
            if let Some(t) = session.tracks.get_mut(track) {
                t.sends
                    .push(crate::track::SendSlot::new(target, amount_db, mode));
            }
        }
        Command::RemoveSend { track, send_index } => {
            if let Some(t) = session.tracks.get_mut(track)
                && send_index < t.sends.len()
            {
                t.sends.remove(send_index);
            }
        }
        Command::InsertSend {
            track,
            send_index,
            target,
            amount_db,
            mode,
            enabled,
        } => {
            // Positional restore of a removed send. Reject self-routing
            // and non-`Send` targets exactly like `AddSend` so an undo
            // never reinstates an invalid slot.
            if track == target {
                return;
            }
            let target_kind = session.tracks.get(target).map(|t| t.kind);
            if target_kind != Some(crate::track::TrackKind::Send) {
                return;
            }
            if let Some(t) = session.tracks.get_mut(track) {
                let at = send_index.min(t.sends.len());
                let mut slot = crate::track::SendSlot::new(target, amount_db, mode);
                slot.enabled = enabled;
                t.sends.insert(at, slot);
            }
        }
        Command::SetSendAmount {
            track,
            send_index,
            amount_db,
        } => {
            if let Some(t) = session.tracks.get_mut(track)
                && let Some(slot) = t.sends.get_mut(send_index)
            {
                slot.amount_db = amount_db;
            }
        }
        Command::SetSendMode {
            track,
            send_index,
            mode,
        } => {
            if let Some(t) = session.tracks.get_mut(track)
                && let Some(slot) = t.sends.get_mut(send_index)
            {
                slot.mode = mode;
            }
        }
        Command::SetSendEnabled {
            track,
            send_index,
            enabled,
        } => {
            if let Some(t) = session.tracks.get_mut(track)
                && let Some(slot) = t.sends.get_mut(send_index)
            {
                slot.enabled = enabled;
            }
        }
        Command::AddEffect { track, slot } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.effects.push(*slot);
            }
        }
        Command::RemoveEffect { track, index } => {
            if let Some(t) = session.tracks.get_mut(track)
                && index < t.effects.len()
            {
                t.effects.remove(index);
            }
        }
        Command::SetEffectEnabled {
            track,
            index,
            enabled,
        } => {
            if let Some(t) = session.tracks.get_mut(track)
                && let Some(slot) = t.effects.get_mut(index)
            {
                slot.enabled = enabled;
            }
        }
        Command::ClearEffects { track } => {
            if let Some(t) = session.tracks.get_mut(track) {
                t.effects.clear();
            }
        }
        Command::SetSynthProgram { channel, preset } => {
            if let Some(s) = synth {
                // The CLI / TUI validates preset names at load time via
                // `from_program::validate_synth_presets`. This audio-
                // thread branch is reachable only from direct
                // programmatic commands (tests); we ignore unknown
                // presets here rather than panicking.
                let _ = s.set_program(channel.min(15), &preset);
            }
        }
        Command::SetSynthTuning { channel, tuning } => {
            if let Some(s) = synth {
                s.set_channel_tuning(channel.min(15), tuning);
            }
        }
        Command::SetClickEnabled(enabled) => engine.set_click_enabled(enabled),
        Command::SetClickVolume(db) => engine.set_click_volume_db(db),
        Command::SetClickFrequency { regular, accent } => {
            engine.set_click_frequencies(regular, accent);
        }
        Command::SetClickAccentOn(beat) => engine.set_click_accent_on(beat),
        Command::ArmCountIn(bars) => transport.arm_count_in(bars),
        Command::FireCue { name } => {
            if let Some(pattern) = session.cues.get(&name).cloned() {
                // Schedule the cue's pre-evaluated pattern at the
                // current transport tick. Destination is `synth:default`
                // so the built-in synth picks it up; users who want a
                // specific bus can route via `on cue ...: ... |> channel(N)`
                // in the source.
                engine.schedule_pattern(&pattern, transport.tick(), "synth:default");
            }
            let solver_commands = session.solver_cues.get(&name).cloned().unwrap_or_default();
            for command in solver_commands {
                for edit in command.edits() {
                    let _ = launcher.edit_anytime_solver(
                        session,
                        command.voice(),
                        transport.tick(),
                        edit,
                    );
                }
            }
        }
        Command::SetPluginParam { .. }
        | Command::SetPluginParamMapping { .. }
        | Command::RemovePluginParamMapping { .. }
        | Command::CommitSessionLoad(_)
        | Command::MidiPanic
        | Command::SetClockAuthority(_)
        | Command::SetClockQuantum(_) => {
            // Plugin and pulse mutations are routed through `audio_tick`,
            // which owns their shared sidecars. Direct calls are a no-op.
        }
        Command::AddGroup { group } => {
            session.groups.push(*group);
        }
        Command::RemoveGroup { index } => {
            session.remove_group(index);
        }
        Command::SetGroupVolume { index, db } => {
            if let Some(g) = session.groups.get_mut(index) {
                g.volume_db = db;
            }
        }
        Command::SetGroupPan { index, pan } => {
            if let Some(g) = session.groups.get_mut(index) {
                g.pan = pan.clamp(-1.0, 1.0);
            }
        }
        Command::ToggleGroupMute { index } => {
            if let Some(g) = session.groups.get_mut(index) {
                g.mute = !g.mute;
            }
        }
        Command::ToggleGroupSolo { index } => {
            if let Some(g) = session.groups.get_mut(index) {
                g.solo = !g.solo;
            }
        }
    }
}

/// Apply one deterministic command against the existing runtime state
/// transition without constructing an audio device or synth.
pub(crate) fn apply_headless_command(
    cmd: Command,
    transport: &Transport,
    engine: &Engine,
    launcher: &mut Launcher,
    session: &mut Session,
) {
    apply_command(
        cmd,
        transport,
        engine,
        launcher,
        session,
        None,
        &Metrics::new(),
    );
}

/// Dispatch the plugin-host commands against the runtime's
/// [`LivePlugins`] sidecar. Returns `true` when the command was a
/// plugin variant (and therefore handled); `false` lets the caller
/// route the command through [`apply_command`] instead.
///
/// The three plugin commands share one common pattern: they update either a
/// control-side host parameter or the `plugins.param_mappings` table keyed by
/// `(track_idx, param_id)`. The audio callback intercepts direct parameter
/// commands before this helper and delivers them through its preallocated
/// [`PluginEvent`] queue. They are intentionally split out from
/// [`apply_command`] because that function holds mutable borrows on
/// the synth and session; the plugin path needs a separate borrow
/// chain rooted at `LivePlugins`.
pub fn apply_plugin_command(cmd: Command, plugins: &mut LivePlugins) -> bool {
    match cmd {
        Command::SetPluginParam {
            track_idx,
            param_id,
            value,
        } => {
            if let Some(slot) = plugins.instruments.get_mut(track_idx)
                && let Some(host) = slot.as_mut()
            {
                let _ = host.set_param(param_id, value);
            }
            true
        }
        Command::SetPluginParamMapping {
            track_idx,
            param_id,
            range,
            evaluator,
            host_name,
            param_name,
        } => {
            // Replace an existing mapping on the same (track, param)
            // pair, otherwise push a new one. Keeping the vec keyed by
            // the (track, param) pair lets the audio-tick path iterate
            // a flat list without a HashMap on the realtime path.
            let existing = plugins
                .param_mappings
                .iter_mut()
                .find(|m| m.track_idx == track_idx && m.param_id == param_id);
            if let Some(slot) = existing {
                slot.range = range;
                slot.evaluator = evaluator;
                slot.host_name = host_name;
                slot.param_name = param_name;
            } else {
                plugins.param_mappings.push(ParamMapping {
                    track_idx,
                    param_id,
                    range,
                    evaluator,
                    host_name,
                    param_name,
                });
            }
            true
        }
        Command::RemovePluginParamMapping {
            track_idx,
            param_id,
        } => {
            plugins
                .param_mappings
                .retain(|m| !(m.track_idx == track_idx && m.param_id == param_id));
            true
        }
        _ => false,
    }
}

/// Copy the latest LUFS / true-peak / spectrum readings out of the
/// `MixDown` into the `Metrics` so the UI snapshot can read them
/// without touching the audio thread's `MixDown`.
fn publish_meters(metrics: &Metrics, mix: &MixDown) {
    metrics.master_lufs_momentary_bits.store(
        mix.master_loudness.momentary_lufs().to_bits(),
        Ordering::Relaxed,
    );
    metrics.master_lufs_short_term_bits.store(
        mix.master_loudness.short_term_lufs().to_bits(),
        Ordering::Relaxed,
    );
    metrics.master_lufs_integrated_bits.store(
        mix.master_loudness.integrated_lufs().to_bits(),
        Ordering::Relaxed,
    );
    metrics.master_true_peak_l_bits.store(
        mix.master_loudness.true_peak_l_db().to_bits(),
        Ordering::Relaxed,
    );
    metrics.master_true_peak_r_bits.store(
        mix.master_loudness.true_peak_r_db().to_bits(),
        Ordering::Relaxed,
    );
    metrics.master_spectrum.store(mix.latest_master_spectrum());
    if let Ok(mut g) = metrics.track_meters.lock() {
        let n = mix.track_loudness.len();
        g.short_term_lufs.clear();
        g.true_peak.clear();
        g.spectrum.clear();
        g.short_term_lufs.reserve(n);
        g.true_peak.reserve(n);
        g.spectrum.reserve(n);
        for i in 0..n {
            g.short_term_lufs
                .push(mix.track_loudness[i].short_term_lufs());
            g.true_peak.push((
                mix.track_loudness[i].true_peak_l_db(),
                mix.track_loudness[i].true_peak_r_db(),
            ));
            g.spectrum.push(mix.latest_track_spectrum(i));
        }
    }
}

/// Open a plugin GUI on the control thread. Looks up the plugin host on
/// `track_idx`, reads its available GUI metadata, and posts a
/// `WindowRequest::OpenForHost` whose `on_attach` closure runs later on
/// the main-thread window manager.
///
/// This runs on the control thread (from [`LiveRuntime::open_plugin_gui`])
/// under a brief `AudioWorld` lock to read metadata and post, never
/// on the cpal callback. The slow embedding is deferred to `on_attach`,
/// which checks the host out of its slot so preparation and attachment run
/// with no audio-world lock held: the audio thread renders that track
/// silent for the duration and every other track keeps advancing, so a
/// multi-second editor creation never stalls the audio callback. No-op
/// when the runtime was started without a window manager or when the
/// track has no plugin instrument.
fn dispatch_open_plugin_gui(track_idx: usize, world: &mut AudioWorld, deps: &AudioDeps) {
    if world.plugin_gui_windows.contains_key(&track_idx)
        || world.pending_plugin_gui_windows.contains_key(&track_idx)
    {
        return;
    }
    let plugin_generation = world.plugins_generation;
    let Some(handle) = deps.window_handle.as_ref() else {
        deps.metrics
            .diagnostics
            .record_control(RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::NoWindowManager,
                track_index: track_idx,
                plugin_generation,
                window_id: None,
            });
        return;
    };
    let Some(world_arc) = deps.world.as_ref() else {
        // Offline render path; no shared world to lock from on_attach.
        return;
    };
    let Some(slot) = world.plugins.instruments.get(track_idx) else {
        deps.metrics
            .diagnostics
            .record_control(RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::PluginMissing,
                track_index: track_idx,
                plugin_generation,
                window_id: None,
            });
        return;
    };
    let Some(host) = slot.as_ref() else {
        deps.metrics
            .diagnostics
            .record_control(RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::PluginMissing,
                track_index: track_idx,
                plugin_generation,
                window_id: None,
            });
        return;
    };
    let id = WindowId::next();
    if !host.has_gui() {
        deps.metrics
            .diagnostics
            .record_control(RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::Unsupported,
                track_index: track_idx,
                plugin_generation,
                window_id: Some(id),
            });
    }
    let title = format!("{} (track {track_idx})", host.plugin_name());
    let size = host.gui_size().unwrap_or((640, 480));
    let world_for_callback = world_arc.clone();
    let snapshot_cell = deps.world_snapshot.clone();
    let metrics = deps.metrics.clone();
    let on_attach: neume_rt::plugin_window::WindowAttach =
        Box::new(move |parent, resize_parent| {
            // Check the host out of its slot under a brief lock, then run
            // the slow `open_gui` embedding with NO audio-world lock held.
            // The audio thread sees `None` in the slot and renders this
            // track silent while every other track keeps advancing.
            // Capture the session generation so a swap that races the open
            // drops the now-stale host instead of re-entering the new
            // session's slot.
            let (mut host, generation, parent) = {
                let mut guard = match world_for_callback.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let generation = guard.plugins_generation;
                if generation != plugin_generation {
                    metrics
                        .diagnostics
                        .record_control(RuntimeDiagnostic::GuiControl {
                            operation: RuntimeGuiOperation::Attach,
                            outcome: RuntimeGuiOutcome::RuntimeReplaced,
                            track_index: track_idx,
                            plugin_generation: generation,
                            window_id: Some(id),
                        });
                    return Err("plugin changed before GUI attach".to_owned());
                }
                if guard.pending_plugin_gui_windows.get(&track_idx) != Some(&id) {
                    return Err("GUI open was cancelled".to_owned());
                }
                let Some(parent) = parent else {
                    guard.pending_plugin_gui_windows.remove(&track_idx);
                    return Err("platform window is unavailable".to_owned());
                };
                let Some(slot) = guard.plugins.instruments.get_mut(track_idx) else {
                    guard.pending_plugin_gui_windows.remove(&track_idx);
                    metrics
                        .diagnostics
                        .record_control(RuntimeDiagnostic::GuiControl {
                            operation: RuntimeGuiOperation::Attach,
                            outcome: RuntimeGuiOutcome::PluginMissing,
                            track_index: track_idx,
                            plugin_generation: generation,
                            window_id: Some(id),
                        });
                    return Err("plugin track unavailable during GUI attach".to_owned());
                };
                let Some(host) = slot.take() else {
                    guard.pending_plugin_gui_windows.remove(&track_idx);
                    metrics
                        .diagnostics
                        .record_control(RuntimeDiagnostic::GuiControl {
                            operation: RuntimeGuiOperation::Attach,
                            outcome: RuntimeGuiOutcome::PluginMissing,
                            track_index: track_idx,
                            plugin_generation: generation,
                            window_id: Some(id),
                        });
                    return Err("plugin unavailable during GUI attach".to_owned());
                };
                guard.plugin_gui_epoch = guard.plugin_gui_epoch.wrapping_add(1);
                (host, generation, parent)
            };

            let result = host.prepare_gui().and_then(|size| {
                if let Some(size) = size {
                    resize_parent(size);
                }
                host.open_gui(parent)
            });
            if result.is_err() {
                // A partial attachment still owns its hidden editor.
                let _ = host.close_gui();
            }

            // Check the host back in (unless a session swap replaced the
            // sidecar meanwhile) and republish the GUI-open snapshot.
            let mut guard = match world_for_callback.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let requested = guard.pending_plugin_gui_windows.get(&track_idx) == Some(&id);
            if requested {
                guard.pending_plugin_gui_windows.remove(&track_idx);
            } else if result.is_ok() {
                // A close request or session replacement cancelled the open
                // while the slow editor was being attached. Destroy it before
                // checking the host back in or releasing the parent.
                drop(guard);
                let _ = host.close_gui();
                guard = world_for_callback
                    .lock()
                    .unwrap_or_else(AudioWorldAcquireError::into_inner);
            }
            let reinstated = guard.plugins_generation == generation
                && guard
                    .plugins
                    .instruments
                    .get(track_idx)
                    .is_some_and(Option::is_none);
            let mut stale_host = Some(host);
            if reinstated {
                guard.plugins.instruments[track_idx] = stale_host.take();
            }
            guard.plugin_gui_epoch = guard.plugin_gui_epoch.wrapping_add(1);
            let (outcome, diagnostic_outcome) = match result {
                Ok(()) if reinstated && requested => {
                    guard.plugin_gui_windows.insert(track_idx, id);
                    guard.plugin_gui_epoch = guard.plugin_gui_epoch.wrapping_add(1);
                    let world = world_for_callback.clone();
                    let snapshot = snapshot_cell.clone();
                    let close_metrics = metrics.clone();
                    let detach: neume_rt::plugin_window::WindowDetach =
                        Box::new(move || detach_plugin_gui(id, &world, &snapshot, &close_metrics));
                    (Ok(detach), Some(RuntimeGuiOutcome::Attached))
                }
                Ok(()) if reinstated => (Err("GUI open was cancelled".to_owned()), None),
                Ok(()) => (
                    Err("runtime replaced during GUI attach".to_owned()),
                    Some(RuntimeGuiOutcome::RuntimeReplaced),
                ),
                Err(_error) => (
                    Err("plugin GUI attach failed".to_owned()),
                    Some(RuntimeGuiOutcome::HostFailed),
                ),
            };
            if let Some(outcome) = diagnostic_outcome {
                metrics
                    .diagnostics
                    .record_control(RuntimeDiagnostic::GuiControl {
                        operation: RuntimeGuiOperation::Attach,
                        outcome,
                        track_index: track_idx,
                        plugin_generation: generation,
                        window_id: Some(id),
                    });
            }
            snapshot_cell.store(Arc::new(build_world_snapshot(&guard)));
            drop(guard);
            if let Some(mut host) = stale_host {
                // Destroy the stale editor on main while the parent is
                // still live, before the manager handles the attach error.
                let _ = host.close_gui();
                host.deactivate();
            }
            outcome
        });
    if handle
        .post(WindowRequest::OpenForHost {
            id,
            title,
            size,
            on_attach,
        })
        .is_ok()
    {
        world.pending_plugin_gui_windows.insert(track_idx, id);
    } else {
        deps.metrics
            .diagnostics
            .record_control(RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::WindowRequestRejected,
                track_index: track_idx,
                plugin_generation,
                window_id: Some(id),
            });
    }
}

/// Post closure of a plugin GUI. Keep its owner and its runtime binding
/// until the window manager actually detaches the editor on its thread.
fn dispatch_close_plugin_gui(track_idx: usize, world: &mut AudioWorld, deps: &AudioDeps) {
    if world
        .pending_plugin_gui_windows
        .remove(&track_idx)
        .is_some()
    {
        return;
    }
    let Some(&id) = world.plugin_gui_windows.get(&track_idx) else {
        return;
    };
    let outcome = match deps.window_handle.as_ref() {
        Some(handle) if handle.post(WindowRequest::Close { id }).is_ok() => return,
        Some(_) => RuntimeGuiOutcome::WindowRequestRejected,
        None => RuntimeGuiOutcome::NoWindowManager,
    };
    deps.metrics
        .diagnostics
        .record_control(RuntimeDiagnostic::GuiControl {
            operation: RuntimeGuiOperation::Close,
            outcome,
            track_index: track_idx,
            plugin_generation: world.plugins_generation,
            window_id: Some(id),
        });
}

/// Called by the window manager before it closes the native parent. A
/// session may retain this editor at a different track, so resolve the
/// current owner by stable window ID rather than a captured track index.
fn detach_plugin_gui(
    id: WindowId,
    world: &AudioWorldCell,
    snapshot: &WorldSnapshotCell,
    metrics: &Metrics,
) -> Result<(), String> {
    let (mut host, track, generation) = {
        let mut world = world
            .lock()
            .unwrap_or_else(AudioWorldAcquireError::into_inner);
        let track = world
            .plugin_gui_windows
            .iter()
            .find_map(|(&track, &window)| (window == id).then_some(track))
            .ok_or("editor is no longer owned by the active session")?;
        let host = world
            .plugins
            .instruments
            .get_mut(track)
            .and_then(Option::take)
            .ok_or("plugin unavailable during GUI detach")?;
        world.plugin_gui_epoch = world.plugin_gui_epoch.wrapping_add(1);
        (host, track, world.plugins_generation)
    };

    let result = host.close_gui();
    let mut world = world
        .lock()
        .unwrap_or_else(AudioWorldAcquireError::into_inner);
    let mut stale_host = Some(host);
    if world.plugins_generation == generation && world.plugin_gui_windows.get(&track) == Some(&id) {
        if let Some(slot) = world.plugins.instruments.get_mut(track) {
            *slot = stale_host.take();
        }
        if result.is_ok() {
            world.plugin_gui_windows.remove(&track);
        }
    }
    world.plugin_gui_epoch = world.plugin_gui_epoch.wrapping_add(1);
    snapshot.store(Arc::new(build_world_snapshot(&world)));
    drop(world);
    if let Some(mut host) = stale_host {
        host.deactivate();
    }
    metrics
        .diagnostics
        .record_control(RuntimeDiagnostic::GuiControl {
            operation: RuntimeGuiOperation::Close,
            outcome: if result.is_ok() {
                RuntimeGuiOutcome::Detached
            } else {
                RuntimeGuiOutcome::HostFailed
            },
            track_index: track,
            plugin_generation: generation,
            window_id: Some(id),
        });
    result.map_err(|_| "plugin GUI detach failed".to_owned())
}

fn master_peak(master: &[f32], stereo_len: usize) -> (f32, f32) {
    let mut pl = 0.0_f32;
    let mut pr = 0.0_f32;
    let mut i = 0;
    while i + 1 < stereo_len && i + 1 < master.len() {
        pl = pl.max(master[i].abs());
        pr = pr.max(master[i + 1].abs());
        i += 2;
    }
    (pl, pr)
}

fn volume_db_to_cc(db: f32) -> u8 {
    // Map [-60, +6] dB -> [0, 127] linearly; clamp outside.
    let clamped = db.clamp(-60.0, 6.0);
    let normalized = (clamped + 60.0) / 66.0;
    (normalized * 127.0).round().clamp(0.0, 127.0) as u8
}

fn pan_to_cc(pan: f32) -> u8 {
    let n = (pan + 1.0) * 0.5;
    (n * 127.0).round().clamp(0.0, 127.0) as u8
}

/// Extract `(destination, channel)` from a MIDI-like SchedEvent. For
/// channelless events (parameter automation, OSC) the channel is `0`
/// and the destination is the variant's stored string.
fn sched_event_destination(ev: &SchedEvent) -> Option<(&str, u8)> {
    match ev {
        SchedEvent::NoteOn {
            destination,
            channel,
            ..
        }
        | SchedEvent::NoteOff {
            destination,
            channel,
            ..
        }
        | SchedEvent::Cc {
            destination,
            channel,
            ..
        }
        | SchedEvent::PitchBend {
            destination,
            channel,
            ..
        }
        | SchedEvent::ChannelPressure {
            destination,
            channel,
            ..
        }
        | SchedEvent::PolyAftertouch {
            destination,
            channel,
            ..
        } => Some((destination.as_str(), *channel)),
        SchedEvent::ParamValue { destination, .. } => Some((destination.as_str(), 0)),
        SchedEvent::Osc { .. } => None,
    }
}

fn find_track_for_output(session: &Session, dest: &str) -> Option<usize> {
    session
        .tracks
        .iter()
        .position(|t| t.output.as_str() == dest)
}

/// Translate a dispatched [`SchedEvent`] to a [`PluginEvent`] suitable
/// for handing to [`neume_rt::PluginHost::process`]. Returns `None`
/// for events that don't map (`Osc` carries audio-channel routing,
/// not plugin control).
pub fn sched_event_to_plugin_event(event: &SchedEvent, frame_offset: u32) -> Option<PluginEvent> {
    sched_event_to_plugin_event_on_channel(event, frame_offset, None)
}

/// Translate a [`SchedEvent`] into a [`PluginEvent`], optionally
/// FORCING the MIDI channel field to `override_channel`. Use the
/// override form whenever you know the destination plugin host has
/// been pre-bound to a specific channel (e.g. a `BuiltinSynthHost`
/// whose internal synth has its program-change applied on the bus's
/// `ch=N` attribute): every event the host receives must arrive on
/// that channel or it will dispatch to a different channel's preset.
///
/// Without this override the historical bug was that a bus declared
/// `bus kick_bus @ ch=11 : synth 'kick909_bus'` would load the
/// `kick909_bus` preset on channel 10 in the host's internal synth,
/// but `SchedEvent::NoteOn` events for that voice carried
/// `channel=0` (the schedule-default), so the host received events
/// on channel 0 where the `default` preset was sitting. Result: a
/// saw-based bass tone instead of the requested kick.
#[must_use]
pub fn sched_event_to_plugin_event_on_channel(
    event: &SchedEvent,
    frame_offset: u32,
    override_channel: Option<u8>,
) -> Option<PluginEvent> {
    let raw_channel = match event {
        SchedEvent::NoteOn { channel, .. }
        | SchedEvent::NoteOff { channel, .. }
        | SchedEvent::Cc { channel, .. }
        | SchedEvent::PitchBend { channel, .. }
        | SchedEvent::ChannelPressure { channel, .. }
        | SchedEvent::PolyAftertouch { channel, .. } => *channel,
        _ => 0,
    };
    let channel = override_channel.unwrap_or(raw_channel) & 0x0F;
    match event {
        SchedEvent::NoteOn { key, velocity, .. } => Some(PluginEvent::NoteOn {
            channel,
            key: *key,
            velocity: *velocity,
            frame: frame_offset,
        }),
        SchedEvent::NoteOff { key, .. } => Some(PluginEvent::NoteOff {
            channel,
            key: *key,
            frame: frame_offset,
        }),
        SchedEvent::Cc { cc, value, .. } => Some(PluginEvent::Cc {
            channel,
            cc: *cc,
            value: *value,
            frame: frame_offset,
        }),
        SchedEvent::PitchBend { value, .. } => Some(PluginEvent::PitchBend {
            channel,
            value: *value,
            frame: frame_offset,
        }),
        SchedEvent::ChannelPressure { value, .. } => Some(PluginEvent::ChannelPressure {
            channel,
            value: *value,
            frame: frame_offset,
        }),
        SchedEvent::PolyAftertouch { key, value, .. } => Some(PluginEvent::PolyAftertouch {
            channel,
            key: *key,
            value: *value,
            frame: frame_offset,
        }),
        SchedEvent::ParamValue { id, value, .. } => Some(PluginEvent::ParamValue {
            id: *id,
            value: *value,
            frame: frame_offset,
        }),
        SchedEvent::Osc { .. } => None,
    }
}

fn plugin_event_frame(ev: &PluginEvent) -> u32 {
    match *ev {
        PluginEvent::NoteOn { frame, .. }
        | PluginEvent::NoteOff { frame, .. }
        | PluginEvent::Cc { frame, .. }
        | PluginEvent::PitchBend { frame, .. }
        | PluginEvent::ChannelPressure { frame, .. }
        | PluginEvent::PolyAftertouch { frame, .. }
        | PluginEvent::ParamValue { frame, .. } => frame,
    }
}

fn event_goes_to_synth(ev: &SchedEvent, external_midi_open: bool) -> bool {
    match ev {
        SchedEvent::NoteOn { destination, .. }
        | SchedEvent::NoteOff { destination, .. }
        | SchedEvent::Cc { destination, .. }
        | SchedEvent::PitchBend { destination, .. }
        | SchedEvent::ChannelPressure { destination, .. }
        | SchedEvent::PolyAftertouch { destination, .. } => {
            // Plugin-instrument destinations skip the synth path
            // entirely; the plugin-host dispatcher consumes them.
            if destination.starts_with("vst3:") || destination.starts_with("clap:") {
                return false;
            }
            if destination.is_empty() || destination.starts_with("synth:") {
                return true;
            }
            // `midi:`-tagged events normally go to the engine's
            // external MidiSink. When that sink couldn't open
            // (no IAC, no MIDI subsystem at all, no port matched
            // the requested substring) the runtime auto-falls-back
            // to the synth so the program is still audible.
            !external_midi_open && destination.starts_with("midi:")
        }
        // `ParamValue` is plugin-only; the synth never sees it.
        SchedEvent::ParamValue { .. } | SchedEvent::Osc { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Clip;
    use crate::track::Track;
    use neume_core::{MidiEvent, Pattern};

    #[test]
    fn plugin_event_channel_override_forces_track_channel() {
        // A SchedEvent built with channel=0 (the schedule default)
        // must be re-stamped with the destination track's
        // midi_channel when dispatched to a plugin host. Without
        // this override, a `bus X @ ch=11 : synth 'kick909_bus'`
        // declaration loads the preset on channel 10 in the host's
        // internal synth, but events arrive on channel 0 - the
        // wrong preset (`default`, saw-based) plays instead.
        let ev = SchedEvent::NoteOn {
            channel: 0,
            key: 36,
            velocity: 100,
            destination: "synth:kick909_bus#kick_bus".into(),
        };
        let pe =
            sched_event_to_plugin_event_on_channel(&ev, 0, Some(10)).expect("note_on translates");
        match pe {
            PluginEvent::NoteOn { channel, .. } => {
                assert_eq!(channel, 10, "channel must be the override (10)");
            }
            other => panic!("expected NoteOn, got {other:?}"),
        }
    }

    #[test]
    fn plugin_event_channel_override_clamps_to_low_nibble() {
        // Override values are clamped to `0x0F` so a stray channel
        // outside the MIDI 4-bit range can't index out of bounds.
        let ev = SchedEvent::NoteOn {
            channel: 0,
            key: 60,
            velocity: 80,
            destination: "synth:default".into(),
        };
        let pe =
            sched_event_to_plugin_event_on_channel(&ev, 0, Some(99)).expect("note_on translates");
        match pe {
            PluginEvent::NoteOn { channel, .. } => {
                assert_eq!(channel, 0x63 & 0x0F);
            }
            other => panic!("expected NoteOn, got {other:?}"),
        }
    }

    #[test]
    fn plugin_event_no_override_keeps_sched_channel() {
        // When override is None, the SchedEvent's own channel is
        // used for callers that do not provide a route override.
        let ev = SchedEvent::Cc {
            channel: 5,
            cc: 7,
            value: 100,
            destination: "synth:default".into(),
        };
        let pe = sched_event_to_plugin_event_on_channel(&ev, 0, None).expect("cc translates");
        match pe {
            PluginEvent::Cc { channel, .. } => {
                assert_eq!(channel, 5);
            }
            other => panic!("expected Cc, got {other:?}"),
        }
    }

    fn drum_session() -> Session {
        let mut s = Session::new("test");
        let mut t = Track::midi("kick", 1);
        t.output = "synth:drums".to_owned().into();
        t.midi_channel = 9;
        let p = Pattern::from_events([MidiEvent::new(0, 240, 36, 100, 9).unwrap()], "kick");
        t.set_clip(
            0,
            Clip::Midi {
                name: "boom".into(),
                pattern: p,
                loop_ticks: Some(960),
            },
        );
        s.add_track(t);
        s.add_scene("A");
        s
    }

    #[test]
    fn per_section_click_override_flips_at_boundary() {
        use crate::session::ArrangementSection;
        // Build a session with two arrangement sections: bars 0..4
        // forces the click on, bars 4..8 forces it off. The session
        // default is off so the override must take effect.
        let mut session = drum_session();
        session.click_default_enabled = false;
        session.arrangement.push(ArrangementSection {
            name: "verse".into(),
            start_bar: 0,
            end_bar: 4,
            scene_index: 0,
            strategy: String::new(),
            scene_tag: String::new(),
            intensity: None,
            click: Some(true),
        });
        session.arrangement.push(ArrangementSection {
            name: "silent".into(),
            start_bar: 4,
            end_bar: 8,
            scene_index: 0,
            strategy: String::new(),
            scene_tag: String::new(),
            intensity: None,
            click: Some(false),
        });
        let options = RuntimeOptions {
            external_midi_ports: Vec::new(),
            enable_builtin_synth: false,
            initial_bpm: 120.0,
            auto_start_arrangement: true,
            loop_arrangement: false,
            audio_profile: None,
            audio_overrides: AudioInvocationOverrides::default(),
            audio_input_buffer_frames: 0,
            extra_midi_inputs: Vec::new(),
            extra_midi_routes: Vec::new(),
            midi_clock_master: None,
            midi_clock_slave: None,
            device_profile_dir: PathBuf::from("devices"),
        };
        // 1 bar at 120 BPM 4/4 @ 48 kHz = 96_000 frames; render 8
        // bars = 768_000 frames so we cross the bar-4 boundary at
        // the buffer midpoint.
        let plugins = LivePlugins::empty_for(session.tracks.len());
        let sample_rate = 48_000_u32;
        let total_frames = 768_000_u64;
        let frames_per_block = 512_u32;
        let samples = render_offline(
            session,
            plugins,
            &options,
            sample_rate,
            frames_per_block,
            total_frames,
        )
        .expect("render");
        let stereo_len = (total_frames as usize) * 2;
        assert_eq!(samples.len(), stereo_len);

        // First-half energy (bars 0..4, click on) must be much
        // greater than second-half (bars 4..8, click off).
        let half = stereo_len / 2;
        let energy_first: f64 = samples[..half].iter().map(|s| f64::from(s.abs())).sum();
        let energy_second: f64 = samples[half..].iter().map(|s| f64::from(s.abs())).sum();
        assert!(
            energy_first > energy_second * 5.0,
            "click-on section ({energy_first}) should be far louder than click-off ({energy_second})",
        );
        // The second half should be (close to) silent.
        let second_peak = samples[half..]
            .iter()
            .copied()
            .fold(0.0_f32, |a, b| a.max(b.abs()));
        assert!(
            second_peak < 1e-3,
            "click-off section not silent: peak {second_peak}"
        );
    }

    #[test]
    fn offline_progress_is_monotonic_and_ends_at_total_frames() {
        let session = Session::new("progress");
        let plugins = LivePlugins::empty_for(0);
        let mut reports = Vec::new();
        let total_frames = 1_025;
        let samples = render_offline_with_progress(
            session,
            plugins,
            &RuntimeOptions::default(),
            48_000,
            256,
            total_frames,
            &mut |done, total| reports.push((done, total)),
        )
        .expect("offline render");
        assert_eq!(samples.len(), total_frames as usize * 2);
        assert!(!reports.is_empty());
        assert!(
            reports.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "{reports:?}"
        );
        assert!(reports.iter().all(|(_, total)| *total == total_frames));
        assert_eq!(reports.last(), Some(&(total_frames, total_frames)));
    }

    #[test]
    fn derive_midi_ports_collects_unique_substrings() {
        let mut session = Session::new("s");
        let mut a = Track::midi("a", 0);
        a.output = "midi:IAC".into();
        session.add_track(a);
        let mut b = Track::midi("b", 0);
        b.output = "midi:IAC".into();
        session.add_track(b);
        let mut c = Track::midi("c", 0);
        c.output = "midi:USB-Synth".into();
        session.add_track(c);
        let mut d = Track::midi("d", 0);
        d.output = "synth:default".into();
        session.add_track(d);

        let derived = derive_midi_ports(&session, &[]);
        assert_eq!(derived, vec!["IAC".to_owned(), "USB-Synth".to_owned()]);
    }

    #[test]
    fn device_bindings_resolve_profile_port_and_channel() {
        use neume_devices::{ChannelLayout, DeviceProfile, PortRole, PortRoles, USBIdentity};

        let program = neume_dsl::parse(concat!(
            "device keys = vendor.controller {}\n",
            "bus hardware : device 'keys'\n",
            "voice lead on hardware = \"60\"\n",
            "route keys -> lead\n",
        ))
        .expect("parse");
        let mut session =
            crate::from_program::from_program(&program, "device-routing").expect("session");
        let mut registry = DeviceRegistry::new();
        registry.register(DeviceProfile {
            name: "vendor/controller".into(),
            identity: USBIdentity {
                vendor_name: "Vendor".into(),
                model_name: "Controller".into(),
                ..USBIdentity::default()
            },
            ports: PortRoles {
                role: vec![PortRole {
                    kind: "midi".into(),
                    name_glob: "Controller MIDI".into(),
                    direction: "duplex".into(),
                }],
            },
            channel_layout: Some(ChannelLayout {
                auto_channel_default: Some(4),
                per_track: Vec::new(),
            }),
            ..DeviceProfile::default()
        });

        resolve_session_devices(&mut session, &registry).expect("resolve devices");

        assert_eq!(session.inputs[0].port, "Controller MIDI");
        assert_eq!(session.inputs[0].channel, Some(5));
        assert_eq!(session.tracks[0].output, "midi:Controller MIDI");
        assert_eq!(session.tracks[0].midi_channel, 4);
        assert_eq!(
            derive_midi_ports(&session, &[]),
            vec!["Controller MIDI".to_owned()]
        );
    }

    #[test]
    fn runtime_registry_loads_profiles_from_devices_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        let vendor = temp.path().join("vendor");
        std::fs::create_dir(&vendor).expect("vendor dir");
        std::fs::write(
            vendor.join("controller.toml"),
            concat!(
                "[identity]\n",
                "vendor_name = 'Vendor'\n",
                "[ports]\n",
                "[[ports.role]]\n",
                "kind = 'midi'\n",
                "name_glob = 'Controller MIDI'\n",
                "direction = 'duplex'\n",
            ),
        )
        .expect("profile");

        let registry = load_device_registry(temp.path()).expect("load devices");
        assert_eq!(registry.names(), vec!["vendor/controller".to_owned()]);
        assert_eq!(
            registry
                .compose("vendor/controller")
                .expect("compose")
                .ports
                .role[0]
                .name_glob,
            "Controller MIDI"
        );
    }

    #[test]
    fn requested_ports_override_auto_derivation() {
        let session = drum_session();
        let derived = derive_midi_ports(&session, &["Override".to_owned()]);
        assert_eq!(derived, vec!["Override".to_owned()]);
    }

    #[test]
    fn synth_and_empty_always_route_to_synth() {
        let synth = SchedEvent::NoteOn {
            channel: 0,
            key: 60,
            velocity: 100,
            destination: "synth:default".into(),
        };
        let empty = SchedEvent::NoteOn {
            channel: 0,
            key: 60,
            velocity: 100,
            destination: String::new().into(),
        };
        assert!(event_goes_to_synth(&synth, true));
        assert!(event_goes_to_synth(&synth, false));
        assert!(event_goes_to_synth(&empty, true));
        assert!(event_goes_to_synth(&empty, false));
    }

    #[test]
    fn midi_destination_goes_to_synth_only_when_no_external_sink() {
        let midi = SchedEvent::NoteOn {
            channel: 9,
            key: 36,
            velocity: 100,
            destination: "midi:IAC".into(),
        };
        // External MIDI is open: synth ignores the event (the engine
        // forwards it to the real port).
        assert!(!event_goes_to_synth(&midi, true));
        // No external MIDI: the runtime falls back to the synth so
        // the program is still audible.
        assert!(event_goes_to_synth(&midi, false));
    }

    #[test]
    fn osc_events_never_go_to_synth() {
        let osc = SchedEvent::Osc {
            address: "/x".into(),
            value: 1.0,
        };
        assert!(!event_goes_to_synth(&osc, true));
        assert!(!event_goes_to_synth(&osc, false));
    }

    #[test]
    fn collect_osc_buses_groups_by_remote() {
        let mut session = Session::new("test");
        let mut first = Track::midi("a", 0);
        first.output = "osc:127.0.0.1:57110/one".into();
        session.add_track(first);
        let mut second = Track::midi("b", 0);
        second.output = "osc:127.0.0.1:57110/two".into();
        session.add_track(second);
        let mut third = Track::midi("c", 0);
        third.output = "osc:10.0.0.5:9001/three".into();
        session.add_track(third);
        let mut fourth = Track::midi("d", 0);
        fourth.output = "synth:default".into();
        session.add_track(fourth);

        let grouped = collect_osc_buses(&session);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].0, "127.0.0.1:57110");
        assert_eq!(
            grouped[0].1,
            vec![
                "osc:127.0.0.1:57110/one".to_owned(),
                "osc:127.0.0.1:57110/two".to_owned(),
            ]
        );
        assert_eq!(grouped[1].0, "10.0.0.5:9001");
        assert_eq!(grouped[1].1, vec!["osc:10.0.0.5:9001/three".to_owned()]);
    }

    #[test]
    fn osc_topology_is_canonical_across_track_reordering() {
        let mut source = Session::new("source");
        for (name, output) in [
            ("a", "osc:127.0.0.1:57110/one"),
            ("b", "osc:127.0.0.1:57110/two"),
            ("c", "osc:10.0.0.5:9001/three"),
        ] {
            let mut track = Track::midi(name, 0);
            track.output = output.into();
            source.add_track(track);
        }
        let mut reordered = Session::new("reordered");
        for track in source.tracks.iter().rev() {
            reordered.add_track(track.clone());
        }

        assert_eq!(
            OscTopology::capture(&source),
            OscTopology::capture(&reordered)
        );
    }

    #[test]
    fn osc_topology_detects_remote_and_destination_changes() {
        let mut source = Session::new("source");
        let mut track = Track::midi("a", 0);
        track.output = "osc:127.0.0.1:57110/one".into();
        source.add_track(track);

        let mut changed_destination = source.clone();
        changed_destination.tracks[0].output = "osc:127.0.0.1:57110/two".into();
        let mut changed_remote = source.clone();
        changed_remote.tracks[0].output = "osc:127.0.0.1:9001/one".into();

        let expected = OscTopology::capture(&source);
        assert_ne!(expected, OscTopology::capture(&changed_destination));
        assert_ne!(expected, OscTopology::capture(&changed_remote));
    }

    #[test]
    fn osc_bus_reaches_udp_listener() {
        use std::net::UdpSocket;
        // A `bus x : osc '/note'` program whose remote points at a bound
        // loopback receiver delivers an OSC packet at the configured
        // address when the bus's clip fires. This drives the full lift +
        // sink-wiring path: parse -> from_program (endpoint encoding) ->
        // collect_osc_buses -> with_osc_bus -> engine dispatch -> UDP.
        let recv = UdpSocket::bind("127.0.0.1:0").unwrap();
        let recv_addr = recv.local_addr().unwrap();
        recv.set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let port = recv_addr.port();
        let src = format!(
            "@bpm 120\n\
             bus osc_out @ host='127.0.0.1', port={port} : osc '/note'\n\
             voice ctrl on osc_out = \"60\"\n\
             section 'A' bars 0..4 voices [ctrl]\n"
        );
        let prog = neume_dsl::parse(&src).unwrap();
        let session = crate::from_program::from_program(&prog, "test").unwrap();

        let buses = collect_osc_buses(&session);
        assert_eq!(buses.len(), 1);
        let (remote, destinations) = &buses[0];
        assert_eq!(remote, &format!("127.0.0.1:{port}"));
        let sink = OscSink::open("0.0.0.0:0", remote).unwrap();

        let transport = Transport::new();
        transport.play();
        let engine = Engine::new(transport).with_osc_bus(destinations.clone(), sink);

        // Locate the osc voice's clip pattern and schedule it on its bus.
        let track_idx = session
            .tracks
            .iter()
            .position(|t| t.output.starts_with("osc:"))
            .expect("osc track");
        let scene_idx = session.arrangement[0].scene_index;
        let Clip::Midi { pattern, .. } = session.clip(track_idx, scene_idx).unwrap() else {
            panic!("expected MIDI clip");
        };
        engine.schedule_pattern(pattern, 0, &session.tracks[track_idx].output);
        engine.pump_block(96_000);

        let mut buf = [0u8; 1024];
        let (n, _) = recv.recv_from(&mut buf).expect("osc packet delivered");
        let (_rest, pkt) = neume_rt::rosc::decoder::decode_udp(&buf[..n]).unwrap();
        let neume_rt::rosc::OscPacket::Message(m) = pkt else {
            panic!("expected message, got {pkt:?}");
        };
        assert_eq!(m.addr, "/note");
    }

    #[test]
    fn snapshot_default_is_stopped() {
        let m = Metrics::new();
        let s = m.snapshot();
        assert!(!s.playing);
        assert_eq!(s.voice_count, 0);
        assert_eq!(s.block_count, 0);
    }

    // ---- apply_command dispatch coverage ----

    use crate::session::LaunchQuantize;
    use crate::track::{SendSlot, TrackKind};

    /// Build a session with two MIDI tracks (a kick on ch 9 and a lead
    /// on ch 0) and one scene populated for each track. The kick has a
    /// looping MIDI clip in scene 0; the lead has a one-shot MIDI clip
    /// in scene 0 so launcher exercising both works.
    fn two_track_session() -> Session {
        let mut s = Session::new("test");
        s.launch_quantize = LaunchQuantize::None;
        s.add_scene("A");

        let mut kick = Track::midi("kick", 0);
        kick.midi_channel = 9;
        kick.output = "synth:drums".into();
        s.add_track(kick);
        let kp = Pattern::from_events([MidiEvent::new(0, 240, 36, 100, 9).unwrap()], "kick");
        s.set_clip(
            0,
            0,
            Clip::Midi {
                name: "boom".into(),
                pattern: kp,
                loop_ticks: Some(1920),
            },
        );

        let mut lead = Track::midi("lead", 0);
        lead.midi_channel = 0;
        lead.output = "synth:default".into();
        s.add_track(lead);
        let lp = Pattern::from_events([MidiEvent::new(0, 240, 60, 90, 0).unwrap()], "lead");
        s.set_clip(
            1,
            0,
            Clip::Midi {
                name: "note".into(),
                pattern: lp,
                loop_ticks: Some(1920),
            },
        );

        s
    }

    /// Build a transport+engine+launcher+metrics tuple for an
    /// `apply_command` invocation. Tests own the synth separately so
    /// they can inspect it after dispatch.
    fn rig() -> (Transport, Engine, Launcher, Metrics) {
        let transport = Transport::new();
        let engine = Engine::new(transport.clone());
        (transport, engine, Launcher::new(), Metrics::new())
    }

    fn synth() -> DefaultSynth {
        DefaultSynth::new(48_000.0)
    }

    #[test]
    fn play_starts_transport() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        apply_command(
            Command::Play,
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(transport.is_playing());
    }

    #[test]
    fn play_arms_session_count_in_atomically_and_preserves_explicit_arm() {
        let (transport, engine, mut launcher, metrics) = rig();
        transport.set_sample_rate(48_000);
        let mut session = two_track_session();
        session.count_in_bars = 2;
        apply_command(
            Command::Play,
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(transport.is_playing());
        assert!(transport.count_in_total_frames() > 0);

        transport.stop();
        transport.arm_count_in(1);
        let explicitly_armed = transport.count_in_total_frames();
        apply_command(
            Command::Play,
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(transport.count_in_total_frames(), explicitly_armed);
    }

    #[test]
    fn stop_halts_transport_and_silences_synth() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        transport.play();
        let mut s = synth();
        s.note_on(0, 60, 100, 0);
        apply_command(
            Command::Stop,
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        assert!(!transport.is_playing());
    }

    /// Poll `captured` until it holds at least `want` messages or a
    /// short deadline elapses, then return the collected byte triples.
    fn collect_flush(
        captured: &Arc<Mutex<Vec<neume_rt::MidiMessage>>>,
        want: usize,
    ) -> Vec<[u8; 3]> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if captured.lock().unwrap().len() >= want || std::time::Instant::now() > deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        captured.lock().unwrap().iter().map(|m| m.bytes).collect()
    }

    #[test]
    fn stop_flushes_external_notes_off_to_midi_sink() {
        let (transport, _engine, mut launcher, metrics) = rig();
        let (sink, captured) = MidiSink::capturing();
        let engine = Engine::new(transport.clone()).with_midi(sink);
        let mut session = two_track_session();
        transport.play();
        apply_command(
            Command::Stop,
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        let got = collect_flush(&captured, 48);
        let mut expected: Vec<[u8; 3]> = Vec::with_capacity(48);
        for ch in 0u8..=15 {
            expected.push([0xB0 | ch, 123, 0]);
            expected.push([0xB0 | ch, 120, 0]);
            expected.push([0xB0 | ch, 64, 0]);
        }
        assert_eq!(got, expected, "Stop must broadcast the note-off panic");
    }

    #[test]
    fn drop_time_flush_is_delivered_before_the_sink_closes() {
        // The runtime's `Drop` posts the note-off flush while the engine
        // and sink are still alive, relying on the sink's drain thread to
        // forward it before the ports close. Exercise that mechanism:
        // post the flush, drop the engine (which drops and joins the
        // sink), and confirm every panic CC was delivered, not lost.
        let (sink, captured) = MidiSink::capturing();
        let engine = Engine::new(Transport::new()).with_midi(sink);
        engine.flush_external_notes_off();
        drop(engine);
        let got = collect_flush(&captured, 48);
        assert_eq!(got.len(), 48);
        assert!(got.iter().all(|b| b[0] & 0xF0 == 0xB0));
        assert!(got.iter().any(|b| b[1] == 123));
        assert!(got.iter().any(|b| b[1] == 120));
        assert!(got.iter().any(|b| b[1] == 64));
    }

    #[test]
    fn rewind_resets_tick_and_silences_synth() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        transport.play();
        let mut s = synth();
        apply_command(
            Command::Rewind,
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        assert!(!transport.is_playing());
        assert_eq!(transport.tick(), 0);
    }

    #[test]
    fn set_bpm_updates_transport() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        apply_command(
            Command::SetBpm(120.5),
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!((transport.bpm() - 120.5).abs() < 1e-9);
    }

    #[test]
    fn set_meter_updates_transport_signature() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        apply_command(
            Command::SetMeter {
                beats_per_bar: 3,
                beat_unit: 4,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(transport.beats_per_bar(), 3);
        assert_eq!(transport.beat_unit(), 4);
        assert_eq!(session.meter, neume_core::Meter::new(3, 4));
        assert_eq!(session.bar_ticks(transport.ppq()), 1_440);
        assert_eq!(transport.cycle_ticks(), 1_440);
        assert_eq!(
            launcher.next_boundary(LaunchQuantize::Bar, session.meter, transport.ppq(), 1,),
            1_440
        );
        apply_command(
            Command::SeekToBar { bar: 2 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(transport.tick(), 2_880);
    }

    #[test]
    fn set_launch_quantize_replaces_session_setting() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        assert_eq!(session.launch_quantize, LaunchQuantize::None);
        apply_command(
            Command::SetLaunchQuantize(LaunchQuantize::Bar),
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(session.launch_quantize, LaunchQuantize::Bar);
    }

    #[test]
    fn schedule_swap_bar_policy_resolves_next_bar() {
        let session = two_track_session();
        let launcher = Launcher::new();
        assert_eq!(
            schedule_swap_fire_tick(
                SwapPolicy::Boundary(LaunchQuantize::Bar),
                &launcher,
                &session,
                480,
                500,
            ),
            1920,
        );
        assert_eq!(
            schedule_swap_fire_tick(SwapPolicy::Cut, &launcher, &session, 480, 500),
            500,
        );
    }

    fn replacement_delta(session: &Session, track: usize, pitch: u8) -> ScheduleDelta {
        let program = neume_dsl::parse("").expect("empty program parses");
        let mut before = neume_dsl::schedule(&program).expect("empty program schedules");
        let mut after = before.clone();
        let track = &session.tracks[track];
        let Some(Clip::Midi { pattern, .. }) = track.clip_slots[0].as_ref() else {
            panic!("fixture track must contain a MIDI clip");
        };
        before.voices.insert(track.name.clone(), pattern.clone());
        after.voices.insert(
            track.name.clone(),
            Pattern::from_events(
                [MidiEvent::new(0, 240, pitch, 77, track.midi_channel).unwrap()],
                &track.name,
            ),
        );
        crate::swap::diff(&before, &after)
    }

    #[test]
    fn prepared_schedule_swap_materializes_before_the_callback_boundary() {
        let session = two_track_session();
        let delta = replacement_delta(&session, 1, 67);
        let prepared = prepare_schedule_swaps(
            &session,
            &Launcher::new(),
            &delta,
            SwapPolicy::Cut,
            480,
            100,
        );
        assert_eq!(prepared.len(), 1);
        assert_eq!(prepared[0].fire_at, 100);

        let mut world = empty_world();
        world.session = session;
        assert_eq!(enqueue_prepared_schedule_swaps(&mut world, prepared), 0);
        let deps = deps_with_window_handle(None, None);
        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 99);
        let Some(Clip::Midi { pattern, .. }) = world.session.tracks[1].clip_slots[0].as_ref()
        else {
            panic!("lead remains a MIDI clip");
        };
        assert_eq!(pattern.events()[0].pitch(), 60);

        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 100);
        let Some(Clip::Midi { pattern, .. }) = world.session.tracks[1].clip_slots[0].as_ref()
        else {
            panic!("lead remains a MIDI clip");
        };
        assert_eq!(pattern.events()[0].pitch(), 67);
        assert!(world.pending_swaps.is_empty());
        assert_eq!(
            world.deferred_teardown.len(),
            1,
            "the retired Pattern must be retained for off-thread teardown"
        );
    }

    #[test]
    fn sparse_hook_receipt_waits_for_every_crossfade_step() {
        for supersede in [false, true] {
            let mut world = empty_world();
            world.session = two_track_session();
            let delta = replacement_delta(&world.session, 1, 67);
            let deps = deps_with_window_handle(None, None);
            let timing = LiveRevisionTiming::begin();
            assert!(timing.record_parse_complete_now());
            assert!(timing.record_schedule_complete_now());
            assert!(timing.record_delta_prepared_now());
            let receipt = apply_delta_to_world_observed(
                &mut world,
                &deps.transport,
                &deps.metrics,
                &delta,
                SwapPolicy::Crossfade { over: 240 },
                Some(timing),
                Some(RevisionId::new("hook-test")),
                |_, _| panic!("valid crossfade unexpectedly rejected"),
                |_, _, _, _, _, _| true,
                |_, _| panic!("prepared crossfade unexpectedly rejected"),
            )
            .unwrap()
            .unwrap();
            assert_eq!(world.pending_swaps.len(), 2);
            let first_tick = world.pending_swaps[0].fire_at;
            let final_tick = world.pending_swaps[1].fire_at;
            assert_eq!(receipt.status(), SparseRevisionStatus::Pending);
            apply_due_schedule_swaps(&mut world, &deps, &deps.engine, first_tick);
            assert_eq!(receipt.status(), SparseRevisionStatus::Pending);
            if supersede {
                assert!(retire_pending_schedule_swaps(&mut world, &deps));
                assert_eq!(receipt.status(), SparseRevisionStatus::Superseded);
            } else {
                apply_due_schedule_swaps(&mut world, &deps, &deps.engine, final_tick);
                assert_eq!(receipt.status(), SparseRevisionStatus::Committed);
            }
        }
    }

    #[test]
    fn sparse_admitted_after_full_preparation_makes_that_full_load_stale() {
        let session = two_track_session();
        let delta = replacement_delta(&session, 1, 67);
        let prepared = prepare_schedule_swaps(
            &session,
            &Launcher::new(),
            &delta,
            SwapPolicy::Cut,
            480,
            100,
        );
        let mut world = empty_world();
        world.session = session;
        let full_load_epoch = world.state_epoch;

        assert_eq!(enqueue_prepared_schedule_swaps(&mut world, prepared), 0);

        assert_ne!(world.state_epoch, full_load_epoch);
    }

    #[test]
    fn pending_launch_firing_after_full_preparation_makes_it_stale() {
        let session = two_track_session();
        let mut world = empty_world();
        world.session = session;
        world
            .launcher
            .launch_clip_at(&world.session, 0, 0, 0)
            .unwrap();
        let prepared_launcher_revision = world.launcher.state_revision();
        let transport = Transport::new();
        let engine = Engine::new(transport);

        world.launcher.flush(&world.session, &engine, 0);

        assert_ne!(world.launcher.state_revision(), prepared_launcher_revision);
        assert_eq!(world.launcher.playing_scene(0), Some(0));
    }

    #[test]
    fn full_prepared_after_sparse_may_retire_that_older_pending_edit() {
        let session = two_track_session();
        let delta = replacement_delta(&session, 1, 67);
        let prepared = prepare_schedule_swaps(
            &session,
            &Launcher::new(),
            &delta,
            SwapPolicy::Cut,
            480,
            100,
        );
        let mut world = empty_world();
        world.session = session;
        assert_eq!(enqueue_prepared_schedule_swaps(&mut world, prepared), 0);
        let full_load_epoch = world.state_epoch;
        let deps = deps_with_window_handle(None, None);

        assert!(retire_pending_schedule_swaps(&mut world, &deps));

        assert!(world.pending_swaps.is_empty());
        assert_eq!(world.state_epoch, full_load_epoch);
    }

    #[test]
    fn sparse_revision_records_commit_only_at_the_due_audio_boundary() {
        let session = two_track_session();
        let delta = replacement_delta(&session, 1, 67);
        let timing = LiveRevisionTiming::begin();
        assert!(timing.record_parse_complete_at(std::time::Duration::from_nanos(1)));
        assert!(timing.record_schedule_complete_at(std::time::Duration::from_nanos(2)));
        assert!(timing.record_delta_prepared_at(std::time::Duration::from_nanos(3)));
        assert!(timing.record_admitted_at(
            LiveRevisionClassification::Sparse,
            std::time::Duration::from_nanos(4),
        ));
        let mut prepared = prepare_schedule_swaps(
            &session,
            &Launcher::new(),
            &delta,
            SwapPolicy::Cut,
            480,
            100,
        );
        prepared[0].revision_timing = Some(timing.clone());

        let mut world = empty_world();
        world.session = session;
        assert_eq!(enqueue_prepared_schedule_swaps(&mut world, prepared), 0);
        let deps = deps_with_window_handle(None, None);
        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 99);
        assert_eq!(
            timing.snapshot().unwrap().boundary_committed,
            None,
            "admission must not masquerade as an audible commit"
        );

        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 100);
        assert!(timing.snapshot().unwrap().boundary_committed.is_some());
    }

    #[test]
    fn recorded_sparse_crossfade_publishes_one_runtime_revision_after_all_steps() {
        let session = two_track_session();
        let delta = replacement_delta(&session, 1, 67);
        let timing = LiveRevisionTiming::begin();
        assert!(timing.record_parse_complete_at(std::time::Duration::from_nanos(1)));
        assert!(timing.record_schedule_complete_at(std::time::Duration::from_nanos(2)));
        assert!(timing.record_delta_prepared_at(std::time::Duration::from_nanos(3)));
        assert!(timing.record_admitted_at(
            LiveRevisionClassification::Sparse,
            std::time::Duration::from_nanos(4),
        ));
        let mut prepared = prepare_schedule_swaps(
            &session,
            &Launcher::new(),
            &delta,
            SwapPolicy::Crossfade { over: 480 },
            480,
            240,
        );
        let state = RevisionCommitEvidence::Sparse {
            steps: prepared
                .iter()
                .map(|swap| SparseCommitStepEvidence {
                    tick: swap.fire_at,
                    tracks: swap
                        .track_swaps
                        .iter()
                        .map(|track_swap| SparseTrackCommitEvidence {
                            track_name: session.tracks[track_swap.track].name.clone(),
                            clip_slots: track_swap.clip_slots.clone(),
                        })
                        .collect(),
                })
                .collect(),
        };
        let receipt = Arc::new(SparseRevisionReceipt::new(prepared.len()));
        for swap in &mut prepared {
            swap.revision_timing = Some(timing.clone());
            swap.revision_receipt = Some(Arc::clone(&receipt));
        }
        let revision_id = RevisionId::new("recorded-crossfade");
        let mut active = ActivePerformanceRecorder {
            log: PerformanceLog::new(LogHeader {
                source_hash: String::new(),
                project_hash: String::new(),
                seed: 0,
                head_revision: None,
                created_ns: 0,
            }),
            started: Instant::now(),
            accepted_at: BTreeMap::new(),
            classified_revisions: BTreeSet::new(),
            queued_revisions: BTreeSet::new(),
            pending_revisions: VecDeque::new(),
            pending_revision_bytes: 0,
        };
        assert!(active.push_event(
            240,
            LiveEvidenceEvent::RevisionAccepted {
                revision_id: revision_id.clone(),
                parent_revision_id: None,
                source_hash: "crossfade".to_owned(),
            },
        ));
        assert!(active.push_event(
            240,
            LiveEvidenceEvent::RevisionClassified {
                revision_id: revision_id.clone(),
                classification: RevisionClassification::Sparse,
            },
        ));
        assert!(active.push_event(
            240,
            LiveEvidenceEvent::RevisionQueue {
                revision_id: revision_id.clone(),
                action: RevisionQueueAction::Queued { depth: 2 },
            },
        ));
        assert!(active.register_pending(PendingRevisionEvidence {
            revision_id: revision_id.clone(),
            accepted_wall_ns: 0,
            admitted_wall_ns: 0,
            timing: timing.clone(),
            outcome: PendingRevisionOutcome::Sparse(Arc::clone(&receipt)),
            state,
            retained_bytes: 1,
        }));

        let mut world = empty_world();
        world.session = session;
        assert_eq!(enqueue_prepared_schedule_swaps(&mut world, prepared), 0);
        let deps = deps_with_window_handle(None, None);
        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 240);
        active.flush_resolved(240, false);
        assert_eq!(world.session_revision, 1);
        assert_eq!(active.pending_revisions.len(), 1);

        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 720);
        active.flush_resolved(720, false);
        assert_eq!(world.session_revision, 1);
        assert!(active.pending_revisions.is_empty());
        let committed = active
            .log
            .evidence()
            .iter()
            .find_map(|entry| match &entry.event {
                LiveEvidenceEvent::RevisionBoundaryCommitted {
                    revision_id: committed_id,
                    runtime_revision,
                    state: RevisionCommitEvidence::Sparse { steps },
                } if committed_id == &revision_id => Some((*runtime_revision, steps.len())),
                _ => None,
            });
        assert_eq!(committed, Some((1, 2)));
    }

    #[test]
    fn runtime_hour_soak_admits_and_commits_3600_recorded_revisions() {
        const SOURCE: &str = include_str!("../tests/fixtures/live_revision_initial.neu");
        let program = neume_dsl::parse(SOURCE).unwrap();
        let session = crate::from_program(&program, "runtime hour soak").unwrap();
        let transport = Transport::new();
        transport.play();
        let mut world = empty_world();
        world.session = session;
        let deps = deps_with_window_handle(None, None);
        let mut log = PerformanceLog::new(LogHeader {
            source_hash: crate::sha256_hex(SOURCE.as_bytes()),
            project_hash: "runtime-hour-soak".to_owned(),
            seed: 0,
            head_revision: None,
            created_ns: 0,
        });
        for (wall_ns, cmd) in [
            LoggedCommand::Play,
            LoggedCommand::SetLaunchQuantize {
                quantize: crate::session::LaunchQuantize::None,
            },
            LoggedCommand::LaunchClip { track: 0, scene: 0 },
        ]
        .into_iter()
        .enumerate()
        {
            assert!(log.push_command(LogEntry {
                tick: 0,
                wall_ns: wall_ns as u64,
                cmd,
            }));
        }
        let recorder = Mutex::new(Some(ActivePerformanceRecorder {
            log,
            started: Instant::now(),
            accepted_at: BTreeMap::new(),
            classified_revisions: BTreeSet::new(),
            queued_revisions: BTreeSet::new(),
            pending_revisions: VecDeque::with_capacity(MAX_PENDING_REVISION_EVIDENCE),
            pending_revision_bytes: 0,
        }));
        let mut parent_revision_id = None;

        for second in 0..3_600u64 {
            let tick = Ticks::try_from(second).unwrap();
            transport.set_tick(tick);
            let revision_id = RevisionId::new(format!("runtime-hour-{second:04}"));
            {
                let mut guard = recorder.lock().unwrap();
                let active = guard.as_mut().unwrap();
                assert!(active.push_event(
                    tick,
                    LiveEvidenceEvent::RevisionAccepted {
                        revision_id: revision_id.clone(),
                        parent_revision_id: parent_revision_id.clone(),
                        source_hash: format!("runtime-source-{second:04}"),
                    },
                ));
            }
            let timing = LiveRevisionTiming::begin();
            assert!(timing.record_parse_complete_at(std::time::Duration::from_nanos(1)));
            assert!(timing.record_schedule_complete_at(std::time::Duration::from_nanos(2)));
            assert!(timing.record_delta_prepared_at(std::time::Duration::from_nanos(3)));
            let delta = replacement_delta(&world.session, 0, if second % 2 == 0 { 96 } else { 97 });
            assert!(
                apply_delta_to_world_observed(
                    &mut world,
                    &transport,
                    &deps.metrics,
                    &delta,
                    SwapPolicy::Cut,
                    Some(timing),
                    Some(revision_id.clone()),
                    |revision_id, reason| {
                        let mut guard = recorder.lock().unwrap();
                        let active = guard.as_mut().unwrap();
                        active.push_event(
                            tick,
                            LiveEvidenceEvent::RevisionClassified {
                                revision_id: revision_id.clone(),
                                classification: RevisionClassification::RejectedLastKnownGood,
                            },
                        );
                        active.push_event(
                            tick,
                            LiveEvidenceEvent::RevisionQueue {
                                revision_id,
                                action: RevisionQueueAction::Dropped {
                                    reason: reason.to_owned(),
                                },
                            },
                        );
                    },
                    |revision_id, timing, classification, depth, outcome, state| {
                        register_pending_revision_in_recorder(
                            &recorder,
                            tick,
                            revision_id,
                            timing,
                            classification,
                            depth,
                            outcome,
                            state,
                        )
                    },
                    |revision_id, reason| {
                        cancel_pending_revision_in_recorder(&recorder, tick, revision_id, reason);
                    },
                )
                .is_ok()
            );
            apply_due_schedule_swaps(&mut world, &deps, &deps.engine, tick);
            world.deferred_teardown.clear();
            recorder
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .flush_resolved(tick, false);
            parent_revision_id = Some(revision_id);
        }

        assert_eq!(world.session_revision, 3_600);
        assert!(transport.is_playing());
        let mut guard = recorder.lock().unwrap();
        let mut active = guard.take().unwrap();
        active.flush_resolved(3_599, true);
        assert!(active.pending_revisions.is_empty());
        assert!(!active.log.is_truncated());
        assert_eq!(active.log.evidence().len(), 14_400);
        assert!(active.log.evidence().retained_bytes() <= active.log.evidence().byte_limit());
        let replayed = crate::perf_log::replay(&active.log, SOURCE).unwrap();
        assert_eq!(replayed.revisions().len(), 3_600);
        assert!(!replayed.pattern().events().is_empty());
        assert!(replayed.transport_playing());
    }

    #[test]
    fn crossfade_preparation_is_ordered_and_reaches_the_exact_endpoint() {
        let session = two_track_session();
        let expected_delta = replacement_delta(&session, 1, 69);
        let mut expected = session.clone();
        expected_delta.apply_to_session(&mut expected);
        let prepared = prepare_schedule_swaps(
            &session,
            &Launcher::new(),
            &expected_delta,
            SwapPolicy::Crossfade { over: 480 },
            480,
            240,
        );
        assert_eq!(
            prepared.iter().map(|swap| swap.fire_at).collect::<Vec<_>>(),
            [240, 720]
        );

        let mut world = empty_world();
        world.session = session;
        assert_eq!(enqueue_prepared_schedule_swaps(&mut world, prepared), 0);
        let deps = deps_with_window_handle(None, None);
        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 240);
        assert_eq!(world.pending_swaps.len(), 1);
        apply_due_schedule_swaps(&mut world, &deps, &deps.engine, 720);
        assert_eq!(
            world.session.tracks[1].clip_slots,
            expected.tracks[1].clip_slots
        );
    }

    #[test]
    fn pending_schedule_swap_capacity_rejects_a_crossfade_atomically() {
        let mut world = empty_world();
        for tick in 0..MAX_PENDING_SCHEDULE_SWAPS {
            let swap = PreparedScheduleSwap {
                fire_at: Ticks::try_from(tick).unwrap(),
                track_swaps: Vec::new(),
                note_offs: Vec::new(),
                revision_timing: None,
                revision_receipt: None,
                advances_session_revision: false,
            };
            assert_eq!(enqueue_prepared_schedule_swaps(&mut world, vec![swap]), 0);
        }
        let capacity = world.pending_swaps.capacity();
        let timing = LiveRevisionTiming::begin();
        assert!(timing.record_parse_complete_at(std::time::Duration::from_nanos(1)));
        assert!(timing.record_schedule_complete_at(std::time::Duration::from_nanos(2)));
        assert!(timing.record_delta_prepared_at(std::time::Duration::from_nanos(3)));
        assert!(timing.record_admitted_at(
            LiveRevisionClassification::Sparse,
            std::time::Duration::from_nanos(4),
        ));
        let rejected = enqueue_prepared_schedule_swaps(
            &mut world,
            vec![
                PreparedScheduleSwap {
                    fire_at: 1,
                    track_swaps: Vec::new(),
                    note_offs: Vec::new(),
                    revision_timing: Some(timing.clone()),
                    revision_receipt: None,
                    advances_session_revision: true,
                },
                PreparedScheduleSwap {
                    fire_at: 2,
                    track_swaps: Vec::new(),
                    note_offs: Vec::new(),
                    revision_timing: None,
                    revision_receipt: None,
                    advances_session_revision: false,
                },
            ],
        );
        assert_eq!(rejected, 2);
        assert_eq!(world.pending_swaps.len(), MAX_PENDING_SCHEDULE_SWAPS);
        assert_eq!(world.pending_swaps.capacity(), capacity);
        timing.reject_failed_admission();
        assert_eq!(timing.snapshot().unwrap().admitted, None);
        assert_eq!(
            timing.snapshot().unwrap().boundary_committed,
            None,
            "capacity rejection must retain the audible last-known-good work"
        );
    }

    #[test]
    fn callback_schedule_swap_source_has_no_materialization_or_collection() {
        let source = include_str!("runtime.rs");
        let due = source
            .split("fn apply_due_schedule_swaps(")
            .nth(1)
            .expect("due-swap function exists")
            .split("fn retire_pending_schedule_swaps(")
            .next()
            .unwrap();
        for forbidden in [
            ".apply_to_session(",
            ".crossfade_steps(",
            ".collect(",
            "Vec::new(",
            "sort_by",
            "mem::take(",
        ] {
            assert!(
                !due.contains(forbidden),
                "callback-side due-swap path contains `{forbidden}`"
            );
        }

        let tick = source
            .split("fn audio_tick(")
            .nth(1)
            .expect("audio_tick exists")
            .split("fn build_runtime_tempo_map(")
            .next()
            .unwrap();
        assert!(!tick.contains("ApplyDelta"));
        assert!(!tick.contains(".apply_to_session("));
        assert!(!tick.contains(".crossfade_steps("));
        for forbidden in [
            "neume_dsl",
            "panproto",
            "neume_package",
            "neume_realize",
            "RealizationEngine",
            "Materialization",
            "prepare_schedule_swaps(",
            "ScheduleDelta",
            "PerformanceLog",
        ] {
            assert!(
                !tick.contains(forbidden),
                "audio_tick crosses the control/audio boundary through `{forbidden}`"
            );
        }
    }

    #[test]
    fn deferred_teardown_flush_preserves_reserved_callback_capacity() {
        let mut world = empty_world();
        for tick in 0..8 {
            world
                .deferred_teardown
                .push(TeardownItem::ScheduleSwap(PreparedScheduleSwap {
                    fire_at: tick,
                    track_swaps: Vec::new(),
                    note_offs: Vec::new(),
                    revision_timing: None,
                    revision_receipt: None,
                    advances_session_revision: false,
                }));
        }
        let capacity = world.deferred_teardown.capacity();
        let (tx, rx) = bounded::<TeardownItem>(16);
        let (cmd_tx, cmd_rx) = command_channel(1);
        let deps = teardown_deps(cmd_rx, cmd_tx, tx);
        flush_deferred_teardown(&mut world, &deps);
        assert!(world.deferred_teardown.is_empty());
        assert_eq!(world.deferred_teardown.capacity(), capacity);
        assert_eq!(rx.len(), 8);
    }

    #[test]
    fn performance_recorder_taps_successful_control_commands_in_order() {
        let Ok(runtime) = LiveRuntime::start(two_track_session(), &RuntimeOptions::default())
        else {
            // Headless CI hosts may expose no cpal output device.
            return;
        };
        runtime.start_recording(LogHeader {
            source_hash: "source".to_owned(),
            project_hash: "project".to_owned(),
            seed: 42,
            head_revision: None,
            created_ns: 1,
        });

        runtime.play();
        runtime.launch_clip(0, 0);
        runtime.set_volume(0, -6.0);
        runtime.fire_cue("drop");
        runtime.stop();

        let log = runtime.stop_recording().expect("recording was armed");
        assert_eq!(
            log.entries
                .iter()
                .map(|entry| &entry.cmd)
                .collect::<Vec<_>>(),
            vec![
                &LoggedCommand::Play,
                &LoggedCommand::LaunchClip { track: 0, scene: 0 },
                &LoggedCommand::SetVolume { track: 0, db: -6.0 },
                &LoggedCommand::FireCue {
                    name: "drop".to_owned(),
                },
                &LoggedCommand::Stop,
            ]
        );
        assert!(
            log.entries
                .windows(2)
                .all(|pair| pair[0].tick <= pair[1].tick)
        );
        assert!(
            log.entries
                .windows(2)
                .all(|pair| pair[0].wall_ns <= pair[1].wall_ns)
        );
    }

    #[test]
    fn launch_clip_queues_when_unmuted() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        apply_command(
            Command::LaunchClip { track: 0, scene: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(launcher.pending_count(), 1);
    }

    #[test]
    fn launch_clip_is_noop_on_muted_track() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        session.tracks[0].mute = true;
        apply_command(
            Command::LaunchClip { track: 0, scene: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(launcher.pending_count(), 0);
    }

    #[test]
    fn prepared_session_synth_strips_bus_suffix() {
        let mut session = Session::new("seed");
        let mut piano = Track::midi("piano", 0);
        piano.midi_channel = 3;
        piano.output = "synth:epiano#piano_bus".into();
        session.add_track(piano);
        let mut plain = Track::midi("bass", 0);
        plain.midi_channel = 4;
        plain.output = "synth:bass".into();
        session.add_track(plain);
        // A non-synth output must seed nothing.
        let mut audio = Track::midi("mic", 0);
        audio.output = "master".into();
        session.add_track(audio);

        let synth = prepare_session_synth(&session, 48_000.0).expect("valid synth programs");
        assert_eq!(synth.program_name(3), "epiano");
        assert_eq!(synth.program_name(4), "bass");
    }

    #[test]
    fn launch_scene_queues_each_nonempty_slot_and_suppresses_muted() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        session.tracks[1].mute = true;
        apply_command(
            Command::LaunchScene { scene: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        // Only the kick remains pending; the lead's launch was cleared.
        assert_eq!(launcher.pending_count(), 1);
    }

    #[test]
    fn stop_track_clears_queue_and_emits_all_notes_off_cc() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        // Queue a clip first.
        let _ = launcher.launch_clip(&session, 0, 0, 0);
        assert_eq!(launcher.pending_count(), 1);

        let mut s = synth();
        apply_command(
            Command::StopTrack { track: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        assert_eq!(launcher.pending_count(), 0);
    }

    #[test]
    fn insert_send_restores_removed_middle_send() {
        // Three sends on track 0 routed to a Send return at index 2.
        // Removing the front slot then applying the positional
        // `InsertSend` inverse must restore the exact original order.
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let mut ret = Track::send_return("verb");
        ret.kind = TrackKind::Send;
        session.add_track(ret);
        let target = session.tracks.len() - 1;

        let mut s0 = SendSlot::new(target, -3.0, crate::track::SendMode::Post);
        s0.enabled = false;
        session.tracks[0].sends = vec![
            s0,
            SendSlot::new(target, -6.0, crate::track::SendMode::Pre),
            SendSlot::new(target, -9.0, crate::track::SendMode::Post),
        ];
        let original = session.tracks[0].sends.clone();

        apply_command(
            Command::RemoveSend {
                track: 0,
                send_index: 0,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(session.tracks[0].sends.len(), 2);

        apply_command(
            Command::InsertSend {
                track: 0,
                send_index: 0,
                target,
                amount_db: -3.0,
                mode: crate::track::SendMode::Post,
                enabled: false,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(session.tracks[0].sends, original);
    }

    #[test]
    fn restore_launcher_relaunches_and_stops_per_track() {
        // Fire scene 0 on both tracks, flush so both are playing, then
        // apply a `RestoreLauncher` that keeps track 0 (Some(0)) and
        // stops track 1 (None). Each track's prior intent is honoured
        // independently, not collapsed to a single track.
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let _ = launcher.launch_scene(&session, 0, 0);
        launcher.flush(&session, &engine, 0);
        assert_eq!(launcher.playing_scene(0), Some(0));
        assert_eq!(launcher.playing_scene(1), Some(0));

        apply_command(
            Command::RestoreLauncher {
                states: vec![
                    LauncherTrackState {
                        track: 0,
                        playing_scene: Some(0),
                    },
                    LauncherTrackState {
                        track: 1,
                        playing_scene: None,
                    },
                ],
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );

        // Track 1 is stopped and track 0 relaunched: exactly one
        // pending launch remains (track 0's), and track 1 has no
        // playing entry.
        assert_eq!(launcher.playing_scene(1), None);
        assert_eq!(launcher.pending_count(), 1);
        // The relaunched clip plays scene 0 again on the next flush,
        // while track 1 stays stopped.
        launcher.flush(&session, &engine, 0);
        assert_eq!(launcher.playing_scene(0), Some(0));
        assert_eq!(launcher.playing_scene(1), None);
    }

    #[test]
    fn toggle_mute_flips_bit_and_clears_pending_on_mute() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let _ = launcher.launch_clip(&session, 0, 0, 0);
        assert!(!session.tracks[0].mute);

        let mut s = synth();
        apply_command(
            Command::ToggleMute { track: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        assert!(session.tracks[0].mute);
        assert_eq!(launcher.pending_count(), 0);

        // Toggle off again.
        apply_command(
            Command::ToggleMute { track: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(!session.tracks[0].mute);
    }

    #[test]
    fn toggle_solo_flips_bit_and_suppresses_non_solo_pending() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        // Pending on track 1 (the lead).
        let _ = launcher.launch_clip(&session, 1, 0, 0);
        assert_eq!(launcher.pending_count(), 1);

        // Solo the kick: the lead's pending should clear.
        apply_command(
            Command::ToggleSolo { track: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(session.tracks[0].solo);
        assert_eq!(launcher.pending_count(), 0);

        // Un-solo brings the system back to no-solo (suppression off).
        apply_command(
            Command::ToggleSolo { track: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(!session.tracks[0].solo);
    }

    #[test]
    fn toggle_arm_flips_bit() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        assert!(!session.tracks[0].armed);
        apply_command(
            Command::ToggleArm { track: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(session.tracks[0].armed);
        apply_command(
            Command::ToggleArm { track: 0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(!session.tracks[0].armed);
    }

    #[test]
    fn set_track_flags_are_absolute_and_idempotent() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        for command in [
            Command::SetMute {
                track: 0,
                mute: true,
            },
            Command::SetMute {
                track: 0,
                mute: true,
            },
            Command::SetSolo {
                track: 0,
                solo: true,
            },
            Command::SetSolo {
                track: 0,
                solo: true,
            },
            Command::SetArm {
                track: 0,
                arm: true,
            },
            Command::SetArm {
                track: 0,
                arm: true,
            },
        ] {
            apply_command(
                command,
                &transport,
                &engine,
                &mut launcher,
                &mut session,
                None,
                &metrics,
            );
        }
        assert!(session.tracks[0].mute);
        assert!(session.tracks[0].solo);
        assert!(session.tracks[0].armed);
    }

    #[test]
    fn set_volume_updates_track_and_sends_cc7() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let mut s = synth();
        apply_command(
            Command::SetVolume { track: 0, db: -3.0 },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        assert!((session.tracks[0].volume_db - -3.0).abs() < f32::EPSILON);
    }

    #[test]
    fn set_pan_clamps_and_sends_cc10() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let mut s = synth();
        apply_command(
            Command::SetPan {
                track: 0,
                pan: -1.0,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        assert!((session.tracks[0].pan - -1.0).abs() < f32::EPSILON);
        // pan -1 => CC10 value 0.
        assert_eq!(pan_to_cc(-1.0), 0);
    }

    #[test]
    fn add_send_appends_slot() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        // Add a Send return track for the send target.
        let target_idx = session.add_track(Track::send_return("reverb"));
        apply_command(
            Command::AddSend {
                track: 0,
                target: target_idx,
                amount_db: -6.0,
                mode: SendMode::Post,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(session.tracks[0].sends.len(), 1);
        let slot = &session.tracks[0].sends[0];
        assert_eq!(slot.target, target_idx);
        assert!((slot.amount_db - -6.0).abs() < f32::EPSILON);
        assert_eq!(slot.mode, SendMode::Post);
        assert!(slot.enabled);
    }

    #[test]
    fn add_send_rejects_self_route() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        apply_command(
            Command::AddSend {
                track: 0,
                target: 0,
                amount_db: 0.0,
                mode: SendMode::Post,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(session.tracks[0].sends.is_empty());
    }

    #[test]
    fn add_send_rejects_non_send_target() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        // Target = lead (a MIDI track, not a Send).
        assert_eq!(session.tracks[1].kind, TrackKind::Midi);
        apply_command(
            Command::AddSend {
                track: 0,
                target: 1,
                amount_db: 0.0,
                mode: SendMode::Post,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(session.tracks[0].sends.is_empty());
    }

    #[test]
    fn remove_send_shrinks_list() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let target = session.add_track(Track::send_return("reverb"));
        session.tracks[0]
            .sends
            .push(SendSlot::new(target, -6.0, SendMode::Post));
        assert_eq!(session.tracks[0].sends.len(), 1);
        apply_command(
            Command::RemoveSend {
                track: 0,
                send_index: 0,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(session.tracks[0].sends.is_empty());
    }

    #[test]
    fn set_send_amount_updates_slot() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let target = session.add_track(Track::send_return("reverb"));
        session.tracks[0]
            .sends
            .push(SendSlot::new(target, -6.0, SendMode::Post));
        apply_command(
            Command::SetSendAmount {
                track: 0,
                send_index: 0,
                amount_db: -12.0,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!((session.tracks[0].sends[0].amount_db - -12.0).abs() < f32::EPSILON);
    }

    #[test]
    fn set_send_mode_updates_slot() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let target = session.add_track(Track::send_return("reverb"));
        session.tracks[0]
            .sends
            .push(SendSlot::new(target, -6.0, SendMode::Post));
        apply_command(
            Command::SetSendMode {
                track: 0,
                send_index: 0,
                mode: SendMode::Pre,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert_eq!(session.tracks[0].sends[0].mode, SendMode::Pre);
    }

    #[test]
    fn set_send_enabled_toggles_slot() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let target = session.add_track(Track::send_return("reverb"));
        session.tracks[0]
            .sends
            .push(SendSlot::new(target, -6.0, SendMode::Post));
        assert!(session.tracks[0].sends[0].enabled);
        apply_command(
            Command::SetSendEnabled {
                track: 0,
                send_index: 0,
                enabled: false,
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        assert!(!session.tracks[0].sends[0].enabled);
    }

    #[test]
    fn set_synth_program_assigns_preset() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let mut s = synth();
        apply_command(
            Command::SetSynthProgram {
                channel: 0,
                preset: "epiano".into(),
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        // Whatever preset name is now active, it must not be silently
        // ignored: either it matches the requested name or it falls
        // back to "default" for an unknown key.
        let name = s.program_name(0).to_owned();
        assert!(name == "epiano" || name == "default");

        // Unknown preset falls back to "default".
        apply_command(
            Command::SetSynthProgram {
                channel: 1,
                preset: "definitely-not-a-preset".into(),
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut s),
            &metrics,
        );
        assert_eq!(s.program_name(1), "default");
    }

    #[test]
    fn set_synth_tuning_assigns_resolved_table() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let mut synth = synth();
        apply_command(
            Command::SetSynthTuning {
                channel: 0,
                tuning: Some(Arc::new(TuningTable::edo(24))),
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            Some(&mut synth),
            &metrics,
        );
        assert_eq!(synth.channel_tuning(0).unwrap().cents.len(), 24);
    }

    #[test]
    fn fire_cue_schedules_pattern_when_cue_exists() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        let cue_pattern =
            Pattern::from_events([MidiEvent::new(0, 240, 72, 110, 0).unwrap()], "boop");
        session.cues.insert("hit".into(), cue_pattern);
        transport.play();

        apply_command(
            Command::FireCue { name: "hit".into() },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );

        // Pump a block; the cue pattern's NoteOn should be in the
        // dispatched batch (destination defaults to synth:default).
        let batch = engine.pump_block(48_000);
        assert!(
            batch
                .iter()
                .any(|e| matches!(e.event, SchedEvent::NoteOn { key: 72, .. })),
            "expected NoteOn for cue pattern, got {:?}",
            batch.iter().map(|e| &e.event).collect::<Vec<_>>()
        );
    }

    #[test]
    fn fire_cue_unknown_name_is_noop() {
        let (transport, engine, mut launcher, metrics) = rig();
        let mut session = two_track_session();
        transport.play();
        apply_command(
            Command::FireCue {
                name: "missing".into(),
            },
            &transport,
            &engine,
            &mut launcher,
            &mut session,
            None,
            &metrics,
        );
        let batch = engine.pump_block(48_000);
        assert!(batch.is_empty());
    }

    #[test]
    fn live_start_requires_an_application_loaded_audio_profile() {
        let error = match LiveRuntime::start(two_track_session(), &RuntimeOptions::default()) {
            Ok(runtime) => {
                runtime.shutdown();
                panic!("live runtime unexpectedly started without an audio profile")
            }
            Err(error) => error,
        };
        assert!(matches!(error, RuntimeError::AudioProfileRequired));
    }

    #[test]
    fn session_source_intent_requires_stereo_output_and_armed_input() {
        let mut session = two_track_session();
        let intent = derive_audio_source_intent(&session);
        assert_eq!(intent.minimum_output_channels, 2);
        assert_eq!(intent.minimum_input_channels, 1);
        assert!(!intent.require_input);

        session.tracks[0].armed = true;
        assert!(derive_audio_source_intent(&session).require_input);
    }

    #[test]
    fn exact_reopen_rejects_an_application_loaded_field_change() {
        fn resolved<T>(value: T, field: &str) -> neume_rt::ResolvedAudioField<T> {
            neume_rt::ResolvedAudioField {
                value,
                source: neume_rt::AudioFieldSource::Profile {
                    profile: "studio".to_owned(),
                    field: field.to_owned(),
                },
            }
        }
        let stream = neume_rt::ResolvedAudioStreamRequest {
            device: resolved(
                neume_rt::AudioDeviceIdentity {
                    backend: "test".to_owned(),
                    backend_device_id: "main".to_owned(),
                },
                "output.device",
            ),
            sample_rate_hz: resolved(48_000, "output.sample_rate_hz"),
            buffer_frames: resolved(256, "output.buffer_frames"),
            sample_format: resolved(neume_rt::AudioSampleFormat::F32, "output.sample_format"),
            channels: resolved(2, "output.channels"),
            minimum_channels: neume_rt::ResolvedAudioField {
                value: 2,
                source: neume_rt::AudioFieldSource::SourceIntent {
                    field: "minimum_output_channels".to_owned(),
                },
            },
            roles: resolved(Vec::new(), "output.roles"),
        };
        let fallback = neume_rt::AudioFallbackPolicy {
            device: neume_rt::AudioDeviceFallback::Reject,
            sample_rate: neume_rt::SampleRateFallback::Reject,
            buffer_size: neume_rt::BufferSizeFallback::Reject,
            sample_format: neume_rt::SampleFormatFallback::Reject,
            channels: neume_rt::ChannelFallback::Reject,
            input: neume_rt::AudioInputFallback::Reject,
        };
        let previous = neume_rt::ResolvedAudioRequest {
            output: stream,
            input: None,
            clock: resolved(None, "clock"),
            fallback: resolved(fallback, "fallback"),
        };
        let mut refreshed = previous.clone();
        refreshed.output.sample_rate_hz.value = 44_100;
        assert!(matches!(
            ensure_same_reopen_request(&previous, &refreshed),
            Err(AudioProfileError::InvalidField { field, .. })
                if field == "reopen.output.sample_rate_hz"
        ));
    }

    #[test]
    fn play_nudge_is_one_atomic_bounded_queue_entry() {
        let (tx, rx) = command_channel(1);
        assert!(try_admit_nudge(&tx, || false, Command::Play));
        assert!(matches!(
            rx.try_recv(),
            Ok(SequencedCommand {
                command: Command::Play,
                ..
            })
        ));
        assert!(rx.try_recv().is_err());

        assert!(try_admit_nudge(&tx, || false, Command::Stop));
        assert!(!try_admit_nudge(&tx, || false, Command::Play));
        assert!(matches!(
            rx.try_recv(),
            Ok(SequencedCommand {
                command: Command::Stop,
                ..
            })
        ));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn recovery_cutoff_rejects_nudge_reserved_before_check_but_inserted_after_drain() {
        let (shutdown, teardown_handle, teardown_tx) = spawn_teardown_thread();
        let (tx, rx) = command_channel(8);
        let deps = teardown_deps(rx, tx.clone(), teardown_tx);
        let mut world = empty_world();
        let mut out = vec![0.0_f32; 512];
        let window = BlockWindow {
            start_tick: 0,
            end_tick: 0,
            frames: 256,
            count_in_elapsed: 0,
            count_in_frames: 0,
        };

        assert!(try_admit_nudge(
            &tx,
            || {
                assert_eq!(tx.admission.last_reserved(), 1);
                assert_eq!(tx.admission.begin_replacement_callback(), 2);
                audio_tick(&mut world, &deps, &mut out, window);
                false
            },
            Command::Play,
        ));
        assert!(!deps.transport.is_playing());

        audio_tick(&mut world, &deps, &mut out, window);
        assert!(!deps.transport.is_playing());
        assert_eq!(tx.admission.take_discarded_before_report(), 1);

        assert!(try_admit_nudge(&tx, || false, Command::Play));
        audio_tick(&mut world, &deps, &mut out, window);
        assert!(deps.transport.is_playing());

        shutdown.store(true, Ordering::Release);
        teardown_handle
            .join()
            .expect("teardown thread joins cleanly");
    }

    #[test]
    fn runtime_diagnostic_authority_is_bounded_and_reports_overflow() {
        let authority = RuntimeDiagnosticAuthority::new();
        for track_index in 0..=RUNTIME_DIAGNOSTIC_CAPACITY {
            authority.record_control(RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::NoWindowManager,
                track_index,
                plugin_generation: 7,
                window_id: None,
            });
        }

        let health = authority.health();
        assert_eq!(health.pending, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(health.capacity, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(health.overflowed_total, 1);

        let batch = authority.drain();
        assert_eq!(batch.records.len(), RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(batch.capacity, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(batch.pending_before_drain, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(batch.overflowed_since_last_drain, 1);
        assert_eq!(batch.coalesced_since_last_drain, 0);
        assert_eq!(batch.overflowed_total, 1);
        assert_eq!(batch.coalesced_total, 0);
        assert_eq!(authority.health().pending, 0);

        let second = authority.drain();
        assert_eq!(second.capacity, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(second.pending_before_drain, 0);
        assert_eq!(second.overflowed_since_last_drain, 0);
        assert_eq!(second.coalesced_since_last_drain, 0);
        assert_eq!(second.overflowed_total, 1);
        assert_eq!(second.coalesced_total, 0);
    }

    #[test]
    fn diagnostic_batch_retains_increments_after_an_earlier_health_snapshot() {
        let authority = RuntimeDiagnosticAuthority::new();
        let earlier_health = authority.health();
        assert_eq!(earlier_health.overflowed_total, 0);
        assert_eq!(earlier_health.coalesced_total, 0);

        for track_index in 0..RUNTIME_DIAGNOSTIC_CAPACITY {
            authority.record_control(RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::NoWindowManager,
                track_index,
                plugin_generation: 3,
                window_id: None,
            });
        }
        authority.record_plugin_callback(RuntimePluginFailure::Process, 9, 4, None);
        authority.record_plugin_callback(RuntimePluginFailure::Process, 9, 4, None);

        let batch = authority.drain();
        assert_eq!(batch.capacity, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(batch.pending_before_drain, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(batch.records.len(), RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(batch.overflowed_since_last_drain, 1);
        assert_eq!(batch.coalesced_since_last_drain, 1);
        assert_eq!(batch.overflowed_total, 1);
        assert_eq!(batch.coalesced_total, 1);
    }

    #[test]
    fn callback_diagnostics_coalesce_until_the_single_drain() {
        let authority = RuntimeDiagnosticAuthority::new();
        for parameter_id in 0..64 {
            authority.record_plugin_callback(
                RuntimePluginFailure::ParameterDelivery,
                3,
                11,
                Some(parameter_id),
            );
        }

        let health = authority.health();
        assert_eq!(health.pending, 1);
        assert_eq!(health.coalesced_total, 63);
        let batch = authority.drain();
        assert_eq!(batch.records.len(), 1);
        assert_eq!(batch.capacity, RUNTIME_DIAGNOSTIC_CAPACITY);
        assert_eq!(batch.pending_before_drain, 1);
        assert_eq!(batch.coalesced_since_last_drain, 63);
        assert_eq!(batch.coalesced_total, 63);
        assert!(matches!(
            batch.records[0].diagnostic,
            RuntimeDiagnostic::PluginCallback {
                failure: RuntimePluginFailure::ParameterDelivery,
                track_index: 3,
                plugin_generation: 11,
                parameter_id: Some(0),
            }
        ));

        authority.record_plugin_callback(RuntimePluginFailure::ParameterDelivery, 3, 12, Some(99));
        let next = authority.drain();
        assert_eq!(next.records.len(), 1);
        assert!(next.records[0].sequence > batch.records[0].sequence);
    }

    #[test]
    fn callback_diagnostic_recording_uses_only_fixed_nonblocking_storage() {
        let source = include_str!("runtime.rs");
        let callback_path = source
            .split("    fn record_plugin_callback(")
            .nth(1)
            .expect("callback diagnostic recorder exists")
            .split("    fn health(")
            .next()
            .expect("diagnostic health method follows recorder");
        assert!(callback_path.contains(".try_send("));
        for forbidden in ["Vec::", "String::", "format!(", ".lock(", ".send("] {
            assert!(
                !callback_path.contains(forbidden),
                "callback diagnostic recorder contains `{forbidden}`"
            );
        }
    }

    #[test]
    fn production_runtime_has_no_raw_stderr_and_callback_has_no_set_param() {
        let source = include_str!("runtime.rs");
        let production = source
            .split("#[cfg(test)]\nmod tests")
            .next()
            .expect("production source precedes the test module");
        assert!(!production.contains(concat!("eprint", "ln!(")));
        assert!(!production.contains(concat!("eprint", "!(")));

        let callback = production
            .split("fn audio_tick(")
            .nth(1)
            .expect("audio callback exists")
            .split("fn build_runtime_tempo_map(")
            .next()
            .expect("tempo-map helper follows callback");
        assert!(!callback.contains(".set_param("));
        assert!(callback.contains("PluginEvent::ParamValue"));
    }

    // ---- Must-deliver command channel (LIVE-05) ----

    /// A dead stream is refused before any enqueue: the caller gets
    /// `StreamDead`, not a silent no-op, and no command lands in the
    /// channel.
    #[test]
    fn deliver_command_reports_stream_dead() {
        let (tx, rx) = command_channel(4);
        let result = deliver_command(
            &tx,
            || true,
            std::time::Duration::from_millis(10),
            Command::Stop,
        );
        assert_eq!(result, Err(DeliveryError::StreamDead));
        assert!(rx.try_recv().is_err(), "no command should be enqueued");
    }

    #[test]
    fn prepared_owner_cancellation_only_transitions_a_pending_receipt() {
        let receipt = SessionLoadReceiptInner {
            status: AtomicU8::new(SessionLoadStatus::Pending as u8),
            expected_revision: 7,
            committed_revision: AtomicU64::new(0),
            committed_tick: AtomicI64::new(0),
            report: Arc::new(SessionLoadReport::default()),
        };
        receipt.cancel_if_pending();
        assert_eq!(
            receipt.status.load(Ordering::Acquire),
            SessionLoadStatus::Cancelled as u8
        );

        for terminal in [
            SessionLoadStatus::Committed,
            SessionLoadStatus::Stale,
            SessionLoadStatus::ScheduleGenerationExhausted,
            SessionLoadStatus::AdmissionChannelFull,
            SessionLoadStatus::AdmissionStreamDead,
        ] {
            receipt.status.store(terminal as u8, Ordering::Release);
            receipt.cancel_if_pending();
            assert_eq!(receipt.status.load(Ordering::Acquire), terminal as u8);
        }
    }

    /// A healthy, non-full channel delivers immediately.
    #[test]
    fn deliver_command_delivers_into_open_channel() {
        let (tx, rx) = command_channel(4);
        let result = deliver_command(
            &tx,
            || false,
            std::time::Duration::from_millis(10),
            Command::Stop,
        );
        assert_eq!(result, Ok(()));
        assert!(matches!(
            rx.try_recv(),
            Ok(SequencedCommand {
                command: Command::Stop,
                ..
            })
        ));
    }

    #[test]
    fn recovery_cutoff_rejects_must_deliver_reserved_before_check_but_inserted_after_drain() {
        let (shutdown, teardown_handle, teardown_tx) = spawn_teardown_thread();
        let (tx, rx) = command_channel(8);
        let deps = teardown_deps(rx, tx.clone(), teardown_tx);
        let mut world = empty_world();
        let mut out = vec![0.0_f32; 512];
        let window = BlockWindow {
            start_tick: 0,
            end_tick: 0,
            frames: 256,
            count_in_elapsed: 0,
            count_in_frames: 0,
        };

        let result = deliver_command(
            &tx,
            || {
                assert_eq!(tx.admission.last_reserved(), 1);
                assert_eq!(tx.admission.begin_replacement_callback(), 2);
                audio_tick(&mut world, &deps, &mut out, window);
                false
            },
            std::time::Duration::from_millis(10),
            Command::Play,
        );
        assert_eq!(result, Ok(()));
        assert!(!deps.transport.is_playing());

        audio_tick(&mut world, &deps, &mut out, window);
        assert!(!deps.transport.is_playing());
        assert_eq!(tx.admission.take_discarded_before_report(), 1);

        shutdown.store(true, Ordering::Release);
        teardown_handle
            .join()
            .expect("teardown thread joins cleanly");
    }

    /// A channel that stays saturated past the deadline surfaces
    /// `ChannelFull` rather than dropping the command silently. The
    /// receiver is held so the channel is not disconnected.
    #[test]
    fn deliver_command_reports_channel_full() {
        let (tx, _rx) = command_channel(1);
        tx.try_send(Command::Stop).unwrap(); // fill the single slot
        let result = deliver_command(
            &tx,
            || false,
            std::time::Duration::from_millis(20),
            Command::Play,
        );
        assert_eq!(result, Err(DeliveryError::ChannelFull));
    }

    /// A disconnected channel (every receiver dropped) is treated as a
    /// dead stream: nothing will ever drain it.
    #[test]
    fn deliver_command_disconnected_is_stream_dead() {
        let (tx, rx) = command_channel(1);
        drop(rx);
        let result = deliver_command(
            &tx,
            || false,
            std::time::Duration::from_millis(10),
            Command::Stop,
        );
        assert_eq!(result, Err(DeliveryError::StreamDead));
    }

    /// When the forward command cannot be delivered (dead stream),
    /// `push_command_undoable` records no inverse, so the undo manager
    /// never holds an inverse for a command that never took effect.
    /// Gated on a real output device; skipped cleanly when none opens.
    #[test]
    fn push_command_undoable_on_dead_stream_records_no_inverse() {
        let session = two_track_session();
        let opts = RuntimeOptions::default();
        let Ok(rt) = LiveRuntime::start(session, &opts) else {
            eprintln!("skipping dead-stream undo test: no audio device available");
            return;
        };
        rt.simulate_stream_failure();
        let recorded =
            rt.push_command_undoable(UndoableCommand::SetVolume { track: 0, db: -6.0 }, "vol");
        assert!(!recorded, "delivery failed, so nothing may be recorded");
        let (done_len, _redo_len, _cap) = rt.undo_stats();
        assert_eq!(done_len, 0, "no inverse must be recorded on a dead stream");
    }

    // ---- Plugin-command dispatch coverage ----

    use crate::param_runtime::LfoShape;
    use neume_rt::plugin_host::{
        ParamValueCache, PluginEvent, PluginHost, PluginHostError, PluginParam, PluginParamFlags,
    };

    /// In-process plugin host used to validate
    /// [`apply_plugin_command`]. `set_param` records the most recent
    /// `(id, value)` so the test can assert the audio thread reached
    /// the host. It also maintains a lock-free value cache like the
    /// real hosts, so snapshot reads exercise the cache-override path.
    struct PluginHostFake {
        params: Vec<PluginParam>,
        last_set: Option<(u32, f32)>,
        param_cache: Arc<ParamValueCache>,
        fail_process: bool,
        fail_close: bool,
    }

    impl PluginHostFake {
        fn new() -> Self {
            let params = vec![
                PluginParam {
                    id: 1,
                    name: "cutoff".into(),
                    min: 0.0,
                    max: 1.0,
                    default: 0.5,
                    value: 0.5,
                    flags: PluginParamFlags {
                        is_automatable: true,
                        ..Default::default()
                    },
                },
                PluginParam {
                    id: 2,
                    name: "resonance".into(),
                    min: 0.0,
                    max: 1.0,
                    default: 0.2,
                    value: 0.2,
                    flags: PluginParamFlags {
                        is_automatable: true,
                        ..Default::default()
                    },
                },
            ];
            let param_cache =
                Arc::new(ParamValueCache::new(params.iter().map(|p| (p.id, p.value))));
            Self {
                params,
                last_set: None,
                param_cache,
                fail_process: false,
                fail_close: false,
            }
        }
    }

    impl PluginHost for PluginHostFake {
        fn activate(&mut self, _sr: f32, _block: usize) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn process(
            &mut self,
            _input: &[f32],
            output: &mut [f32],
            events: &[PluginEvent],
        ) -> Result<(), PluginHostError> {
            if self.fail_process {
                return Err(PluginHostError::NotActivated);
            }
            for s in output {
                *s = 0.0;
            }
            for ev in events {
                if let PluginEvent::ParamValue { id, value, .. } = *ev
                    && let Some(p) = self.params.iter_mut().find(|p| p.id == id)
                {
                    p.value = value.clamp(p.min, p.max);
                    self.param_cache.store(id, p.value);
                }
            }
            Ok(())
        }
        fn deactivate(&mut self) {}
        fn params(&self) -> Vec<PluginParam> {
            self.params.clone()
        }
        fn set_param(&mut self, id: u32, value: f32) -> Result<(), PluginHostError> {
            for p in &mut self.params {
                if p.id == id {
                    p.value = value.clamp(p.min, p.max);
                    self.last_set = Some((id, p.value));
                    self.param_cache.store(id, p.value);
                    return Ok(());
                }
            }
            Err(PluginHostError::HostFailure(format!("unknown {id}")))
        }
        fn get_param(&self, id: u32) -> Option<f32> {
            self.params.iter().find(|p| p.id == id).map(|p| p.value)
        }
        fn param_value_cache(&self) -> Option<Arc<ParamValueCache>> {
            Some(self.param_cache.clone())
        }
        fn lookup_param_id(&self, name: &str) -> Option<u32> {
            self.params.iter().find(|p| p.name == name).map(|p| p.id)
        }
        fn plugin_name(&self) -> &'static str {
            "fake"
        }
        fn plugin_vendor(&self) -> &'static str {
            "neume-tests"
        }
        fn close_gui(&mut self) -> Result<(), PluginHostError> {
            if self.fail_close {
                Err(PluginHostError::NotActivated)
            } else {
                Ok(())
            }
        }
    }

    struct LifecycleCountHost {
        active: Arc<AtomicBool>,
        deactivations: Arc<AtomicUsize>,
    }

    impl PluginHost for LifecycleCountHost {
        fn activate(&mut self, _sr: f32, _block: usize) -> Result<(), PluginHostError> {
            self.active.store(true, Ordering::Release);
            Ok(())
        }

        fn process(
            &mut self,
            _input: &[f32],
            output: &mut [f32],
            _events: &[PluginEvent],
        ) -> Result<(), PluginHostError> {
            output.fill(0.0);
            Ok(())
        }

        fn deactivate(&mut self) {
            if self.active.swap(false, Ordering::AcqRel) {
                self.deactivations.fetch_add(1, Ordering::AcqRel);
            }
        }

        fn params(&self) -> Vec<PluginParam> {
            Vec::new()
        }

        fn set_param(&mut self, id: u32, _value: f32) -> Result<(), PluginHostError> {
            Err(PluginHostError::HostFailure(format!("unknown {id}")))
        }

        fn get_param(&self, _id: u32) -> Option<f32> {
            None
        }

        fn lookup_param_id(&self, _name: &str) -> Option<u32> {
            None
        }

        fn plugin_name(&self) -> &'static str {
            "lifecycle-count"
        }

        fn plugin_vendor(&self) -> &'static str {
            "neume-tests"
        }
    }

    fn plugins_with_one_host() -> LivePlugins {
        let mut plugins = LivePlugins::empty_for(1);
        plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
        plugins
    }

    /// Test host whose `open_gui` blocks until the test releases it,
    /// recording that it was entered. Used to prove the audio callback
    /// keeps advancing while an editor is opening.
    struct SleepingGuiHost {
        entered: Arc<AtomicBool>,
        opened: Arc<AtomicBool>,
        release_rx: Receiver<()>,
        control_thread: std::thread::ThreadId,
        gui_thread: Option<std::thread::ThreadId>,
    }

    impl PluginHost for SleepingGuiHost {
        fn activate(&mut self, _sr: f32, _block: usize) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn process(
            &mut self,
            _input: &[f32],
            output: &mut [f32],
            _events: &[PluginEvent],
        ) -> Result<(), PluginHostError> {
            for s in output {
                *s = 0.0;
            }
            Ok(())
        }
        fn deactivate(&mut self) {}
        fn params(&self) -> Vec<PluginParam> {
            Vec::new()
        }
        fn set_param(&mut self, id: u32, _value: f32) -> Result<(), PluginHostError> {
            Err(PluginHostError::HostFailure(format!("unknown {id}")))
        }
        fn get_param(&self, _id: u32) -> Option<f32> {
            None
        }
        fn lookup_param_id(&self, _name: &str) -> Option<u32> {
            None
        }
        fn plugin_name(&self) -> &'static str {
            "sleepy"
        }
        fn plugin_vendor(&self) -> &'static str {
            "neume-tests"
        }
        fn has_gui(&self) -> bool {
            true
        }
        fn prepare_gui(&mut self) -> Result<Option<(u32, u32)>, PluginHostError> {
            let current = std::thread::current().id();
            assert_ne!(current, self.control_thread);
            self.gui_thread = Some(current);
            Ok(Some((1024, 720)))
        }
        fn open_gui(
            &mut self,
            _parent: neume_rt::PluginWindowHandle,
        ) -> Result<(), PluginHostError> {
            assert_eq!(self.gui_thread, Some(std::thread::current().id()));
            self.entered.store(true, Ordering::Release);
            // Block (with NO audio-world lock held) until the test releases
            // us, standing in for a slow real-plugin editor creation.
            let _ = self.release_rx.recv();
            self.opened.store(true, Ordering::Release);
            Ok(())
        }
        fn gui_is_open(&self) -> bool {
            self.opened.load(Ordering::Acquire)
        }
        fn close_gui(&mut self) -> Result<(), PluginHostError> {
            assert_eq!(self.gui_thread, Some(std::thread::current().id()));
            self.opened.store(false, Ordering::Release);
            self.gui_thread = None;
            Ok(())
        }
    }

    /// Build an `AudioDeps` wired to a real teardown thread's sender and a
    /// caller-supplied command receiver, for driving `audio_tick` swaps.
    fn teardown_deps(
        cmd_rx: Receiver<SequencedCommand>,
        cmd_tx_self: CommandSender,
        teardown_tx: Sender<TeardownItem>,
    ) -> AudioDeps {
        let (rec_tx, _rec_rx) = bounded::<FinishedRecording>(8);
        AudioDeps {
            transport: Transport::new(),
            pulse: Arc::new(PulseClock::new(Transport::new())),
            engine: Arc::new(Engine::new(Transport::new())),
            metrics: Arc::new(Metrics::new()),
            cmd_rx,
            cmd_tx_self,
            rec_tx,
            enable_synth: false,
            external_midi_open: false,
            midi_inputs: Arc::new(MidiInputs::new()),
            window_handle: None,
            world: None,
            world_snapshot: Arc::new(WorldSnapshotCell::from_pointee(WorldSnapshot::default())),
            teardown_tx,
        }
    }

    /// Test host that records every `Cc` event it receives in `process`,
    /// so the MIDI-panic test can prove the runtime injected the soft
    /// all-notes-off (CC#123) into the plugin's event queue.
    struct CcRecordingHost {
        ccs: Arc<Mutex<Vec<(u8, u8, u8)>>>,
    }

    impl PluginHost for CcRecordingHost {
        fn activate(&mut self, _sr: f32, _block: usize) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn process(
            &mut self,
            _input: &[f32],
            output: &mut [f32],
            events: &[PluginEvent],
        ) -> Result<(), PluginHostError> {
            for s in output {
                *s = 0.0;
            }
            for ev in events {
                if let PluginEvent::Cc {
                    channel, cc, value, ..
                } = *ev
                {
                    self.ccs.lock().unwrap().push((channel, cc, value));
                }
            }
            Ok(())
        }
        fn deactivate(&mut self) {}
        fn params(&self) -> Vec<PluginParam> {
            Vec::new()
        }
        fn set_param(&mut self, id: u32, _value: f32) -> Result<(), PluginHostError> {
            Err(PluginHostError::HostFailure(format!("unknown {id}")))
        }
        fn get_param(&self, _id: u32) -> Option<f32> {
            None
        }
        fn lookup_param_id(&self, _name: &str) -> Option<u32> {
            None
        }
        fn plugin_name(&self) -> &'static str {
            "cc-recorder"
        }
        fn plugin_vendor(&self) -> &'static str {
            "neume-tests"
        }
    }

    #[test]
    fn midi_panic_silences_synth_and_plugins_without_stopping_transport() {
        let (shutdown, teardown_handle, teardown_tx) = spawn_teardown_thread();
        let (cmd_tx, cmd_rx) = command_channel(8);
        let deps = teardown_deps(cmd_rx, cmd_tx.clone(), teardown_tx);
        deps.transport.set_sample_rate(48_000);
        deps.transport.play();

        // A one-track session with a plugin instrument so the plugin path
        // is live and the soft all-notes-off has somewhere to land.
        let ccs = Arc::new(Mutex::new(Vec::new()));
        let mut world = empty_world();
        world.session = Session::new("panic");
        world.session.add_track(Track::midi("inst", 0));
        // Force a mixdown rebuild for the freshly-populated session so the
        // built-in synth renders on the first block.
        world.mixdown_sample_rate = 0.0;
        world.plugins = LivePlugins::empty_for(1);
        world.plugins.instruments[0] = Some(Box::new(CcRecordingHost { ccs: ccs.clone() }));
        // A held synth note that only falls silent if all_notes_off runs:
        // a sustained voice never releases on its own.
        let mut held = DefaultSynth::new(48_000.0);
        held.note_on(0, 60, 100, 0);
        world.synth_opt = Some(held);

        // The empty-world mixdown is built for a 256-frame block, so keep
        // each render window within that bound.
        let mut out = vec![0.0_f32; 512];
        let window = |frames| BlockWindow {
            start_tick: 0,
            end_tick: 0,
            frames,
            count_in_elapsed: 0,
            count_in_frames: 0,
        };

        // Prime one block so the synth voice is sounding.
        audio_tick(&mut world, &deps, &mut out, window(256));
        assert!(
            world.synth_opt.as_ref().unwrap().voice_count() >= 1,
            "the note should still be sounding before the panic"
        );
        assert!(deps.transport.is_playing());

        // Fire the panic and run one block.
        cmd_tx.try_send(Command::MidiPanic).unwrap();
        audio_tick(&mut world, &deps, &mut out, window(256));

        // The transport keeps rolling: MidiPanic never stops it.
        assert!(
            deps.transport.is_playing(),
            "MIDI panic must not stop the transport"
        );
        // The plugin instrument received the soft all-notes-off (CC#123).
        assert!(
            ccs.lock().unwrap().iter().any(|(_, cc, _)| *cc == 123),
            "plugin instrument must receive CC#123 (all notes off)"
        );

        // The synth's held voice releases and falls to zero. Only
        // all_notes_off moves a sustained voice into its release phase, so
        // reaching a silent voice pool proves the handler called it.
        let mut settled = false;
        for _ in 0..400 {
            audio_tick(&mut world, &deps, &mut out, window(256));
            if world.synth_opt.as_ref().unwrap().voice_count() == 0 {
                settled = true;
                break;
            }
        }
        assert!(settled, "all_notes_off must release the held synth voice");
        assert!(
            deps.transport.is_playing(),
            "the transport is still rolling after the release completes"
        );

        shutdown.store(true, Ordering::Release);
        teardown_handle
            .join()
            .expect("teardown thread joins cleanly");
    }

    #[test]
    fn open_plugin_gui_does_not_block_audio_callback() {
        let entered = Arc::new(AtomicBool::new(false));
        let opened = Arc::new(AtomicBool::new(false));
        let (release_tx, release_rx) = bounded::<()>(1);
        let (attached_tx, attached_rx) = bounded::<()>(1);
        let (close_tx, close_rx) = bounded::<()>(1);

        let world = Arc::new(AudioWorldCell::new({
            let mut w = empty_world();
            w.mixdown_sample_rate = 0.0;
            w.plugins.instruments[0] = Some(Box::new(SleepingGuiHost {
                entered: entered.clone(),
                opened: opened.clone(),
                release_rx,
                control_thread: std::thread::current().id(),
                gui_thread: None,
            }));
            w
        }));

        let (win_tx, win_rx) = bounded::<WindowRequest>(4);
        let handle = neume_rt::WindowManagerHandle::for_sender(win_tx);
        let deps = deps_with_window_handle(Some(handle), Some(world.clone()));
        deps.transport.set_sample_rate(48_000);

        // Control-thread dispatch posts the window request.
        {
            let mut g = world.lock().unwrap();
            dispatch_open_plugin_gui(0, &mut g, &deps);
        }
        let (window_id, on_attach) = match win_rx.try_recv().expect("open request posted") {
            WindowRequest::OpenForHost { id, on_attach, .. } => (id, on_attach),
            other => panic!("unexpected request: {other:?}"),
        };

        // Run on_attach on a window-manager thread; open_gui blocks there.
        let entered_on_attach = entered.clone();
        let attach = std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            let parent = neume_rt::PluginWindowHandle::Cocoa(std::ptr::null_mut());
            #[cfg(target_os = "linux")]
            let parent = neume_rt::PluginWindowHandle::X11 {
                display: std::ptr::null_mut(),
                window: 0,
            };
            #[cfg(target_os = "windows")]
            let parent = neume_rt::PluginWindowHandle::Win32(std::ptr::null_mut());
            let detach = on_attach(Some(parent), &mut |size| {
                assert_eq!(size, (1024, 720));
                assert!(!entered_on_attach.load(Ordering::Acquire));
            })
            .expect("GUI attaches");
            attached_tx.send(()).expect("report attachment");
            close_rx.recv().expect("wait for window close request");
            detach().expect("GUI detaches on its opening thread");
        });

        // Drive audio blocks on a dedicated thread.
        let blocks = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let audio = {
            let world = world.clone();
            let deps = deps.clone();
            let blocks = blocks.clone();
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut out = vec![0.0_f32; 128];
                let window = BlockWindow {
                    start_tick: 0,
                    end_tick: 0,
                    frames: 64,
                    count_in_elapsed: 0,
                    count_in_frames: 0,
                };
                while !stop.load(Ordering::Acquire) {
                    {
                        let mut g = match world.lock() {
                            Ok(g) => g,
                            Err(p) => p.into_inner(),
                        };
                        audio_tick(&mut g, &deps, &mut out, window);
                    }
                    blocks.fetch_add(1, Ordering::Release);
                }
            })
        };

        // Wait until open_gui is running (host checked out, lock free).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !entered.load(Ordering::Acquire) {
            assert!(
                std::time::Instant::now() < deadline,
                "open_gui was never entered"
            );
            std::thread::yield_now();
        }

        // While open_gui blocks, the audio callback must keep advancing.
        let start = blocks.load(Ordering::Acquire);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while blocks.load(Ordering::Acquire) < start + 20 {
            if std::time::Instant::now() >= deadline {
                // Release to avoid leaking threads before failing.
                let _ = release_tx.send(());
                let _ = close_tx.send(());
                stop.store(true, Ordering::Release);
                let _ = audio.join();
                let _ = attach.join();
                panic!("audio callback stalled while a plugin GUI was opening");
            }
            std::thread::yield_now();
        }

        // Release open_gui; the host is checked back in and the GUI opens.
        release_tx.send(()).expect("release open_gui");
        attached_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("open_gui succeeded and host reinstated");

        stop.store(true, Ordering::Release);
        audio.join().expect("audio thread");

        {
            let mut guard = world.lock().unwrap();
            assert_eq!(guard.plugin_gui_windows.get(&0), Some(&window_id));
            dispatch_close_plugin_gui(0, &mut guard, &deps);
            assert_eq!(guard.plugin_gui_windows.get(&0), Some(&window_id));
        }
        assert!(opened.load(Ordering::Acquire), "the host GUI is open");
        assert!(matches!(
            win_rx.try_recv(),
            Ok(WindowRequest::Close { id }) if id == window_id
        ));
        close_tx.send(()).expect("dispatch close on window thread");
        attach.join().expect("window thread");
        assert!(!opened.load(Ordering::Acquire));
        assert!(!world.lock().unwrap().plugin_gui_windows.contains_key(&0));
        let diagnostics = deps.metrics.diagnostics.drain();
        assert!(diagnostics.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Attach,
                outcome: RuntimeGuiOutcome::Attached,
                track_index: 0,
                plugin_generation: 0,
                window_id: Some(id),
            } if id == window_id
        )));
    }

    #[test]
    fn set_plugin_param_writes_into_host() {
        let mut plugins = plugins_with_one_host();
        let handled = apply_plugin_command(
            Command::SetPluginParam {
                track_idx: 0,
                param_id: 1,
                value: 0.75,
            },
            &mut plugins,
        );
        assert!(handled);
        let host_params = plugins.instruments[0].as_ref().unwrap().params();
        let cutoff = host_params.iter().find(|p| p.id == 1).unwrap();
        assert!((cutoff.value - 0.75).abs() < 1e-6);
    }

    #[test]
    fn set_plugin_param_clamps_out_of_range_values() {
        let mut plugins = plugins_with_one_host();
        apply_plugin_command(
            Command::SetPluginParam {
                track_idx: 0,
                param_id: 1,
                value: 5.0,
            },
            &mut plugins,
        );
        let host_params = plugins.instruments[0].as_ref().unwrap().params();
        let cutoff = host_params.iter().find(|p| p.id == 1).unwrap();
        assert!((cutoff.value - 1.0).abs() < 1e-6);
    }

    #[test]
    fn set_plugin_param_is_noop_on_track_without_instrument() {
        let mut plugins = LivePlugins::empty_for(1);
        // No host installed; command must still be "handled" without
        // panicking.
        let handled = apply_plugin_command(
            Command::SetPluginParam {
                track_idx: 0,
                param_id: 1,
                value: 0.5,
            },
            &mut plugins,
        );
        assert!(handled);
    }

    #[test]
    fn set_plugin_param_mapping_adds_new_entry() {
        let mut plugins = plugins_with_one_host();
        assert!(plugins.param_mappings.is_empty());
        apply_plugin_command(
            Command::SetPluginParamMapping {
                track_idx: 0,
                param_id: 1,
                range: (0.0, 1.0),
                evaluator: Evaluator::Constant(0.5),
                host_name: "p".into(),
                param_name: "cutoff".into(),
            },
            &mut plugins,
        );
        assert_eq!(plugins.param_mappings.len(), 1);
        assert_eq!(plugins.param_mappings[0].track_idx, 0);
        assert_eq!(plugins.param_mappings[0].param_id, 1);
    }

    #[test]
    fn set_plugin_param_mapping_replaces_existing_entry() {
        let mut plugins = plugins_with_one_host();
        plugins.param_mappings.push(ParamMapping {
            track_idx: 0,
            param_id: 1,
            range: (0.0, 1.0),
            evaluator: Evaluator::Constant(0.1),
            host_name: "p".into(),
            param_name: "cutoff".into(),
        });
        apply_plugin_command(
            Command::SetPluginParamMapping {
                track_idx: 0,
                param_id: 1,
                range: (0.0, 1.0),
                evaluator: Evaluator::Lfo {
                    rate_hz: 2.0,
                    depth: 0.5,
                    center: 0.5,
                    shape: LfoShape::Sine,
                },
                host_name: "p".into(),
                param_name: "cutoff".into(),
            },
            &mut plugins,
        );
        assert_eq!(plugins.param_mappings.len(), 1);
        assert!(matches!(
            plugins.param_mappings[0].evaluator,
            Evaluator::Lfo { .. }
        ));
    }

    #[test]
    fn remove_plugin_param_mapping_drops_matching_entry() {
        let mut plugins = plugins_with_one_host();
        plugins.param_mappings.push(ParamMapping {
            track_idx: 0,
            param_id: 1,
            range: (0.0, 1.0),
            evaluator: Evaluator::Constant(0.1),
            host_name: "p".into(),
            param_name: "cutoff".into(),
        });
        plugins.param_mappings.push(ParamMapping {
            track_idx: 0,
            param_id: 2,
            range: (0.0, 1.0),
            evaluator: Evaluator::Constant(0.7),
            host_name: "p".into(),
            param_name: "resonance".into(),
        });
        apply_plugin_command(
            Command::RemovePluginParamMapping {
                track_idx: 0,
                param_id: 1,
            },
            &mut plugins,
        );
        assert_eq!(plugins.param_mappings.len(), 1);
        assert_eq!(plugins.param_mappings[0].param_id, 2);
    }

    #[test]
    fn apply_plugin_command_returns_false_for_non_plugin_variants() {
        let mut plugins = plugins_with_one_host();
        let handled = apply_plugin_command(Command::Play, &mut plugins);
        assert!(!handled);
    }

    // ---- MIDI input routing coverage ----

    #[test]
    fn route_matches_any_admits_channel_voice_messages_only() {
        use neume_dsl::ast::RouteFilter;
        assert!(route_matches(
            &MidiInputMessage::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100
            },
            None,
            &RouteFilter::Any,
        ));
        assert!(route_matches(
            &MidiInputMessage::Cc {
                channel: 0,
                cc: 1,
                value: 64
            },
            None,
            &RouteFilter::Any,
        ));
        // Real-time messages don't match `Any`.
        assert!(!route_matches(
            &MidiInputMessage::Clock,
            None,
            &RouteFilter::Any,
        ));
    }

    #[test]
    fn route_matches_note_filter_with_range_and_channel() {
        use neume_dsl::ast::RouteFilter;
        let filter = RouteFilter::Note {
            range: Some((36, 48)),
            channel: Some(2),
        };
        assert!(route_matches(
            &MidiInputMessage::NoteOn {
                channel: 1, // channel `2` source-side == 0-based 1
                key: 40,
                velocity: 100
            },
            None,
            &filter,
        ));
        // Out of key range.
        assert!(!route_matches(
            &MidiInputMessage::NoteOn {
                channel: 1,
                key: 60,
                velocity: 100
            },
            None,
            &filter,
        ));
        // Wrong channel.
        assert!(!route_matches(
            &MidiInputMessage::NoteOn {
                channel: 3,
                key: 40,
                velocity: 100
            },
            None,
            &filter,
        ));
        // CC under a note filter never matches.
        assert!(!route_matches(
            &MidiInputMessage::Cc {
                channel: 1,
                cc: 1,
                value: 0
            },
            None,
            &filter,
        ));
    }

    #[test]
    fn route_matches_cc_filter_with_specific_number_and_channel() {
        use neume_dsl::ast::RouteFilter;
        let filter = RouteFilter::Cc {
            number: 1,
            channel: Some(1),
        };
        assert!(route_matches(
            &MidiInputMessage::Cc {
                channel: 0,
                cc: 1,
                value: 64
            },
            None,
            &filter,
        ));
        // Wrong CC number.
        assert!(!route_matches(
            &MidiInputMessage::Cc {
                channel: 0,
                cc: 2,
                value: 64
            },
            None,
            &filter,
        ));
        // Note never matches a CC filter.
        assert!(!route_matches(
            &MidiInputMessage::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100
            },
            None,
            &filter,
        ));
    }

    #[test]
    fn route_source_channel_filter_drops_other_channels_before_route() {
        use neume_dsl::ast::RouteFilter;
        // Source filter says channel 1 (1-based, i.e. 0-based 0).
        let filter = RouteFilter::Any;
        // Message on channel 0 (1-based 1) is admitted.
        assert!(route_matches(
            &MidiInputMessage::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100
            },
            Some(1),
            &filter,
        ));
        // Message on channel 5 is dropped by the source filter.
        assert!(!route_matches(
            &MidiInputMessage::NoteOn {
                channel: 5,
                key: 60,
                velocity: 100
            },
            Some(1),
            &filter,
        ));
    }

    #[test]
    fn open_input_bundle_with_missing_port_returns_bundle_with_input_none_or_no_open_ports() {
        // CI hosts may not have a MIDI subsystem at all; we accept
        // either failure path. The bundle always carries the requested
        // port name so the UI can report it.
        let metrics = Metrics::new();
        let bundle = open_input_bundle(
            "keys",
            "NONEXISTENT_NEUME_TEST_PORT_xyz",
            Some(1),
            MidiInputEventClock::new(),
            &metrics,
        );
        assert_eq!(bundle.name, "keys");
        assert_eq!(bundle.requested_port, "NONEXISTENT_NEUME_TEST_PORT_xyz");
        assert_eq!(bundle.channel_filter, Some(1));
        if let Some(inp) = &bundle.input {
            assert!(inp.open_ports().is_empty());
        }
        let diagnostics = metrics.diagnostics.drain();
        assert_eq!(diagnostics.records.len(), 1);
        assert!(matches!(
            &diagnostics.records[0].diagnostic,
            RuntimeDiagnostic::EndpointDegraded {
                endpoint: RuntimeEndpointIdentity::MidiInput {
                    source,
                    requested_port,
                },
                fallback: RuntimeFallback::DropEvents,
                ..
            } if source == "keys" && requested_port == "NONEXISTENT_NEUME_TEST_PORT_xyz"
        ));
    }

    #[test]
    fn dispatch_routed_event_bus_emits_sched_event_on_engine() {
        use neume_dsl::ast::RouteTarget;
        let mut session = Session::new("t");
        let mut track = crate::track::Track::midi("lead", 0);
        track.output = "synth:lead".into();
        track.midi_channel = 4;
        session.add_track(track);

        let transport = Transport::new();
        transport.set_sample_rate(48_000);
        transport.set_bpm(120.0);
        transport.play();
        let engine = Engine::new(transport.clone());
        let mut launcher = Launcher::new();
        let plugin_snapshot = WorldSnapshot::default();
        let mut plugin_event_scratch = Vec::new();
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let (cmd_tx, _cmd_rx) = command_channel(8);

        // Drive the transport well past tick 0 so a routed event
        // scheduled at 0 would be stranded below the dispatch window.
        for _ in 0..8 {
            let _ = engine.pump_block(256);
        }
        let now = transport.tick();
        assert!(now > 0, "transport must have advanced past 0");

        dispatch_routed_event(
            None,
            &MidiInputMessage::NoteOn {
                channel: 0,
                key: 64,
                velocity: 110,
            },
            &RouteTarget::Bus {
                name: "lead".into(),
            },
            &session,
            &engine,
            &mut launcher,
            &plugin_snapshot,
            &mut plugin_event_scratch,
            &diagnostics,
            0,
            &cmd_tx,
            0,
        );

        // The routed event was scheduled at the current tick, so the
        // very next block's window `[now, ..)` drains it. Under the old
        // schedule-at-0 behavior this batch would be empty.
        let batch = engine.pump_block(256);
        assert_eq!(batch.len(), 1);
        match &batch[0].event {
            SchedEvent::NoteOn {
                channel,
                key,
                velocity,
                destination,
            } => {
                assert_eq!(*channel, 4);
                assert_eq!(*key, 64);
                assert_eq!(*velocity, 110);
                assert_eq!(destination, "synth:lead");
            }
            other => panic!("expected NoteOn, got {other:?}"),
        }
    }

    #[test]
    fn routed_plugin_parameter_uses_the_preallocated_event_pipeline() {
        use neume_dsl::ast::RouteTarget;

        let mut world = empty_world();
        world.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
        let snapshot = build_world_snapshot(&world);
        world.plugin_event_scratch[0].clear();
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let transport = Transport::new();
        let engine = Engine::new(transport);
        let mut launcher = Launcher::new();
        let (cmd_tx, _cmd_rx) = command_channel(1);

        dispatch_routed_event(
            None,
            &MidiInputMessage::Cc {
                channel: 0,
                cc: 74,
                value: 127,
            },
            &RouteTarget::Param {
                host: "track".to_owned(),
                name: "cutoff".to_owned(),
            },
            &world.session,
            &engine,
            &mut launcher,
            &snapshot,
            &mut world.plugin_event_scratch,
            &diagnostics,
            5,
            &cmd_tx,
            0,
        );

        assert!(matches!(
            world.plugin_event_scratch[0].as_slice(),
            [PluginEvent::ParamValue {
                id: 1,
                value,
                frame: 0,
            }] if (*value - 1.0).abs() < f32::EPSILON
        ));
        assert_eq!(diagnostics.health().pending, 0);
    }

    #[test]
    fn checked_midi_route_drives_built_in_delay_feedback() {
        for source in [
            include_str!("../../../examples/small/effects/checked_delay.neu"),
            include_str!("../../../examples/small/effects/open_delay.neu"),
        ] {
            let program = neume_dsl::parse(source).unwrap();
            let mut session = crate::from_program::from_program(&program, "checked delay").unwrap();
            let mut plugins = crate::live_plugins::from_program(&program, &mut session);
            validate_session_routes(&session, &plugins, &session.routes).unwrap();
            let snapshot = build_world_snapshot_from_plugins(&plugins);
            let mut scratch = prepare_audio_scratch(session.tracks.len(), 64, 64);
            let diagnostics = RuntimeDiagnosticAuthority::new();
            let engine = Engine::new(Transport::new());
            let mut launcher = Launcher::new();
            let (cmd_tx, _) = command_channel(1);
            let route = &session.routes[0];
            let mut state = 0;
            dispatch_routed_event(
                route.cc_map.as_deref().map(|table| (table, &mut state)),
                &MidiInputMessage::Cc {
                    channel: 0,
                    cc: 74,
                    value: 127,
                },
                &route.target,
                &session,
                &engine,
                &mut launcher,
                &snapshot,
                &mut scratch.plugin_event_scratch,
                &diagnostics,
                0,
                &cmd_tx,
                0,
            );
            let track = session
                .tracks
                .iter()
                .position(|track| track.name == "repeats")
                .unwrap();
            let delay = plugins.instruments[track].as_mut().unwrap();
            let id = delay.lookup_param_id("feedback").unwrap();
            let (min, max) = delay.param_range(id).unwrap();
            let expected = min + (95.0 / 127.0) * (max - min);
            let events = &scratch.plugin_event_scratch[track];
            assert_eq!(
                events,
                &[PluginEvent::ParamValue {
                    id,
                    value: expected,
                    frame: 0
                }]
            );
            let mut frames = [0.0; 64];
            delay.process(&[0.0; 64], &mut frames, events).unwrap();
            assert!((delay.get_param(id).unwrap() - expected).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn scoped_layers_route_two_midi_controls_to_the_same_delay() {
        assert_layered_delay_routes(
            include_str!("../../../examples/small/effects/layered_delay.neu"),
            [40, 40],
        );
    }

    #[test]
    fn masked_preview_layers_preserve_the_live_input_and_apply_the_trim() {
        assert_layered_delay_routes(
            include_str!("../../../examples/small/effects/masked_delay.neu"),
            [48, 56],
        );
    }

    #[test]
    fn higher_order_midi_override_restores_the_control_before_applying_the_limit() {
        assert_layered_delay_routes(
            include_str!("../../../examples/small/effects/override_delay.neu"),
            [48, 52],
        );
    }

    #[test]
    fn a_foreign_midi_mapping_drives_the_delay_through_the_prepared_native_route() {
        let source = include_str!("../../../examples/small/effects/foreign_delay.neu");
        let program = neume_dsl::parse(source).unwrap();
        let session =
            crate::from_program_with_scheduler(&program, "foreign MIDI", neume_standard::schedule)
                .unwrap();
        assert_prepared_delay_routes(&program, session, [30, 46]);
    }

    #[test]
    fn two_performance_knobs_launch_phrases_and_update_delay_parameters() {
        let program = neume_dsl::parse(include_str!(
            "../../../examples/small/performance/two_knob_phrases.neu"
        ))
        .unwrap();
        let mut session =
            crate::from_program_with_scheduler(&program, "two knobs", neume_standard::schedule)
                .unwrap();
        let plugins = crate::live_plugins::from_program(&program, &mut session);
        validate_session_routes(&session, &plugins, &session.routes).unwrap();
        let snapshot = build_world_snapshot_from_plugins(&plugins);
        let mut scratch = prepare_audio_scratch(session.tracks.len(), 64, 8);
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let engine = Engine::new(Transport::new());
        let mut launcher = Launcher::new();
        let (commands, _) = command_channel(1);
        let mut routes = std::mem::take(&mut session.routes);
        let mut projection = crate::launcher::LauncherStateProjection::with_capacity(4, 4);
        let mut dispatch = |cc, value, now, expected: &[usize]| {
            let message = MidiInputMessage::Cc {
                channel: 0,
                cc,
                value,
            };
            for (route_index, route) in routes.iter_mut().enumerate() {
                if route_matches(&message, None, &route.filter)
                    && !dispatch_scene_bank(
                        route,
                        route_index,
                        &message,
                        &session,
                        &mut launcher,
                        now,
                    )
                {
                    dispatch_routed_event(
                        route
                            .cc_map
                            .as_deref()
                            .map(|table| (table, &mut route.cc_state)),
                        &message,
                        &route.target,
                        &session,
                        &engine,
                        &mut launcher,
                        &snapshot,
                        &mut scratch.plugin_event_scratch,
                        &diagnostics,
                        0,
                        &commands,
                        0,
                    );
                }
            }
            launcher.project_state(&mut projection);
            let mut scenes = projection
                .pending()
                .iter()
                .map(|pending| {
                    let crate::launcher::ProjectedLaunchState::Pending { scene, fire_at, .. } =
                        pending
                    else {
                        unreachable!("pending projection");
                    };
                    assert!(*fire_at > 0);
                    *scene
                })
                .collect::<Vec<_>>();
            scenes.sort_unstable();
            assert_eq!(scenes, expected);
        };
        dispatch(21, 40, 20, &[0]);
        dispatch(21, 61, 21, &[0]);
        dispatch(21, 96, 22, &[1]);
        dispatch(21, 65, 23, &[1]);
        dispatch(22, 127, 24, &[1, 3]);
        let track = session
            .tracks
            .iter()
            .position(|track| track.name == "echoes")
            .unwrap();
        let delay = plugins.instruments[track].as_ref().unwrap();
        let events = &scratch.plugin_event_scratch[track];
        assert_eq!(events.len(), 5);
        let feedback = delay.lookup_param_id("feedback").unwrap();
        let wet = delay.lookup_param_id("mix").unwrap();
        assert!(
            events[..4].iter().all(
                |event| matches!(event, PluginEvent::ParamValue { id, .. } if *id == feedback)
            )
        );
        assert!(matches!(events[4], PluginEvent::ParamValue { id, .. } if id == wet));
    }

    #[test]
    fn downbeat_macro_uses_latest_knob_and_places_both_outputs_at_the_boundary() {
        let source = include_str!("../../../examples/small/performance/downbeat_reply.neu");
        let cv = neume_dsl::parse(source).unwrap();
        let session = crate::from_program::from_program(&cv, "CV").unwrap();
        let intent = derive_audio_source_intent(&session);
        assert!(intent.require_input);
        assert_eq!(intent.minimum_input_channels, 5);
        assert!(session.inputs.is_empty());

        let midi = source
            .replace("route audio ->", "input knob : midi 'Knob'\nroute knob ->")
            .replace("cv 5 from -0.1 to 0.1", "cc 22");
        let program = neume_dsl::parse(&midi).unwrap();
        let mut world = empty_world();
        world.session = crate::from_program::from_program(&program, "knob").unwrap();
        let plugins = crate::live_plugins::from_program(&program, &mut world.session);
        validate_session_routes(&world.session, &plugins, &[]).unwrap();
        let mut deps = deps_with_window_handle(None, None);
        deps.world_snapshot = Arc::new(WorldSnapshotCell::from_pointee(
            build_world_snapshot_from_plugins(&plugins),
        ));
        world.plugin_event_scratch =
            prepare_audio_scratch(world.session.tracks.len(), 128, 8).plugin_event_scratch;
        let bar = world.session.bar_ticks(deps.transport.ppq());
        let mut binding = world.session.performance_routes.pop().unwrap();
        for value in [0, 127] {
            dispatch_performance_route(
                &mut binding,
                0,
                &MidiInputMessage::Cc {
                    channel: 0,
                    cc: 22,
                    value,
                },
                None,
                &world.session,
                &deps.engine,
                &mut world.launcher,
                &deps.world_snapshot.load(),
                &mut world.plugin_event_scratch,
                &deps.metrics.diagnostics,
                0,
                &deps.cmd_tx_self,
                bar - 25,
            );
        }
        world.session.performance_routes.push(binding);
        let window = BlockWindow {
            start_tick: bar - 24,
            end_tick: bar,
            frames: 128,
            count_in_elapsed: 0,
            count_in_frames: 0,
        };
        dispatch_downbeat_macros(&mut world, &deps, window);
        assert_eq!(world.session.performance_routes[0].state, 0);
        assert!(world.plugin_event_scratch.iter().all(Vec::is_empty));

        let downbeat = BlockWindow {
            end_tick: bar + 24,
            ..window
        };
        dispatch_downbeat_macros(&mut world, &deps, downbeat);
        let route = &world.session.performance_routes[0];
        assert_eq!(route.state, 1);
        assert_eq!(route.selections[0], Some(1));
        let lifted = world
            .session
            .tracks
            .iter()
            .position(|track| track.name == "lifted")
            .unwrap();
        assert_eq!(world.launcher.playing_scene(lifted), Some(1));
        let echo = world
            .session
            .tracks
            .iter()
            .position(|track| track.name == "echoes")
            .unwrap();
        assert!(matches!(
            world.plugin_event_scratch[echo].as_slice(),
            [PluginEvent::ParamValue { frame: 64, .. }]
        ));
    }

    #[test]
    fn performance_macro_gestures_share_state_and_reuse_the_same_table() {
        let source = include_str!("../../../examples/small/performance/call_and_weave.neu");
        let (_, binding) = source.split_once("route knobs").unwrap();
        let program = neume_dsl::parse(&format!(
            "{source}\ninput second : midi 'Virtual 2'\nroute second{binding}"
        ))
        .unwrap();
        let mut session = crate::from_program::from_program(&program, "call and weave").unwrap();
        let plugins = crate::live_plugins::from_program(&program, &mut session);
        validate_session_routes(&session, &plugins, &session.routes).unwrap();
        let snapshot = build_world_snapshot_from_plugins(&plugins);
        let engine = Engine::new(Transport::new());
        let mut launcher = Launcher::new();
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let (commands, _) = command_channel(1);
        let mut scratch = prepare_audio_scratch(session.tracks.len(), 64, 8);
        let mut projection = LauncherStateProjection::with_capacity(8, 8);
        let mut macros = std::mem::take(&mut session.performance_routes);
        assert!(Arc::ptr_eq(&macros[0].table, &macros[1].table));
        for (cc, value, state, scenes) in [
            (22, 127, 2, [0, 3]),
            (21, 127, 3, [1, 4]),
            (21, 64, 3, [1, 4]),
        ] {
            dispatch_performance_route(
                &mut macros[0],
                0,
                &MidiInputMessage::Cc {
                    channel: 0,
                    cc,
                    value,
                },
                None,
                &session,
                &engine,
                &mut launcher,
                &snapshot,
                &mut scratch.plugin_event_scratch,
                &diagnostics,
                0,
                &commands,
                20,
            );
            assert_eq!(macros[0].state, state);
            assert_eq!(macros[1].state, 0);
            launcher.project_state(&mut projection);
            let mut pending = projection
                .pending()
                .iter()
                .map(|cell| match cell {
                    crate::launcher::ProjectedLaunchState::Pending { scene, fire_at, .. } => {
                        assert!(*fire_at > 20);
                        *scene
                    }
                    crate::launcher::ProjectedLaunchState::Playing { .. } => {
                        unreachable!("pending projection")
                    }
                })
                .collect::<Vec<_>>();
            pending.sort_unstable();
            assert_eq!(pending, scenes);
        }
        let track = session
            .tracks
            .iter()
            .position(|track| track.name == "echoes")
            .unwrap();
        let delay = plugins.instruments[track].as_ref().unwrap();
        let events = &scratch.plugin_event_scratch[track];
        assert_eq!(events.len(), 6);
        for (index, (parameter, cc)) in [
            ("feedback", 67_u8),
            ("mix", 96),
            ("feedback", 28),
            ("mix", 66),
        ]
        .into_iter()
        .enumerate()
        {
            let id = delay.lookup_param_id(parameter).unwrap();
            let (min, max) = delay.param_range(id).unwrap();
            assert_eq!(
                events[index],
                PluginEvent::ParamValue {
                    id,
                    value: min + f32::from(cc) / 127.0 * (max - min),
                    frame: 0
                }
            );
        }
    }

    fn assert_layered_delay_routes(source: &str, midpoints: [u8; 2]) {
        let program = neume_dsl::parse(source).unwrap();
        let session = crate::from_program::from_program(&program, "layered delay").unwrap();
        assert_prepared_delay_routes(&program, session, midpoints);
    }

    fn assert_prepared_delay_routes(
        program: &neume_dsl::Program,
        mut session: Session,
        [feedback, mix]: [u8; 2],
    ) {
        let mut plugins = crate::live_plugins::from_program(program, &mut session);
        validate_session_routes(&session, &plugins, &session.routes).unwrap();
        let snapshot = build_world_snapshot_from_plugins(&plugins);
        let track = session
            .tracks
            .iter()
            .position(|track| track.name == "repeats")
            .unwrap();
        let mut scratch = prepare_audio_scratch(session.tracks.len(), 64, 2);
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let engine = Engine::new(Transport::new());
        let mut launcher = Launcher::new();
        let (cmd_tx, _) = command_channel(1);
        let delay = plugins.instruments[track].as_mut().unwrap();
        let mut routes = std::mem::take(&mut session.routes);

        for (cc, name, value, mapped) in [
            (74, "feedback", 40, feedback),
            (74, "feedback", 127, 95),
            (71, "mix", 40, mix),
            (71, "mix", 127, 110),
        ] {
            let message = MidiInputMessage::Cc {
                channel: 0,
                cc,
                value,
            };
            let route = routes
                .iter_mut()
                .find(|route| route_matches(&message, None, &route.filter))
                .unwrap();
            dispatch_routed_event(
                route
                    .cc_map
                    .as_deref()
                    .map(|table| (table, &mut route.cc_state)),
                &message,
                &route.target,
                &session,
                &engine,
                &mut launcher,
                &snapshot,
                &mut scratch.plugin_event_scratch,
                &diagnostics,
                0,
                &cmd_tx,
                0,
            );
            let id = delay.lookup_param_id(name).unwrap();
            let (min, max) = delay.param_range(id).unwrap();
            let expected = min + f32::from(mapped) / 127.0 * (max - min);
            let events = &mut scratch.plugin_event_scratch[track];
            assert_eq!(
                events,
                &[PluginEvent::ParamValue {
                    id,
                    value: expected,
                    frame: 0
                }]
            );
            delay.process(&[0.0; 64], &mut [0.0; 64], events).unwrap();
            assert!((delay.get_param(id).unwrap() - expected).abs() < f32::EPSILON);
            events.clear();
        }
        assert_eq!(diagnostics.health().pending, 0);
    }

    #[test]
    fn stateful_midi_route_updates_delay_only_for_accepted_messages() {
        let source = concat!(
            include_str!("../../../examples/small/effects/stateful_delay.neu"),
            "\nroute knobs cc 75 -> repeats.'feedback' using slew_cc\n"
        );
        let program = neume_dsl::parse(source).unwrap();
        let mut session = crate::from_program::from_program(&program, "stateful delay").unwrap();
        let mut plugins = crate::live_plugins::from_program(&program, &mut session);
        validate_session_routes(&session, &plugins, &session.routes).unwrap();
        let snapshot = build_world_snapshot_from_plugins(&plugins);
        let track = session
            .tracks
            .iter()
            .position(|track| track.name == "repeats")
            .unwrap();
        let mut scratch = prepare_audio_scratch(session.tracks.len(), 64, 1);
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let engine = Engine::new(Transport::new());
        let mut launcher = Launcher::new();
        let (cmd_tx, _) = command_channel(1);
        let mut routes = std::mem::take(&mut session.routes);
        let delay = plugins.instruments[track].as_mut().unwrap();
        let id = delay.lookup_param_id("feedback").unwrap();
        let (min, max) = delay.param_range(id).unwrap();

        for (index, cc, value, expected, admitted) in [
            (0, 74, 127, 8, true),
            (0, 74, 127, 8, false),
            (0, 74, 127, 16, true),
            (1, 75, 127, 8, true),
            (0, 74, 0, 8, true),
        ] {
            if admitted {
                scratch.plugin_event_scratch[track].clear();
            }
            let route = &mut routes[index];
            dispatch_routed_event(
                route
                    .cc_map
                    .as_deref()
                    .map(|table| (table, &mut route.cc_state)),
                &MidiInputMessage::Cc {
                    channel: 0,
                    cc,
                    value,
                },
                &route.target,
                &session,
                &engine,
                &mut launcher,
                &snapshot,
                &mut scratch.plugin_event_scratch,
                &diagnostics,
                0,
                &cmd_tx,
                0,
            );
            assert_eq!(route.cc_state, expected);
            let expected = min + f32::from(expected) / 127.0 * (max - min);
            let events = &scratch.plugin_event_scratch[track];
            assert_eq!(
                events,
                &[PluginEvent::ParamValue {
                    id,
                    value: expected,
                    frame: 0
                }]
            );
            delay.process(&[0.0; 64], &mut [0.0; 64], events).unwrap();
            assert!((delay.get_param(id).unwrap() - expected).abs() < f32::EPSILON);
        }
        assert_eq!(diagnostics.health().pending, 1);
        let saved = serde_json::to_string(&routes[0]).unwrap();
        let loaded: crate::session::InputRoute = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.cc_state, 0);
        assert_eq!(loaded.cc_map, routes[0].cc_map);
    }

    #[test]
    fn dispatch_routed_event_command_fires_runtime_command() {
        use neume_dsl::ast::RouteTarget;
        let session = Session::new("t");
        let transport = Transport::new();
        let engine = Engine::new(transport);
        let mut launcher = Launcher::new();
        let plugin_snapshot = WorldSnapshot::default();
        let mut plugin_event_scratch = Vec::new();
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let (cmd_tx, cmd_rx) = command_channel(8);

        dispatch_routed_event(
            None,
            &MidiInputMessage::Cc {
                channel: 0,
                cc: 113,
                value: 127,
            },
            &RouteTarget::Command {
                name: "play".into(),
            },
            &session,
            &engine,
            &mut launcher,
            &plugin_snapshot,
            &mut plugin_event_scratch,
            &diagnostics,
            0,
            &cmd_tx,
            0,
        );
        let cmd = cmd_rx.try_recv().expect("Command::Play queued");
        assert!(matches!(cmd.command, Command::Play));
    }

    #[test]
    fn dispatch_routed_event_scene_queues_launch() {
        use neume_dsl::ast::RouteTarget;
        let mut session = Session::new("t");
        let mut track = crate::track::Track::midi("kick", 0);
        track.output = "synth:drums".into();
        session.add_track(track);
        session.add_scene("A");
        // Place a clip so the launcher actually enqueues.
        session.set_clip(
            0,
            0,
            crate::clip::Clip::Midi {
                name: "k".into(),
                pattern: neume_core::Pattern::from_events(
                    [neume_core::MidiEvent::new(0, 240, 60, 100, 0).unwrap()],
                    "k",
                ),
                loop_ticks: Some(1920),
            },
        );

        let transport = Transport::new();
        let engine = Engine::new(transport);
        let mut launcher = Launcher::new();
        let plugin_snapshot = WorldSnapshot::default();
        let mut plugin_event_scratch = Vec::new();
        let diagnostics = RuntimeDiagnosticAuthority::new();
        let (cmd_tx, _cmd_rx) = command_channel(8);

        dispatch_routed_event(
            None,
            &MidiInputMessage::NoteOn {
                channel: 0,
                key: 36,
                velocity: 110,
            },
            &RouteTarget::Scene { index: 0 },
            &session,
            &engine,
            &mut launcher,
            &plugin_snapshot,
            &mut plugin_event_scratch,
            &diagnostics,
            0,
            &cmd_tx,
            0,
        );
        assert_eq!(launcher.pending_count(), 1);
    }

    /// Build a deps shell suitable for invoking the GUI dispatch
    /// helpers in isolation. The window-manager handle is wired into a
    /// dedicated channel so the test can assert exactly what the
    /// dispatcher posted.
    fn deps_with_window_handle(
        window_handle: Option<neume_rt::WindowManagerHandle>,
        world: Option<Arc<AudioWorldCell>>,
    ) -> AudioDeps {
        let (cmd_tx, cmd_rx) = command_channel(8);
        let (rec_tx, _rec_rx) = bounded::<FinishedRecording>(8);
        AudioDeps {
            transport: Transport::new(),
            pulse: Arc::new(PulseClock::new(Transport::new())),
            engine: Arc::new(Engine::new(Transport::new())),
            metrics: Arc::new(Metrics::new()),
            cmd_rx,
            cmd_tx_self: cmd_tx,
            rec_tx,
            enable_synth: false,
            external_midi_open: false,
            midi_inputs: Arc::new(MidiInputs::new()),
            window_handle,
            world,
            world_snapshot: Arc::new(WorldSnapshotCell::from_pointee(WorldSnapshot::default())),
            // GUI / snapshot tests built through this helper never swap
            // sessions, so no teardown thread is needed; the receiver is
            // dropped and the sender is unused.
            teardown_tx: bounded::<TeardownItem>(1).0,
        }
    }

    fn empty_world() -> AudioWorld {
        let mut session = Session::new("t");
        session.add_track(Track::midi("track", 0));
        let plugins = LivePlugins::empty_for(session.tracks.len());
        let authored = AuthoredState::capture(&session, &[], &[]).expect("valid empty world");
        let mut mixdown = MixDown::new(48_000.0, 256);
        mixdown.rebuild(&session);
        let scratch = prepare_audio_scratch(1, 256, 288);
        AudioWorld {
            synth_opt: None,
            out_buf: scratch.out_buf,
            dispatch_scratch: Vec::with_capacity(256),
            kernel_event_scratch: Vec::with_capacity(256),
            mixdown,
            mixdown_sample_rate: 48_000.0,
            hardware_output_map: None,
            hardware_input_map: None,
            input_clock_bridge: None,
            input_levels: None,
            launcher: Launcher::new(),
            pending_swaps: Vec::with_capacity(MAX_PENDING_SCHEDULE_SWAPS),
            deferred_session_load: None,
            session,
            session_revision: 0,
            state_epoch: 0,
            authored,
            manual_override_provenance: ManualOverrideProvenance::default(),
            synth_tuning_ids: std::array::from_fn(|_| None),
            audio_recorder: None,
            active_recording: None,
            take_counter: 0,
            plugins,
            plugin_track_bufs: scratch.plugin_track_bufs,
            plugin_event_scratch: scratch.plugin_event_scratch,
            plugin_silent_input: scratch.plugin_silent_input,
            send_effect_scratch: scratch.send_effect_scratch,
            pending_plugin_silence: false,
            monitor_taps: None,
            audio_output_tap: None,
            extra_routes: Vec::new(),
            plugin_gui_windows: std::collections::HashMap::new(),
            pending_plugin_gui_windows: HashMap::new(),
            plugin_gui_epoch: 0,
            clock_out: None,
            plugins_generation: 0,
            deferred_teardown: Vec::with_capacity(MAX_DEFERRED_TEARDOWNS),
        }
    }

    fn group_audio_world(group: crate::session::Group) -> AudioWorld {
        let mut world = empty_world();
        world.session.tracks[0] = Track::audio("track", 0);
        world.session.add_group(group);
        world.mixdown.rebuild(&world.session);
        world.mixdown.activate_audio_clip(
            0,
            ClipSource::new(vec![0.25; 64], 1, 48_000).unwrap(),
            true,
        );
        world
    }

    fn assert_group_mix(world: &mut AudioWorld, deps: &AudioDeps, expected: (f32, f32)) {
        let window = BlockWindow {
            start_tick: 0,
            end_tick: 0,
            frames: 4,
            count_in_elapsed: 0,
            count_in_frames: 0,
        };
        audio_tick(world, deps, &mut [0.0; 8], window);
        for frame in world.mixdown.master_buffer()[..8].chunks_exact(2) {
            assert_eq!(
                [frame[0].to_bits(), frame[1].to_bits()],
                [expected.0.to_bits(), expected.1.to_bits()]
            );
        }
    }

    #[test]
    fn group_controls_reach_the_next_audio_block_for_vca_and_submix() {
        use crate::mixer::{db_to_gain, pan_law};
        use crate::session::Group;

        for group in [
            Group::vca("controls", vec!["track".into()]),
            Group::submix("controls", vec!["track".into()]),
        ] {
            let (center_l, center_r) = pan_law(0.0);
            let (input_l, input_r) = if group.submix {
                (0.25 * center_l, 0.25 * center_r)
            } else {
                (0.25, 0.25)
            };
            let mut world = group_audio_world(group);
            let deps = deps_with_window_handle(None, None);
            deps.transport.play();
            let tx = &deps.cmd_tx_self;
            assert_group_mix(&mut world, &deps, (input_l * center_l, input_r * center_r));

            let db = -6.0;
            let gain = db_to_gain(db);
            tx.try_send(Command::SetGroupVolume { index: 0, db })
                .unwrap();
            assert_group_mix(
                &mut world,
                &deps,
                (input_l * (gain * center_l), input_r * (gain * center_r)),
            );

            tx.try_send(Command::SetGroupPan {
                index: 0,
                pan: -1.0,
            })
            .unwrap();
            let panned = (input_l * gain, 0.0);
            assert_group_mix(&mut world, &deps, panned);

            tx.try_send(Command::ToggleGroupMute { index: 0 }).unwrap();
            assert_group_mix(&mut world, &deps, (0.0, 0.0));

            tx.try_send(Command::ToggleGroupSolo { index: 0 }).unwrap();
            assert_group_mix(&mut world, &deps, panned);

            tx.try_send(Command::ToggleGroupSolo { index: 0 }).unwrap();
            assert_group_mix(&mut world, &deps, (0.0, 0.0));
        }
    }

    #[test]
    fn stopped_group_replacement_rebuilds_membership_when_count_is_unchanged() {
        use crate::mixer::pan_law;
        use crate::session::Group;

        let mut muted = Group::vca("previous", vec!["track".into()]);
        muted.mute = true;
        let mut world = group_audio_world(muted);
        let deps = deps_with_window_handle(None, None);
        assert_group_mix(&mut world, &deps, (0.0, 0.0));

        let mut replacement = Group::vca("replacement", Vec::new());
        replacement.mute = true;
        deps.cmd_tx_self
            .try_send(Command::RemoveGroup { index: 0 })
            .unwrap();
        deps.cmd_tx_self
            .try_send(Command::AddGroup {
                group: Box::new(replacement),
            })
            .unwrap();
        let (left, right) = pan_law(0.0);
        assert_group_mix(&mut world, &deps, (0.25 * left, 0.25 * right));
        assert!(!deps.transport.is_playing());
    }

    #[test]
    fn group_control_change_preserves_insert_delay_memory() {
        use crate::mixer::{db_to_gain, pan_law};
        use crate::session::Group;
        use neume_dsp::insert::EffectKind;

        let mut world = group_audio_world(Group::vca("echo", vec!["track".into()]));
        world.session.tracks[0]
            .effects
            .push(EffectSlot::new(EffectKind::Delay(neume_dsp::DelayParams {
                time_l_s: 4.0 / 48_000.0,
                time_r_s: 4.0 / 48_000.0,
                feedback: 0.0,
                mix: 1.0,
                ..neume_dsp::DelayParams::default()
            })));
        world.mixdown.rebuild(&world.session);
        let deps = deps_with_window_handle(None, None);
        deps.transport.play();
        assert_group_mix(&mut world, &deps, (0.0, 0.0));

        world.mixdown.stop_audio_clip(0);
        let db = -6.0;
        deps.cmd_tx_self
            .try_send(Command::SetGroupVolume { index: 0, db })
            .unwrap();
        let gain = db_to_gain(db);
        let (left, right) = pan_law(0.0);
        assert_group_mix(
            &mut world,
            &deps,
            (0.25 * (gain * left), 0.25 * (gain * right)),
        );
    }

    #[test]
    fn output_tap_renders_exactly_once_when_it_skips_or_repeats_the_read() {
        let world = Arc::new(AudioWorldCell::new(empty_world()));
        let deps = deps_with_window_handle(None, Some(world.clone()));
        let metrics = deps.metrics.clone();
        let observed = metrics.clone();
        let mut visits = 0;
        world.lock().unwrap().audio_output_tap = Some(Box::new(move |block| {
            assert_eq!(block.window().frames, 8);
            assert_eq!(observed.block_count.load(Ordering::Relaxed), visits);
            if visits == 1 {
                assert_eq!(block.render(), &[0.0; 16]);
                assert_eq!(block.render(), &[0.0; 16]);
                assert_eq!(observed.block_count.load(Ordering::Relaxed), 2);
            }
            visits += 1;
        }));
        let mut render = make_block_fn(world, deps, None);
        let window = BlockWindow {
            start_tick: 0,
            end_tick: 0,
            frames: 8,
            count_in_elapsed: 0,
            count_in_frames: 0,
        };
        let mut output = [1.0; 16];
        render(&mut output, window);
        assert_eq!(output.map(f32::to_bits), [0; 16]);
        assert_eq!(metrics.block_count.load(Ordering::Relaxed), 1);
        render(&mut output, window);
        assert_eq!(metrics.block_count.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn fault_boundary_stops_transport_silences_notes_and_preserves_world_state() {
        let transport = Transport::new();
        transport.set_tick(1_920);
        transport.play();
        let pulse = PulseClock::new(transport.clone());
        let (sink, captured) = MidiSink::capturing();
        let engine = Engine::new(transport.clone()).with_midi(sink);
        let mut world = empty_world();
        world.session_revision = 17;
        world.state_epoch = 23;
        world.synth_opt = Some(synth());
        world
            .synth_opt
            .as_mut()
            .expect("test synth")
            .note_on(0, 60, 100, 0);
        let session_before = world.session.clone();

        let context = silence_audio_fault_boundary(&mut world, &transport, &pulse, &engine);

        assert!(context.transport_was_playing);
        assert_eq!(context.transport_tick, 1_920);
        assert_eq!(context.session_revision, 17);
        assert!(context.notes_silenced);
        assert!(!transport.is_playing());
        assert_eq!(transport.tick(), 1_920);
        assert!(world.pending_plugin_silence);
        assert_eq!(world.session, session_before);
        assert_eq!(world.session_revision, 17);
        assert_eq!(world.state_epoch, 23);
        assert_eq!(collect_flush(&captured, 48).len(), 48);
    }

    #[test]
    fn fault_boundary_discards_commands_instead_of_replaying_them() {
        let (sender, receiver) = command_channel(4);
        sender.try_send(Command::Play).unwrap();
        sender.try_send(Command::Stop).unwrap();
        assert_eq!(discard_stale_commands(&receiver), 2);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn failed_replacement_attempts_accumulate_discard_evidence_for_final_report() {
        let admission = CommandAdmissionSequence::default();
        let mut context = LiveAudioFaultContext {
            transport_was_playing: false,
            transport_tick: 0,
            session_revision: 0,
            stale_commands_discarded_before_report: 3,
            stale_input_events_discarded_before_report: 5,
            notes_silenced: true,
        };

        admission.begin_replacement_callback();
        admission.note_discarded_before_cutoff();
        admission.note_discarded_before_cutoff();
        let first_attempt_commands = admission.take_discarded_before_report();
        admission.finish_replacement_without_report();
        accumulate_audio_fault_discards(&mut context, first_attempt_commands, 7);

        // A callback discard that linearizes after the failed attempt's swap
        // remains evidence for the next attempt rather than being erased by
        // its cutoff initialization.
        admission.note_discarded_before_cutoff();
        admission.begin_replacement_callback();
        admission.note_discarded_before_cutoff();
        let second_attempt_commands = admission.take_discarded_before_report();
        admission.finish_replacement_without_report();
        accumulate_audio_fault_discards(&mut context, second_attempt_commands, 11);

        assert_eq!(context.stale_commands_discarded_before_report, 7);
        assert_eq!(context.stale_input_events_discarded_before_report, 23);
    }

    #[test]
    fn fault_boundary_discards_gap_era_midi_notes() {
        let Ok(input) = MidiInput::open(&[]) else {
            // Some CI hosts expose no MIDI subsystem. The pure recovery tests
            // still cover authorization and gap accounting on those hosts.
            return;
        };
        input.inject(MidiInputEvent {
            port: "keys".to_owned(),
            timestamp_ns: 1,
            message: MidiInputMessage::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            },
        });
        input.inject(MidiInputEvent {
            port: "keys".to_owned(),
            timestamp_ns: 2,
            message: MidiInputMessage::NoteOff {
                channel: 0,
                key: 60,
                velocity: 0,
            },
        });
        let inputs = MidiInputs::new();
        inputs.bundles.lock().unwrap().push(MidiInputBundle {
            name: "keys".to_owned(),
            requested_port: "none".to_owned(),
            input: Some(input),
            channel_filter: None,
            activity: AtomicU64::new(0),
        });

        assert_eq!(discard_stale_midi_input_events(&inputs), 2);
        let bundles = inputs.bundles.lock().unwrap();
        assert!(bundles[0].input.as_ref().unwrap().pump().is_empty());
    }

    #[test]
    fn replacement_callback_ack_follows_cutoff_drain_and_observation_stays_active_until_report() {
        let inputs = Arc::new(MidiInputs::new());
        let Ok(input) = MidiInput::open_with_event_clock(&[], 4, inputs.event_clock.clone()) else {
            return;
        };
        input.inject(MidiInputEvent {
            port: "keys".to_owned(),
            timestamp_ns: 1,
            message: MidiInputMessage::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            },
        });
        inputs.bundles.lock().unwrap().push(MidiInputBundle {
            name: "keys".to_owned(),
            requested_port: "none".to_owned(),
            input: Some(input),
            channel_filter: None,
            activity: AtomicU64::new(0),
        });

        let world = Arc::new(AudioWorldCell::new(empty_world()));
        let mut deps = deps_with_window_handle(None, Some(world.clone()));
        deps.midi_inputs = inputs.clone();
        let command_admission = Arc::clone(&deps.cmd_tx_self.admission);
        let (ack_tx, ack_rx) = bounded(1);
        let mut callback = make_block_fn(world, deps, Some(ack_tx));
        let mut output = vec![0.0; 512];
        callback(
            &mut output,
            BlockWindow {
                start_tick: 0,
                end_tick: 0,
                frames: 256,
                count_in_elapsed: 0,
                count_in_frames: 0,
            },
        );

        assert!(ack_rx.try_recv().is_ok());
        assert_eq!(inputs.take_discarded_before_cutoff(), 1);
        assert!(inputs.observe_recovery_discards.load(Ordering::Acquire));
        assert!(command_admission.observe_discards.load(Ordering::Acquire));

        inputs.finish_replacement_cutoff_observation();
        command_admission.finish_replacement_without_report();
        assert!(!inputs.observe_recovery_discards.load(Ordering::Acquire));
        assert!(!command_admission.observe_discards.load(Ordering::Acquire));
    }

    #[test]
    fn failed_audio_reopen_restores_active_recording_and_all_armed_tracks() {
        let mut world = empty_world();
        world.session.add_track(Track::midi("second", 1));
        world.audio_recorder = Some(LoopRecorder::new_push(2, 48_000).unwrap());
        world.active_recording = Some(1);
        world.session.tracks[0].armed = true;
        world.session.tracks[1].armed = true;

        let rollback = stage_audio_reopen(&mut world, None, None, None);
        assert!(world.audio_recorder.is_none());
        assert_eq!(world.active_recording, None);
        assert!(world.session.tracks.iter().all(|track| !track.armed));

        // This is the exact control path taken after `PreparedAudioIo::start`
        // reports an output-start failure and has paused its new input peer.
        rollback_audio_reopen(&mut world, rollback);
        assert!(world.audio_recorder.is_some());
        assert_eq!(world.active_recording, Some(1));
        assert_eq!(
            world
                .session
                .tracks
                .iter()
                .map(|track| track.armed)
                .collect::<Vec<_>>(),
            vec![true, true]
        );
    }

    #[test]
    fn exact_recovery_sequence_preserves_every_claimed_live_state_family() {
        let transport = Transport::new();
        transport.set_tick(3_840);
        transport.play();
        let pulse = PulseClock::new(transport.clone());
        let engine = Engine::new(transport.clone());
        let mut world = empty_world();
        world.session_revision = 17;
        world.state_epoch = 23;
        world.session.launch_quantize = crate::session::LaunchQuantize::None;
        world.session.add_scene("recovery");
        world.session.set_clip(
            0,
            0,
            crate::clip::Clip::Midi {
                name: "held phrase".into(),
                pattern: neume_core::Pattern::from_events(
                    [neume_core::MidiEvent::new(0, 240, 60, 100, 0).unwrap()],
                    "held phrase",
                ),
                loop_ticks: Some(1_920),
            },
        );
        world.mixdown.rebuild(&world.session);
        world.mixdown.activate_audio_clip(
            0,
            ClipSource::new(vec![0.25; 64], 1, 48_000).unwrap(),
            true,
        );
        world
            .launcher
            .launch_clip(&world.session, 0, 0, transport.tick())
            .unwrap();

        let plugin = PluginHostFake::new();
        let plugin_cache = plugin.param_cache.clone();
        world.plugins.instruments[0] = Some(Box::new(plugin));
        world.plugins.instruments[0]
            .as_mut()
            .unwrap()
            .set_param(1, 0.83)
            .unwrap();

        world.audio_recorder = Some(LoopRecorder::new_push(2, 48_000).unwrap());
        world
            .audio_recorder
            .as_mut()
            .unwrap()
            .start_channel_range(0, 1)
            .unwrap();
        world
            .audio_recorder
            .as_mut()
            .unwrap()
            .push_interleaved(&[0.25, 0.5, 0.75, 1.0])
            .unwrap();
        world.active_recording = Some(0);
        world.session.tracks[0].armed = true;

        let session_before = world.session.clone();
        let launcher_revision_before = world.launcher.state_revision();
        let launcher_cardinality_before = world.launcher.projection_cardinality();
        let mixdown_before = world.mixdown.project_state();
        let mut mix_runtime_before = MixDownRuntimeStateProjection::with_capacity(1);
        let mix_runtime_report_before =
            world.mixdown.project_runtime_state(&mut mix_runtime_before);
        assert_eq!(launcher_cardinality_before.1, 1);
        assert!(world.mixdown.audio_clip_playing(0));
        assert_eq!(mix_runtime_report_before.copied, 1);

        // Assemble the real recovery order: establish the fault boundary,
        // stage stream-owned state, commit it into replacement recorder
        // resources, then resume the transport exactly where it stopped.
        let context = silence_audio_fault_boundary(&mut world, &transport, &pulse, &engine);
        let mut rollback = stage_audio_reopen(&mut world, None, None, None);
        let replacement = LoopRecorder::new_push(2, 48_000).unwrap();
        commit_audio_reopen_state(&mut world, Some(replacement), &mut rollback).unwrap();
        if context.transport_was_playing {
            pulse.start_active();
            transport.play();
        }

        assert_eq!(world.session, session_before);
        assert_eq!(world.session_revision, 17);
        assert_eq!(world.state_epoch, 23);
        assert_eq!(transport.tick(), context.transport_tick);
        assert!(transport.is_playing());
        assert_eq!(world.active_recording, Some(0));
        assert!(world.session.tracks[0].armed);
        let recorder = world.audio_recorder.as_mut().unwrap();
        assert!(recorder.is_recording());
        assert_eq!(recorder.buffered_frames(), 2);
        let source = recorder.stop().unwrap();
        assert_eq!(source.channels(), 1);
        assert_eq!(source.samples(), &[0.25, 0.75]);

        assert_eq!(world.launcher.state_revision(), launcher_revision_before);
        assert_eq!(
            world.launcher.projection_cardinality(),
            launcher_cardinality_before
        );
        assert_eq!(world.mixdown.project_state(), mixdown_before);
        assert!(world.mixdown.audio_clip_playing(0));
        let mut mix_runtime_after = MixDownRuntimeStateProjection::with_capacity(1);
        assert_eq!(
            world.mixdown.project_runtime_state(&mut mix_runtime_after),
            mix_runtime_report_before
        );
        let retained_plugin = world.plugins.instruments[0].as_ref().unwrap();
        assert_eq!(retained_plugin.get_param(1), Some(0.83));
        assert!(Arc::ptr_eq(
            &plugin_cache,
            &retained_plugin.param_value_cache().unwrap()
        ));
    }

    #[test]
    fn audio_tick_records_independent_input_in_the_output_clock_domain() {
        let mut world = empty_world();
        let config = neume_rt::AsyncBridgeConfig {
            channels: 2,
            input_rate_hz: 48_000,
            output_rate_hz: 48_000,
            tuning: neume_rt::AsyncBridgeTuning {
                capacity_frames: 512,
                target_fill_frames: 256,
                max_correction_ppm: 2_000,
                proportional_gain_ppm: 4_000,
            },
        };
        let (mut producer, consumer, telemetry) = bounded_async_audio_bridge(config).unwrap();
        let input = vec![0.25; 600];
        assert_eq!(
            producer.push_interleaved(&input).unwrap().accepted_frames,
            300
        );
        world.input_clock_bridge = Some(InputClockBridge {
            consumer,
            scratch: vec![0.0; 512],
        });
        let mut recorder = LoopRecorder::new_push(2, 48_000).unwrap();
        recorder.start();
        world.audio_recorder = Some(recorder);
        world.active_recording = Some(0);

        let deps = deps_with_window_handle(None, None);
        let mut output = vec![0.0; 512];
        audio_tick(
            &mut world,
            &deps,
            &mut output,
            BlockWindow {
                start_tick: 0,
                end_tick: 0,
                frames: 256,
                count_in_elapsed: 0,
                count_in_frames: 0,
            },
        );

        assert_eq!(
            world.audio_recorder.as_ref().unwrap().buffered_frames(),
            256
        );
        assert_eq!(telemetry.snapshot().output_frames, 256);
    }

    fn prepared_load_with_lifecycle_host() -> (
        PreparedSessionLoad,
        Arc<SessionLoadReceiptInner>,
        Arc<AtomicUsize>,
    ) {
        let mut session = Session::new("prepared lifecycle");
        session.add_track(Track::midi("lead", 0));
        let active = Arc::new(AtomicBool::new(false));
        let deactivations = Arc::new(AtomicUsize::new(0));
        let mut plugins = LivePlugins::empty_for(1);
        plugins.instruments[0] = Some(Box::new(LifecycleCountHost {
            active,
            deactivations: deactivations.clone(),
        }));
        plugins.prepare_for_device(1, 48_000.0, 256).unwrap();
        let parameter_mapping_transfer = plugins
            .prepare_parameter_mapping_transfer(&session, &[], &[])
            .unwrap();

        let launcher = Launcher::new();
        let launcher_projection = LauncherStateProjection::with_capacity(0, 0);
        let launcher_transfer = launcher
            .prepare_state_transfer_for_generation_cut(
                &session,
                &session,
                &launcher_projection,
                0,
                |_, _| false,
            )
            .unwrap();
        let mut source_mixdown = MixDown::new(48_000.0, 256);
        source_mixdown.rebuild(&session);
        let mut mix_runtime = MixDownRuntimeStateProjection::with_capacity(1);
        assert_eq!(
            source_mixdown
                .project_runtime_state(&mut mix_runtime)
                .overflow,
            0
        );
        let mut mixdown = MixDown::new(48_000.0, 256);
        mixdown.rebuild(&session);
        let mixdown_transfer = MixDown::prepare_state_transfer(
            &session,
            &session,
            source_mixdown.project_state(),
            mixdown.project_state(),
            &mix_runtime,
        )
        .unwrap();
        let authored = AuthoredState::capture(&session, &[], &[]).unwrap();
        let receipt = Arc::new(SessionLoadReceiptInner {
            status: AtomicU8::new(SessionLoadStatus::Pending as u8),
            expected_revision: 0,
            committed_revision: AtomicU64::new(0),
            committed_tick: AtomicI64::new(0),
            report: Arc::new(SessionLoadReport::default()),
        });
        let transport = Transport::new();

        let prepared = PreparedSessionLoad {
            preconditions: SessionLoadPreconditions {
                session_revision: 0,
                state_epoch: 0,
                plugin_generation: 0,
                plugin_gui_epoch: 0,
                launcher_revision: 0,
                active_recording: None,
            },
            session: Box::new(session),
            plugins: Box::new(plugins),
            synth: Box::new(None),
            launcher: Box::new(launcher),
            launcher_transfer,
            mixdown: Box::new(mixdown),
            mixdown_transfer,
            hardware_output_map: None,
            hardware_input_map: None,
            parameter_mapping_transfer,
            scratch: prepare_audio_scratch(1, 256, 288),
            plugin_reuse: Vec::new(),
            active_recording: None,
            authored,
            manual_provenance: ManualOverrideProvenance::default(),
            tempo: transport.prepare_tempo_map(RtTempoMap::constant(120.0)),
            meter: (4, 4),
            launch_quantize: crate::session::LaunchQuantize::Bar,
            click: crate::project::ClickState {
                enabled: false,
                volume_db: neume_engine::ClickSynth::DEFAULT_VOLUME_DB,
                regular_hz: neume_engine::ClickSynth::DEFAULT_FREQUENCY_HZ,
                accent_hz: neume_engine::ClickSynth::DEFAULT_ACCENT_FREQUENCY_HZ,
                accent_beat: 1,
            },
            synth_tuning_ids: std::array::from_fn(|_| None),
            world_snapshot: Some(Arc::new(WorldSnapshot::default())),
            retired_world_snapshot: None,
            plugin_gui_windows: HashMap::new(),
            retained_gui_ids: Vec::new(),
            window_handle: None,
            receipt: receipt.clone(),
            revision_timing: None,
            revision_id: None,
            evidence_tempo_map: RtTempoMap::constant(120.0),
            evidence_launcher: Vec::new(),
        };
        (prepared, receipt, deactivations)
    }

    #[test]
    fn dropping_prepared_load_before_admission_deactivates_candidate_hosts() {
        let (prepared, receipt, deactivations) = prepared_load_with_lifecycle_host();

        drop(prepared);

        assert_eq!(deactivations.load(Ordering::Acquire), 1);
        assert_eq!(
            receipt.status.load(Ordering::Acquire),
            SessionLoadStatus::Cancelled as u8
        );
    }

    #[test]
    fn candidate_guard_deactivates_hosts_on_later_preparation_error() {
        let active = Arc::new(AtomicBool::new(false));
        let deactivations = Arc::new(AtomicUsize::new(0));
        let mut plugins = LivePlugins::empty_for(1);
        plugins.instruments[0] = Some(Box::new(LifecycleCountHost {
            active,
            deactivations: deactivations.clone(),
        }));
        plugins.prepare_for_device(1, 48_000.0, 256).unwrap();

        let result: Result<(), &'static str> = {
            let _candidate = CandidatePluginOwner::new(plugins);
            Err("later validation")
        };

        assert_eq!(result, Err("later validation"));
        assert_eq!(deactivations.load(Ordering::Acquire), 1);
    }

    #[test]
    fn failed_admission_deactivates_candidate_hosts() {
        let (prepared, _receipt, deactivations) = prepared_load_with_lifecycle_host();
        let (tx, rx) = command_channel(1);
        drop(rx);

        let result = deliver_command(
            &tx,
            || false,
            std::time::Duration::from_millis(1),
            Command::CommitSessionLoad(Box::new(prepared)),
        );

        assert_eq!(result, Err(DeliveryError::StreamDead));
        assert_eq!(deactivations.load(Ordering::Acquire), 1);
    }

    #[test]
    fn open_plugin_gui_without_window_handle_is_noop() {
        // Build a world with a fake plugin host but pass no window
        // handle. The dispatcher must short-circuit cleanly without
        // panicking or mutating state.
        let mut world = empty_world();
        world.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
        let deps = deps_with_window_handle(None, None);
        dispatch_open_plugin_gui(0, &mut world, &deps);
        assert!(world.plugin_gui_windows.is_empty());
        let diagnostics = deps.metrics.diagnostics.drain();
        assert!(matches!(
            diagnostics.records.as_slice(),
            [RuntimeDiagnosticRecord {
                diagnostic: RuntimeDiagnostic::GuiControl {
                    operation: RuntimeGuiOperation::Open,
                    outcome: RuntimeGuiOutcome::NoWindowManager,
                    track_index: 0,
                    plugin_generation: 0,
                    window_id: None,
                },
                ..
            }]
        ));
    }

    #[test]
    fn open_plugin_gui_with_handle_posts_request_into_manager() {
        // Wire a window handle whose backing channel the test can
        // drain; the fake host has `has_gui() == false` (default) so
        // dispatch posts an OpenForHost anyway (matches the brief's
        // "opens an empty NSWindow, reports `host has no GUI yet`").
        let (tx, rx) = bounded::<WindowRequest>(4);
        let handle = neume_rt::WindowManagerHandle::for_sender(tx);
        let world = Arc::new(AudioWorldCell::new({
            let mut w = empty_world();
            w.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
            w
        }));
        let deps = deps_with_window_handle(Some(handle), Some(world.clone()));
        {
            let mut guard = world.lock().unwrap();
            dispatch_open_plugin_gui(0, &mut guard, &deps);
        }
        let window_id = match rx.try_recv().expect("request posted") {
            WindowRequest::OpenForHost { id, on_attach, .. } => {
                // Drive the on_attach callback to confirm it surfaces
                // the host's default `NotSupported` as an Err string.
                #[cfg(target_os = "macos")]
                let handle = neume_rt::PluginWindowHandle::Cocoa(std::ptr::null_mut());
                #[cfg(target_os = "linux")]
                let handle = neume_rt::PluginWindowHandle::X11 {
                    display: std::ptr::null_mut(),
                    window: 0,
                };
                #[cfg(target_os = "windows")]
                let handle = neume_rt::PluginWindowHandle::Win32(std::ptr::null_mut());
                let result = on_attach(Some(handle), &mut |_| {});
                assert!(
                    result.is_err(),
                    "passthrough host has no GUI; on_attach must Err"
                );
                id
            }
            other => panic!("unexpected request: {other:?}"),
        };
        let diagnostics = deps.metrics.diagnostics.drain();
        assert!(diagnostics.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Open,
                outcome: RuntimeGuiOutcome::Unsupported,
                track_index: 0,
                plugin_generation: 0,
                window_id: Some(id),
            } if id == window_id
        )));
        assert!(diagnostics.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Attach,
                outcome: RuntimeGuiOutcome::HostFailed,
                track_index: 0,
                plugin_generation: 0,
                window_id: Some(id),
            } if id == window_id
        )));
    }

    #[test]
    fn close_plugin_gui_cancels_queued_open_before_checking_out_host() {
        let (tx, rx) = bounded::<WindowRequest>(4);
        let handle = neume_rt::WindowManagerHandle::for_sender(tx);
        let world = Arc::new(AudioWorldCell::new({
            let mut world = empty_world();
            world.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
            world
        }));
        let deps = deps_with_window_handle(Some(handle), Some(world.clone()));
        {
            let mut guard = world.lock().unwrap();
            dispatch_open_plugin_gui(0, &mut guard, &deps);
            dispatch_open_plugin_gui(0, &mut guard, &deps);
            dispatch_close_plugin_gui(0, &mut guard, &deps);
        }
        let WindowRequest::OpenForHost { on_attach, .. } = rx.try_recv().unwrap() else {
            panic!("wanted the queued open request");
        };
        assert!(
            rx.is_empty(),
            "duplicate opens and pending closure do not enqueue"
        );
        #[cfg(target_os = "macos")]
        let parent = neume_rt::PluginWindowHandle::Cocoa(std::ptr::null_mut());
        #[cfg(target_os = "linux")]
        let parent = neume_rt::PluginWindowHandle::X11 {
            display: std::ptr::null_mut(),
            window: 0,
        };
        #[cfg(target_os = "windows")]
        let parent = neume_rt::PluginWindowHandle::Win32(std::ptr::null_mut());
        assert_eq!(
            on_attach(Some(parent), &mut |_| panic!(
                "cancelled before editor preparation"
            ))
            .err()
            .as_deref(),
            Some("GUI open was cancelled")
        );
        let guard = world.lock().unwrap();
        assert!(guard.plugins.instruments[0].is_some());
        assert!(guard.plugin_gui_windows.is_empty());
        assert!(guard.pending_plugin_gui_windows.is_empty());
    }

    #[test]
    fn open_plugin_gui_skips_track_without_instrument() {
        let mut world = empty_world();
        let (tx, _rx) = bounded::<WindowRequest>(4);
        let handle = neume_rt::WindowManagerHandle::for_sender(tx);
        let deps = deps_with_window_handle(
            Some(handle),
            Some(Arc::new(AudioWorldCell::new(empty_world()))),
        );
        dispatch_open_plugin_gui(0, &mut world, &deps);
        assert!(world.plugin_gui_windows.is_empty());
    }

    #[test]
    fn close_plugin_gui_reports_host_failure_and_preserves_editor_for_retry() {
        let mut world = empty_world();
        let mut host = PluginHostFake::new();
        host.fail_close = true;
        world.plugins.instruments[0] = Some(Box::new(host));
        let id = WindowId::next();
        world.plugin_gui_windows.insert(0, id);
        let world = AudioWorldCell::new(world);
        let deps = deps_with_window_handle(None, None);

        assert!(detach_plugin_gui(id, &world, &deps.world_snapshot, &deps.metrics).is_err());
        let guard = world.lock().unwrap();
        assert_eq!(guard.plugin_gui_windows.get(&0), Some(&id));
        assert!(guard.plugins.instruments[0].is_some());
        let diagnostics = deps.metrics.diagnostics.drain();
        assert!(diagnostics.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::GuiControl {
                operation: RuntimeGuiOperation::Close,
                outcome: RuntimeGuiOutcome::HostFailed,
                track_index: 0,
                plugin_generation: 0,
                window_id: Some(got),
            } if got == id
        )));
        assert!(!diagnostics.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::GuiControl {
                outcome: RuntimeGuiOutcome::Detached,
                ..
            }
        )));
    }

    #[test]
    fn close_plugin_gui_keeps_binding_on_rejected_window_request() {
        let mut world = empty_world();
        world.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
        let id = WindowId::next();
        world.plugin_gui_windows.insert(0, id);
        let (tx, rx) = bounded::<WindowRequest>(1);
        drop(rx);
        let handle = neume_rt::WindowManagerHandle::for_sender(tx);
        let deps = deps_with_window_handle(Some(handle), None);

        dispatch_close_plugin_gui(0, &mut world, &deps);
        assert_eq!(world.plugin_gui_windows.get(&0), Some(&id));
        let diagnostics = deps.metrics.diagnostics.drain();
        assert!(matches!(
            diagnostics.records.as_slice(),
            [RuntimeDiagnosticRecord {
                diagnostic: RuntimeDiagnostic::GuiControl {
                    operation: RuntimeGuiOperation::Close,
                    outcome: RuntimeGuiOutcome::WindowRequestRejected,
                    window_id: Some(got),
                    ..
                },
                ..
            }] if *got == id
        ));
    }

    // ---- WorldSnapshot publishing + lock-free reads ----

    #[test]
    fn world_snapshot_mirrors_host_introspection() {
        let mut world = empty_world();
        world.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
        let snap = build_world_snapshot(&world);

        assert_eq!(
            snap.info(0),
            Some(("fake".to_owned(), "neume-tests".to_owned()))
        );
        assert_eq!(snap.params(0).map(|p| p.len()), Some(2));
        assert_eq!(snap.lookup_param_id(0, "cutoff"), Some(1));
        assert_eq!(snap.lookup_param_id(0, "resonance"), Some(2));
        assert_eq!(snap.lookup_param_id(0, "nope"), None);
        assert_eq!(snap.param_range(0, 1), Some((0.0, 1.0)));
        assert_eq!(snap.param_range(0, 999), None);
        assert!(!snap.gui_is_open(0));
        assert_eq!(snap.gui_open_count(), 0);
        // A slot index with no instrument yields nothing.
        assert_eq!(snap.params(7), None);
        assert!(!snap.gui_is_open(7));
    }

    /// RT-19: a continuously-automated parameter's live value reaches a
    /// control-side snapshot read through the host's lock-free value
    /// cache, with no snapshot republish and no world lock. Storing into
    /// the cache (what the audio thread does inside `process`) is
    /// immediately visible to a reader holding an already-published
    /// snapshot.
    #[test]
    fn snapshot_param_read_follows_lock_free_cache_without_republish() {
        let host = PluginHostFake::new();
        let cache = host
            .param_value_cache()
            .expect("fake host exposes a value cache");

        let mut world = empty_world();
        world.plugins.instruments[0] = Some(Box::new(host));
        // Publish once. No further republish happens in this test.
        let snap = build_world_snapshot(&world);

        let read = |id: u32| {
            snap.params(0)
                .unwrap()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap()
                .value
        };
        assert!((read(1) - 0.5).abs() < 1e-6, "seeded value should show");

        // Simulate the audio thread applying automation into the cache.
        // The snapshot itself is never rebuilt.
        cache.store(1, 0.87);
        assert!(
            (read(1) - 0.87).abs() < 1e-6,
            "cache override did not reach the snapshot read"
        );
        // A second parameter is independent.
        cache.store(2, 0.11);
        assert!((read(2) - 0.11).abs() < 1e-6);
        assert!((read(1) - 0.87).abs() < 1e-6);
    }

    #[test]
    fn audio_tick_publishes_plugin_snapshot_on_change() {
        let mut world = empty_world();
        world.session = two_track_session();
        world.plugins = LivePlugins::empty_for(world.session.tracks.len());
        world.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
        world.plugins.prepare_for_device(2, 48_000.0, 128).unwrap();
        world.mixdown.rebuild(&world.session);
        let scratch = prepare_audio_scratch(2, 256, 288);
        world.out_buf = scratch.out_buf;
        world.plugin_track_bufs = scratch.plugin_track_bufs;
        world.plugin_event_scratch = scratch.plugin_event_scratch;
        world.plugin_silent_input = scratch.plugin_silent_input;
        world.send_effect_scratch = scratch.send_effect_scratch;

        let deps = deps_with_window_handle(None, None);
        deps.transport.set_sample_rate(48_000);
        // Nothing published yet.
        assert!(deps.world_snapshot.load().params(0).is_none());

        // A callback-side plugin mutation marks the read-mostly view dirty.
        deps.cmd_tx_self
            .try_send(Command::SetPluginParam {
                track_idx: 0,
                param_id: 1,
                value: 0.75,
            })
            .unwrap();
        let mut out = vec![0.0_f32; 256];
        audio_tick(
            &mut world,
            &deps,
            &mut out,
            BlockWindow {
                start_tick: 0,
                end_tick: 0,
                frames: 128,
                count_in_elapsed: 0,
                count_in_frames: 0,
            },
        );

        let published = deps.world_snapshot.load();
        assert_eq!(published.params(0).map(|p| p.len()), Some(2));
        assert_eq!(
            published.info(0),
            Some(("fake".to_owned(), "neume-tests".to_owned()))
        );
        let cutoff = published
            .params(0)
            .expect("plugin parameters are published")
            .into_iter()
            .find(|parameter| parameter.id == 1)
            .expect("cutoff parameter exists");
        assert!((cutoff.value - 0.75).abs() < 1e-6);
    }

    #[test]
    fn callback_plugin_failures_and_parameter_queue_pressure_are_typed() {
        let mut world = empty_world();
        let mut host = PluginHostFake::new();
        host.fail_process = true;
        world.plugins.instruments[0] = Some(Box::new(host));
        world.plugin_event_scratch[0] = Vec::with_capacity(1);

        let deps = deps_with_window_handle(None, None);
        deps.transport.set_sample_rate(48_000);
        for (param_id, value) in [(1, 0.25), (2, 0.75)] {
            deps.cmd_tx_self
                .try_send(Command::SetPluginParam {
                    track_idx: 0,
                    param_id,
                    value,
                })
                .expect("test command queue has capacity");
        }
        let mut out = vec![0.0_f32; 512];
        let window = BlockWindow {
            start_tick: 0,
            end_tick: 0,
            frames: 256,
            count_in_elapsed: 0,
            count_in_frames: 0,
        };
        audio_tick(&mut world, &deps, &mut out, window);
        audio_tick(&mut world, &deps, &mut out, window);

        let health = deps.metrics.diagnostics.health();
        assert_eq!(health.pending, 3);
        assert_eq!(health.coalesced_total, 1);
        let batch = deps.metrics.diagnostics.drain();
        assert_eq!(batch.coalesced_since_last_drain, 1);
        assert!(batch.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::PluginCallback {
                failure: RuntimePluginFailure::ParameterQueueFull,
                track_index: 0,
                plugin_generation: 0,
                parameter_id: Some(2),
            }
        )));
        assert!(batch.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::PluginCallback {
                failure: RuntimePluginFailure::Process,
                track_index: 0,
                plugin_generation: 0,
                parameter_id: None,
            }
        )));
        assert!(batch.records.iter().any(|record| matches!(
            record.diagnostic,
            RuntimeDiagnostic::PluginCallback {
                failure: RuntimePluginFailure::ParameterDelivery,
                track_index: 0,
                plugin_generation: 0,
                parameter_id: Some(1),
            }
        )));
    }

    /// RT-01: with the driver advancing the transport before the block
    /// callback, the count-in freeze is authoritative. A note scheduled
    /// at tick 0 must not dispatch to the synth while the play-head is
    /// frozen; it lands only on the first block after the count-in is
    /// fully consumed. This is the count-in dispatch regression the
    /// pre-RT-01 re-derivation broke (it computed `end > start` during
    /// the freeze and fired early).
    #[test]
    fn count_in_freezes_synth_dispatch_until_consumed() {
        let transport = Transport::new();
        transport.set_bpm(120.0);
        transport.set_sample_rate(48_000);
        let engine = Arc::new(Engine::new(transport.clone()));

        // One note at tick 0 routed to the built-in synth.
        engine.schedule(
            0,
            SchedEvent::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
                destination: "synth:default".to_string().into(),
            },
        );

        // Arm a one-bar count-in (96_000 frames at 120 BPM / 48 kHz /
        // 4-4) and start playback. A 256-frame block divides the
        // count-in evenly (375 blocks), so every count-in block is fully
        // frozen and the boundary never straddles. 256 also matches the
        // `empty_world` mixdown's max block size.
        transport.arm_count_in(1);
        transport.play();
        assert!(transport.is_in_count_in());
        let count_in_frames = transport.count_in_total_frames();
        let frames = 256u32;
        assert_eq!(
            count_in_frames % u64::from(frames),
            0,
            "test assumes the count-in is a whole number of blocks"
        );

        let (cmd_tx, cmd_rx) = command_channel(8);
        let (rec_tx, _rec_rx) = bounded::<FinishedRecording>(8);
        let deps = AudioDeps {
            transport: transport.clone(),
            pulse: Arc::new(PulseClock::new(transport.clone())),
            engine: engine.clone(),
            metrics: Arc::new(Metrics::new()),
            cmd_rx,
            cmd_tx_self: cmd_tx,
            rec_tx,
            enable_synth: true,
            external_midi_open: false,
            midi_inputs: Arc::new(MidiInputs::new()),
            window_handle: None,
            world: None,
            world_snapshot: Arc::new(WorldSnapshotCell::from_pointee(WorldSnapshot::default())),
            teardown_tx: bounded::<TeardownItem>(1).0,
        };

        let mut world = empty_world();
        world.synth_opt = Some(
            prepare_session_synth(&world.session, 48_000.0)
                .expect("test session uses registered synth programs"),
        );

        let mut out = vec![0.0_f32; frames as usize * 2];

        // Every block spanning the count-in has an empty window and must
        // dispatch nothing to the synth.
        while transport.is_in_count_in() {
            let adv = transport.advance_block(frames);
            assert_eq!(adv.start, adv.end, "count-in block window must be empty");
            audio_tick(
                &mut world,
                &deps,
                &mut out,
                BlockWindow {
                    start_tick: adv.start,
                    end_tick: adv.end,
                    frames,
                    count_in_elapsed: adv.count_in_elapsed,
                    count_in_frames: adv.count_in_frames,
                },
            );
            let voices = world
                .synth_opt
                .as_ref()
                .map_or(0, DefaultSynth::voice_count);
            assert_eq!(voices, 0, "no note may dispatch during the count-in");
        }

        // The count-in is consumed; the next block advances the play-head
        // and dispatches the note scheduled at tick 0.
        let adv = transport.advance_block(frames);
        assert!(
            adv.end > adv.start,
            "play-head must advance once the count-in ends"
        );
        audio_tick(
            &mut world,
            &deps,
            &mut out,
            BlockWindow {
                start_tick: adv.start,
                end_tick: adv.end,
                frames,
                count_in_elapsed: adv.count_in_elapsed,
                count_in_frames: adv.count_in_frames,
            },
        );
        let voices = world
            .synth_opt
            .as_ref()
            .map_or(0, DefaultSynth::voice_count);
        assert!(
            voices > 0,
            "the note at tick 0 must sound on the first post-count-in block"
        );
    }

    #[test]
    fn published_snapshot_reads_do_not_block_on_world_lock() {
        // Proof for RT-14: a control-side reader reads the published
        // snapshot while the audio thread holds the AudioWorld mutex for
        // an extended block. If reads required the world lock, the reader
        // would make zero progress until the lock is released.
        let mut world = empty_world();
        world.plugins.instruments[0] = Some(Box::new(PluginHostFake::new()));
        let cell = Arc::new(WorldSnapshotCell::from_pointee(build_world_snapshot(
            &world,
        )));
        let world = Arc::new(Mutex::new(world));

        // Stand in for the audio callback: grab the world lock and hold
        // it for a window during which no control-side lock could win.
        let guard = world.lock().expect("world lock");

        let reader_cell = cell.clone();
        let reader = std::thread::spawn(move || {
            let mut reads = 0u64;
            let start = std::time::Instant::now();
            while start.elapsed() < std::time::Duration::from_millis(50) {
                let snap = reader_cell.load();
                // Touch the data the getters return so the read is real.
                std::hint::black_box(snap.params(0));
                std::hint::black_box(snap.gui_open_count());
                reads += 1;
            }
            reads
        });

        let reads = reader.join().expect("reader joined");
        // The reader completed many lock-free reads while the world mutex
        // was held the whole time.
        assert!(
            reads > 0,
            "control-side reader must read the published snapshot without the world lock"
        );
        drop(guard);
    }
}
