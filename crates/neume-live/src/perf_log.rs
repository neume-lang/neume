//! Persistent, event-sourced live-performance command logs.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use neume_core::ticks::Ticks;
use neume_core::{MidiEvent, Pattern};
use neume_engine::{DEFAULT_PPQ, SchedEvent, TempoMap, Transport};
use neume_rt::{
    AsyncBridgeSnapshot, CallbackLatencySnapshot, ClockDriftSnapshot, DuplexClockMode, Engine,
    RoundTripCalibration,
};
use serde::{Deserialize, Serialize};

use crate::launcher::Launcher;
use crate::param_runtime::Evaluator;
use crate::runtime::{Command, SessionLoadReport, apply_headless_command};
use crate::session::{Group, LaunchQuantize};
use crate::swap::LiveRevisionClassification;
use crate::track::SendMode;
use crate::undo::LauncherTrackState;

/// Maximum command or evidence records retained by one performance-log lane.
pub const DEFAULT_PERFORMANCE_LOG_ENTRY_LIMIT: usize = 65_536;

/// Maximum serialized payload retained by one performance-log lane.
pub const DEFAULT_PERFORMANCE_LOG_BYTE_LIMIT: usize = 64 * 1024 * 1024;

/// Stable identity of one accepted source revision.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RevisionId(pub String);

impl RevisionId {
    /// Construct a revision identity from an owner-generated stable word.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

impl std::fmt::Display for RevisionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Serializable live-revision classification used by performance evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionClassification {
    /// Invalid or inadmissible work left the last known good revision active.
    RejectedLastKnownGood,
    /// Existing per-voice schedule state accepted a sparse revision.
    Sparse,
    /// A prepared full-session transaction accepted the revision.
    FullReload,
}

impl From<LiveRevisionClassification> for RevisionClassification {
    fn from(value: LiveRevisionClassification) -> Self {
        match value {
            LiveRevisionClassification::RejectedLastKnownGood => Self::RejectedLastKnownGood,
            LiveRevisionClassification::Sparse => Self::Sparse,
            LiveRevisionClassification::FullReload => Self::FullReload,
        }
    }
}

/// Deterministic queue decision for one live revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum RevisionQueueAction {
    /// Revision entered the existing bounded owner queue.
    Queued {
        /// Queue depth after insertion.
        depth: u32,
    },
    /// A newer revision replaced an older queued revision.
    Coalesced {
        /// Revision removed from the queue.
        superseded: RevisionId,
    },
    /// Revision was not admitted or was invalidated before commit.
    Dropped {
        /// Stable machine-readable or human-readable reason.
        reason: String,
    },
}

/// Serializable transfer decision from a prepared full-session report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferDecisionEvidence {
    /// Stable state subject rendered from its typed identity.
    pub subject: String,
    /// Preserved, reset, or dropped outcome.
    pub outcome: String,
    /// Deterministic reason for that outcome.
    pub reason: String,
}

/// Serializable projection of the existing full-session transfer report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferReportEvidence {
    /// Typed state decisions in their owner-defined deterministic order.
    pub state: Vec<TransferDecisionEvidence>,
    /// Playing launcher cells preserved by stable identity.
    pub launcher_playing_preserved: usize,
    /// Pending launcher cells preserved by stable identity.
    pub launcher_pending_preserved: usize,
    /// Pending launch times rebased to the candidate grid.
    pub launcher_pending_rebased: usize,
    /// Launcher states that could not be transferred.
    pub launcher_unmatched: usize,
    /// Stateful effects preserved.
    pub effects_preserved: usize,
    /// Effects reset to candidate state.
    pub effects_reset: usize,
    /// Effects dropped from the active world.
    pub effects_dropped: usize,
    /// Active audio cursors preserved.
    pub audio_clips_preserved: usize,
    /// Active audio cursors that could not be transferred.
    pub audio_clips_unmatched: usize,
}

/// One track endpoint installed by a control-thread-prepared sparse swap.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SparseTrackCommitEvidence {
    /// Stable track identity.
    pub track_name: String,
    /// Complete clip-slot endpoint for this track at the boundary.
    pub clip_slots: Vec<Option<crate::Clip>>,
}

/// One prepared step in a sparse cut or crossfade.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SparseCommitStepEvidence {
    /// Exact runtime boundary for this step.
    pub tick: Ticks,
    /// Track endpoints installed at this boundary.
    pub tracks: Vec<SparseTrackCommitEvidence>,
}

/// State installed by one live-revision boundary commit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum RevisionCommitEvidence {
    /// One or more already-prepared sparse swap steps.
    Sparse {
        /// Ordered cut or crossfade endpoints.
        steps: Vec<SparseCommitStepEvidence>,
    },
    /// One atomic topology-changing runtime replacement.
    FullReload {
        /// Exact serializable session projection that became active.
        session: Box<crate::Session>,
        /// Prepared runtime tempo projection swapped at the same boundary.
        runtime_tempo_map: TempoMap,
        /// Playing launcher projection immediately after the commit.
        launcher: Vec<LauncherTrackState>,
        /// Full-reload transfer evidence.
        transfer: TransferReportEvidence,
    },
}

impl From<&SessionLoadReport> for TransferReportEvidence {
    fn from(report: &SessionLoadReport) -> Self {
        Self {
            state: report
                .state
                .entries()
                .iter()
                .map(|entry| TransferDecisionEvidence {
                    subject: format!("{:?}", entry.subject),
                    outcome: format!("{:?}", entry.outcome),
                    reason: format!("{:?}", entry.reason),
                })
                .collect(),
            launcher_playing_preserved: report.launcher.playing_preserved,
            launcher_pending_preserved: report.launcher.pending_preserved,
            launcher_pending_rebased: report.launcher.pending_rebased,
            launcher_unmatched: report.launcher.unmatched.len(),
            effects_preserved: report.mixdown.effects_preserved,
            effects_reset: report.mixdown.effects_reset,
            effects_dropped: report.mixdown.effects_dropped,
            audio_clips_preserved: report.mixdown.audio_clips_preserved,
            audio_clips_unmatched: report.mixdown.unmatched_audio_clips.len(),
        }
    }
}

/// Lifecycle phase published by an existing live adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterLifecyclePhase {
    /// Adapter construction began.
    Starting,
    /// Adapter is active and healthy.
    Active,
    /// Adapter remains active with a reported impairment.
    Degraded,
    /// Adapter stopped normally.
    Stopped,
    /// Adapter failed and is no longer healthy.
    Failed,
}

/// Point at which audio clock evidence was sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioClockEvidencePhase {
    /// Performance recording began.
    Started,
    /// Exact audio streams reopened.
    Reopened,
    /// A physical loopback calibration completed.
    Calibrated,
    /// Performance recording stopped.
    Final,
}

/// Measured audio clock, bridge, and latency facts retained in a performance
/// word.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClockEvidence {
    /// Active physical clock relationship.
    pub mode: DuplexClockMode,
    /// Input progress relative to output transport.
    pub drift: Option<ClockDriftSnapshot>,
    /// Independent-device bridge state.
    pub bridge: Option<AsyncBridgeSnapshot>,
    /// Output callback and backend playback latency.
    pub output_latency: CallbackLatencySnapshot,
    /// Input callback and backend capture latency.
    pub input_latency: Option<CallbackLatencySnapshot>,
    /// Physical output-to-input loopback result when calibrated.
    pub round_trip: Option<RoundTripCalibration>,
}

/// Non-command evidence recorded in the existing performance log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum LiveEvidenceEvent {
    /// Source edit entered the live revision pipeline.
    RevisionAccepted {
        /// Stable revision identity.
        revision_id: RevisionId,
        /// Prior accepted revision, when one exists.
        parent_revision_id: Option<RevisionId>,
        /// Content digest of the edited source.
        source_hash: String,
    },
    /// Compiler and runtime planning classified a revision.
    RevisionClassified {
        /// Stable revision identity.
        revision_id: RevisionId,
        /// Sparse, full, or rejected path.
        classification: RevisionClassification,
    },
    /// Existing queue made an admission, coalescing, or drop decision.
    RevisionQueue {
        /// Stable revision identity.
        revision_id: RevisionId,
        /// Queue decision.
        action: RevisionQueueAction,
    },
    /// Audio boundary made one accepted revision active.
    RevisionBoundaryCommitted {
        /// Stable revision identity.
        revision_id: RevisionId,
        /// Monotonic runtime session revision after commit.
        runtime_revision: u64,
        /// Exact sparse or full-reload state installed at the boundary.
        state: RevisionCommitEvidence,
    },
    /// Existing external-control or runtime adapter changed lifecycle phase.
    AdapterLifecycle {
        /// Stable adapter identity.
        adapter_id: String,
        /// Capability family such as `midi_input`, `osc`, or `audio_output`.
        adapter_kind: String,
        /// New lifecycle phase.
        phase: AdapterLifecyclePhase,
        /// Optional diagnostic detail.
        detail: Option<String>,
    },
    /// Runtime sampled the active audio clock and latency instrumentation.
    AudioClockMeasured {
        /// Measurement boundary.
        phase: AudioClockEvidencePhase,
        /// Complete measured facts available at that boundary.
        evidence: AudioClockEvidence,
    },
}

impl LiveEvidenceEvent {
    fn label(&self) -> String {
        match self {
            Self::RevisionAccepted { revision_id, .. } => {
                format!("revision {revision_id} accepted")
            }
            Self::RevisionClassified {
                revision_id,
                classification,
            } => format!("revision {revision_id} classified {classification:?}"),
            Self::RevisionQueue {
                revision_id,
                action,
            } => format!("revision {revision_id} queue {action:?}"),
            Self::RevisionBoundaryCommitted {
                revision_id,
                runtime_revision,
                ..
            } => format!("revision {revision_id} committed runtime {runtime_revision}"),
            Self::AdapterLifecycle {
                adapter_id, phase, ..
            } => format!("adapter {adapter_id} {phase:?}"),
            Self::AudioClockMeasured { phase, evidence } => {
                format!("audio clock {phase:?} {}", evidence.mode.as_str())
            }
        }
    }
}

/// Timestamped non-command evidence in the existing performance word.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvidenceEntry {
    /// Transport tick sampled by the evidence producer.
    pub tick: Ticks,
    /// Monotonic nanoseconds since recording began.
    pub wall_ns: u64,
    /// Typed evidence event.
    pub event: LiveEvidenceEvent,
}

/// Immutable metadata captured when recording begins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogHeader {
    /// SHA-256 of the `.neu` source at recording start.
    pub source_hash: String,
    /// Content hash of the initial project snapshot.
    pub project_hash: String,
    /// Seed used by deterministic draws.
    pub seed: u64,
    /// Active history revision, when session history is enabled.
    pub head_revision: Option<String>,
    /// Unix epoch timestamp in nanoseconds.
    pub created_ns: u64,
}

impl LogHeader {
    /// Construct a header stamped with the current wall-clock epoch.
    #[must_use]
    pub fn new(
        source_hash: impl Into<String>,
        project_hash: impl Into<String>,
        seed: u64,
        head_revision: Option<String>,
    ) -> Self {
        Self {
            source_hash: source_hash.into(),
            project_hash: project_hash.into(),
            seed,
            head_revision,
            created_ns: epoch_ns(),
        }
    }
}

/// One successfully-delivered deterministic runtime command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Transport tick sampled on the control thread after delivery.
    pub tick: Ticks,
    /// Monotonic nanoseconds since recording began.
    pub wall_ns: u64,
    /// Serializable command word.
    pub cmd: LoggedCommand,
}

/// Serializable mirror of the deterministic [`Command`] subset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
#[allow(missing_docs)]
pub enum LoggedCommand {
    Play,
    Stop,
    Rewind,
    SeekToBar {
        bar: u32,
    },
    SeekToTick {
        tick: Ticks,
    },
    SetBpm {
        bpm: f64,
    },
    SetTempoMap {
        map: TempoMap,
    },
    SetMeter {
        beats_per_bar: u32,
        beat_unit: u32,
    },
    SetLaunchQuantize {
        quantize: LaunchQuantize,
    },
    LaunchClip {
        track: usize,
        scene: usize,
    },
    LaunchScene {
        scene: usize,
    },
    StopTrack {
        track: usize,
    },
    RestoreLauncher {
        states: Vec<LauncherTrackState>,
    },
    ToggleMute {
        track: usize,
    },
    ToggleSolo {
        track: usize,
    },
    ToggleArm {
        track: usize,
    },
    SetMute {
        track: usize,
        mute: bool,
    },
    SetSolo {
        track: usize,
        solo: bool,
    },
    SetArm {
        track: usize,
        arm: bool,
    },
    ClearSends {
        track: usize,
    },
    SetSendEnabledByLast {
        track: usize,
        enabled: bool,
    },
    SetVolume {
        track: usize,
        db: f32,
    },
    SetPan {
        track: usize,
        pan: f32,
    },
    AddSend {
        track: usize,
        target: usize,
        amount_db: f32,
        mode: SendMode,
    },
    RemoveSend {
        track: usize,
        send_index: usize,
    },
    InsertSend {
        track: usize,
        send_index: usize,
        target: usize,
        amount_db: f32,
        mode: SendMode,
        enabled: bool,
    },
    SetSendAmount {
        track: usize,
        send_index: usize,
        amount_db: f32,
    },
    SetSendMode {
        track: usize,
        send_index: usize,
        mode: SendMode,
    },
    SetSendEnabled {
        track: usize,
        send_index: usize,
        enabled: bool,
    },
    SetSynthProgram {
        channel: u8,
        preset: String,
    },
    FireCue {
        name: String,
    },
    SetPluginParam {
        track_idx: usize,
        param_id: u32,
        value: f32,
    },
    SetPluginParamMapping {
        track_idx: usize,
        param_id: u32,
        range: (f32, f32),
        evaluator: Evaluator,
        host_name: String,
        param_name: String,
    },
    RemovePluginParamMapping {
        track_idx: usize,
        param_id: u32,
    },
    AddGroup {
        group: Group,
    },
    RemoveGroup {
        index: usize,
    },
    SetGroupVolume {
        index: usize,
        db: f32,
    },
    SetGroupPan {
        index: usize,
        pan: f32,
    },
    ToggleGroupMute {
        index: usize,
    },
    ToggleGroupSolo {
        index: usize,
    },
    SetClickEnabled {
        enabled: bool,
    },
    SetClickVolume {
        db: f32,
    },
    SetClickFrequency {
        regular: f32,
        accent: f32,
    },
    SetClickAccentOn {
        beat: u32,
    },
    ArmCountIn {
        bars: u32,
    },
    MidiPanic,
}

impl LoggedCommand {
    /// Convert a runtime command when it belongs to the deterministic subset.
    #[must_use]
    pub fn from_command(command: &Command) -> Option<Self> {
        Some(match command {
            Command::Play => Self::Play,
            Command::Stop => Self::Stop,
            Command::Rewind => Self::Rewind,
            Command::SeekToBar { bar } => Self::SeekToBar { bar: *bar },
            Command::SeekToTick { tick } => Self::SeekToTick { tick: *tick },
            Command::SetBpm(bpm) => Self::SetBpm { bpm: *bpm },
            Command::SetTempoMap(map) => Self::SetTempoMap { map: map.clone() },
            Command::SetMeter {
                beats_per_bar,
                beat_unit,
            } => Self::SetMeter {
                beats_per_bar: *beats_per_bar,
                beat_unit: *beat_unit,
            },
            Command::SetLaunchQuantize(quantize) => Self::SetLaunchQuantize {
                quantize: *quantize,
            },
            Command::LaunchClip { track, scene } => Self::LaunchClip {
                track: *track,
                scene: *scene,
            },
            Command::LaunchScene { scene } => Self::LaunchScene { scene: *scene },
            Command::StopTrack { track } => Self::StopTrack { track: *track },
            Command::RestoreLauncher { states } => Self::RestoreLauncher {
                states: states.clone(),
            },
            Command::ToggleMute { track } => Self::ToggleMute { track: *track },
            Command::ToggleSolo { track } => Self::ToggleSolo { track: *track },
            Command::ToggleArm { track } => Self::ToggleArm { track: *track },
            Command::SetMute { track, mute } => Self::SetMute {
                track: *track,
                mute: *mute,
            },
            Command::SetSolo { track, solo } => Self::SetSolo {
                track: *track,
                solo: *solo,
            },
            Command::SetArm { track, arm } => Self::SetArm {
                track: *track,
                arm: *arm,
            },
            Command::ClearSends { track } => Self::ClearSends { track: *track },
            Command::SetSendEnabledByLast { track, enabled } => Self::SetSendEnabledByLast {
                track: *track,
                enabled: *enabled,
            },
            Command::SetVolume { track, db } => Self::SetVolume {
                track: *track,
                db: *db,
            },
            Command::SetPan { track, pan } => Self::SetPan {
                track: *track,
                pan: *pan,
            },
            Command::AddSend {
                track,
                target,
                amount_db,
                mode,
            } => Self::AddSend {
                track: *track,
                target: *target,
                amount_db: *amount_db,
                mode: *mode,
            },
            Command::RemoveSend { track, send_index } => Self::RemoveSend {
                track: *track,
                send_index: *send_index,
            },
            Command::InsertSend {
                track,
                send_index,
                target,
                amount_db,
                mode,
                enabled,
            } => Self::InsertSend {
                track: *track,
                send_index: *send_index,
                target: *target,
                amount_db: *amount_db,
                mode: *mode,
                enabled: *enabled,
            },
            Command::SetSendAmount {
                track,
                send_index,
                amount_db,
            } => Self::SetSendAmount {
                track: *track,
                send_index: *send_index,
                amount_db: *amount_db,
            },
            Command::SetSendMode {
                track,
                send_index,
                mode,
            } => Self::SetSendMode {
                track: *track,
                send_index: *send_index,
                mode: *mode,
            },
            Command::SetSendEnabled {
                track,
                send_index,
                enabled,
            } => Self::SetSendEnabled {
                track: *track,
                send_index: *send_index,
                enabled: *enabled,
            },
            Command::SetSynthProgram { channel, preset } => Self::SetSynthProgram {
                channel: *channel,
                preset: preset.clone(),
            },
            Command::FireCue { name } => Self::FireCue { name: name.clone() },
            Command::SetPluginParam {
                track_idx,
                param_id,
                value,
            } => Self::SetPluginParam {
                track_idx: *track_idx,
                param_id: *param_id,
                value: *value,
            },
            Command::SetPluginParamMapping {
                track_idx,
                param_id,
                range,
                evaluator,
                host_name,
                param_name,
            } => Self::SetPluginParamMapping {
                track_idx: *track_idx,
                param_id: *param_id,
                range: *range,
                evaluator: evaluator.clone(),
                host_name: host_name.clone(),
                param_name: param_name.clone(),
            },
            Command::RemovePluginParamMapping {
                track_idx,
                param_id,
            } => Self::RemovePluginParamMapping {
                track_idx: *track_idx,
                param_id: *param_id,
            },
            Command::AddGroup { group } => Self::AddGroup {
                group: (**group).clone(),
            },
            Command::RemoveGroup { index } => Self::RemoveGroup { index: *index },
            Command::SetGroupVolume { index, db } => Self::SetGroupVolume {
                index: *index,
                db: *db,
            },
            Command::SetGroupPan { index, pan } => Self::SetGroupPan {
                index: *index,
                pan: *pan,
            },
            Command::ToggleGroupMute { index } => Self::ToggleGroupMute { index: *index },
            Command::ToggleGroupSolo { index } => Self::ToggleGroupSolo { index: *index },
            Command::SetClickEnabled(enabled) => Self::SetClickEnabled { enabled: *enabled },
            Command::SetClickVolume(db) => Self::SetClickVolume { db: *db },
            Command::SetClickFrequency { regular, accent } => Self::SetClickFrequency {
                regular: *regular,
                accent: *accent,
            },
            Command::SetClickAccentOn(beat) => Self::SetClickAccentOn { beat: *beat },
            Command::ArmCountIn(bars) => Self::ArmCountIn { bars: *bars },
            Command::MidiPanic => Self::MidiPanic,
            Command::SetClockAuthority(_)
            | Command::SetClockQuantum(_)
            | Command::AddEffect { .. }
            | Command::RemoveEffect { .. }
            | Command::SetEffectEnabled { .. }
            | Command::ClearEffects { .. }
            | Command::SetSynthTuning { .. }
            | Command::CommitSessionLoad(_) => return None,
        })
    }

    /// Convert back to the runtime command consumed by headless replay.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn to_command(&self) -> Command {
        match self {
            Self::Play => Command::Play,
            Self::Stop => Command::Stop,
            Self::Rewind => Command::Rewind,
            Self::SeekToBar { bar } => Command::SeekToBar { bar: *bar },
            Self::SeekToTick { tick } => Command::SeekToTick { tick: *tick },
            Self::SetBpm { bpm } => Command::SetBpm(*bpm),
            Self::SetTempoMap { map } => Command::SetTempoMap(map.clone()),
            Self::SetMeter {
                beats_per_bar,
                beat_unit,
            } => Command::SetMeter {
                beats_per_bar: *beats_per_bar,
                beat_unit: *beat_unit,
            },
            Self::SetLaunchQuantize { quantize } => Command::SetLaunchQuantize(*quantize),
            Self::LaunchClip { track, scene } => Command::LaunchClip {
                track: *track,
                scene: *scene,
            },
            Self::LaunchScene { scene } => Command::LaunchScene { scene: *scene },
            Self::StopTrack { track } => Command::StopTrack { track: *track },
            Self::RestoreLauncher { states } => Command::RestoreLauncher {
                states: states.clone(),
            },
            Self::ToggleMute { track } => Command::ToggleMute { track: *track },
            Self::ToggleSolo { track } => Command::ToggleSolo { track: *track },
            Self::ToggleArm { track } => Command::ToggleArm { track: *track },
            Self::SetMute { track, mute } => Command::SetMute {
                track: *track,
                mute: *mute,
            },
            Self::SetSolo { track, solo } => Command::SetSolo {
                track: *track,
                solo: *solo,
            },
            Self::SetArm { track, arm } => Command::SetArm {
                track: *track,
                arm: *arm,
            },
            Self::ClearSends { track } => Command::ClearSends { track: *track },
            Self::SetSendEnabledByLast { track, enabled } => Command::SetSendEnabledByLast {
                track: *track,
                enabled: *enabled,
            },
            Self::SetVolume { track, db } => Command::SetVolume {
                track: *track,
                db: *db,
            },
            Self::SetPan { track, pan } => Command::SetPan {
                track: *track,
                pan: *pan,
            },
            Self::AddSend {
                track,
                target,
                amount_db,
                mode,
            } => Command::AddSend {
                track: *track,
                target: *target,
                amount_db: *amount_db,
                mode: *mode,
            },
            Self::RemoveSend { track, send_index } => Command::RemoveSend {
                track: *track,
                send_index: *send_index,
            },
            Self::InsertSend {
                track,
                send_index,
                target,
                amount_db,
                mode,
                enabled,
            } => Command::InsertSend {
                track: *track,
                send_index: *send_index,
                target: *target,
                amount_db: *amount_db,
                mode: *mode,
                enabled: *enabled,
            },
            Self::SetSendAmount {
                track,
                send_index,
                amount_db,
            } => Command::SetSendAmount {
                track: *track,
                send_index: *send_index,
                amount_db: *amount_db,
            },
            Self::SetSendMode {
                track,
                send_index,
                mode,
            } => Command::SetSendMode {
                track: *track,
                send_index: *send_index,
                mode: *mode,
            },
            Self::SetSendEnabled {
                track,
                send_index,
                enabled,
            } => Command::SetSendEnabled {
                track: *track,
                send_index: *send_index,
                enabled: *enabled,
            },
            Self::SetSynthProgram { channel, preset } => Command::SetSynthProgram {
                channel: *channel,
                preset: preset.clone(),
            },
            Self::FireCue { name } => Command::FireCue { name: name.clone() },
            Self::SetPluginParam {
                track_idx,
                param_id,
                value,
            } => Command::SetPluginParam {
                track_idx: *track_idx,
                param_id: *param_id,
                value: *value,
            },
            Self::SetPluginParamMapping {
                track_idx,
                param_id,
                range,
                evaluator,
                host_name,
                param_name,
            } => Command::SetPluginParamMapping {
                track_idx: *track_idx,
                param_id: *param_id,
                range: *range,
                evaluator: evaluator.clone(),
                host_name: host_name.clone(),
                param_name: param_name.clone(),
            },
            Self::RemovePluginParamMapping {
                track_idx,
                param_id,
            } => Command::RemovePluginParamMapping {
                track_idx: *track_idx,
                param_id: *param_id,
            },
            Self::AddGroup { group } => Command::AddGroup {
                group: Box::new(group.clone()),
            },
            Self::RemoveGroup { index } => Command::RemoveGroup { index: *index },
            Self::SetGroupVolume { index, db } => Command::SetGroupVolume {
                index: *index,
                db: *db,
            },
            Self::SetGroupPan { index, pan } => Command::SetGroupPan {
                index: *index,
                pan: *pan,
            },
            Self::ToggleGroupMute { index } => Command::ToggleGroupMute { index: *index },
            Self::ToggleGroupSolo { index } => Command::ToggleGroupSolo { index: *index },
            Self::SetClickEnabled { enabled } => Command::SetClickEnabled(*enabled),
            Self::SetClickVolume { db } => Command::SetClickVolume(*db),
            Self::SetClickFrequency { regular, accent } => Command::SetClickFrequency {
                regular: *regular,
                accent: *accent,
            },
            Self::SetClickAccentOn { beat } => Command::SetClickAccentOn(*beat),
            Self::ArmCountIn { bars } => Command::ArmCountIn(*bars),
            Self::MidiPanic => Command::MidiPanic,
        }
    }

    /// Stable human-readable transcript label.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Play => "play".to_owned(),
            Self::Stop => "stop".to_owned(),
            Self::Rewind => "rewind".to_owned(),
            Self::SeekToBar { bar } => format!("seek bar {bar}"),
            Self::SeekToTick { tick } => format!("seek tick {tick}"),
            Self::SetBpm { bpm } => format!("bpm {bpm}"),
            Self::SetTempoMap { .. } => "tempo map".to_owned(),
            Self::SetMeter {
                beats_per_bar,
                beat_unit,
            } => format!("meter {beats_per_bar}/{beat_unit}"),
            Self::SetLaunchQuantize { quantize } => format!("quantize {quantize:?}"),
            Self::LaunchClip { track, scene } => format!("launch clip {track}:{scene}"),
            Self::LaunchScene { scene } => format!("launch scene {scene}"),
            Self::StopTrack { track } => format!("stop track {track}"),
            Self::RestoreLauncher { .. } => "restore launcher".to_owned(),
            Self::ToggleMute { track } => format!("toggle mute {track}"),
            Self::ToggleSolo { track } => format!("toggle solo {track}"),
            Self::ToggleArm { track } => format!("toggle arm {track}"),
            Self::SetMute { track, mute } => format!("mute {track} {mute}"),
            Self::SetSolo { track, solo } => format!("solo {track} {solo}"),
            Self::SetArm { track, arm } => format!("arm {track} {arm}"),
            Self::ClearSends { track } => format!("clear sends {track}"),
            Self::SetSendEnabledByLast { track, enabled } => {
                format!("last send {track} enabled {enabled}")
            }
            Self::SetVolume { track, db } => format!("volume {track} {db} dB"),
            Self::SetPan { track, pan } => format!("pan {track} {pan}"),
            Self::AddSend { track, target, .. } => format!("send add {track} -> {target}"),
            Self::RemoveSend { track, send_index } => {
                format!("send remove {track}:{send_index}")
            }
            Self::InsertSend {
                track, send_index, ..
            } => {
                format!("send insert {track}:{send_index}")
            }
            Self::SetSendAmount {
                track, send_index, ..
            } => format!("send amount {track}:{send_index}"),
            Self::SetSendMode {
                track, send_index, ..
            } => format!("send mode {track}:{send_index}"),
            Self::SetSendEnabled {
                track,
                send_index,
                enabled,
            } => format!("send enabled {track}:{send_index} {enabled}"),
            Self::SetSynthProgram { channel, preset } => {
                format!("synth program {channel} {preset}")
            }
            Self::FireCue { name } => format!("cue {name}"),
            Self::SetPluginParam {
                track_idx,
                param_id,
                value,
            } => format!("plugin param {track_idx}:{param_id} {value}"),
            Self::SetPluginParamMapping {
                track_idx,
                param_id,
                ..
            } => format!("plugin map {track_idx}:{param_id}"),
            Self::RemovePluginParamMapping {
                track_idx,
                param_id,
            } => format!("plugin unmap {track_idx}:{param_id}"),
            Self::AddGroup { group } => format!("group add {}", group.name),
            Self::RemoveGroup { index } => format!("group remove {index}"),
            Self::SetGroupVolume { index, db } => format!("group volume {index} {db} dB"),
            Self::SetGroupPan { index, pan } => format!("group pan {index} {pan}"),
            Self::ToggleGroupMute { index } => format!("group mute {index}"),
            Self::ToggleGroupSolo { index } => format!("group solo {index}"),
            Self::SetClickEnabled { enabled } => format!("click {enabled}"),
            Self::SetClickVolume { db } => format!("click volume {db} dB"),
            Self::SetClickFrequency { regular, accent } => {
                format!("click frequency {regular}/{accent} Hz")
            }
            Self::SetClickAccentOn { beat } => format!("click accent {beat}"),
            Self::ArmCountIn { bars } => format!("count-in {bars} bars"),
            Self::MidiPanic => "midi panic".to_owned(),
        }
    }
}

/// Bounded append-only lane inside one performance word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundedLog<T> {
    entry_limit: usize,
    byte_limit: usize,
    dropped: u64,
    retained_bytes: usize,
    items: VecDeque<T>,
}

impl<T> BoundedLog<T>
where
    T: Serialize,
{
    fn new(entry_limit: usize, byte_limit: usize) -> Self {
        Self {
            entry_limit: entry_limit.max(1),
            byte_limit: byte_limit.max(1),
            dropped: 0,
            retained_bytes: 0,
            items: VecDeque::new(),
        }
    }

    pub(crate) fn push(&mut self, item: T) -> bool {
        let item_bytes = serialized_size(&item);
        if self.entry_limit == 0 || item_bytes > self.byte_limit {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        while self.items.len() >= self.entry_limit
            || self.retained_bytes.saturating_add(item_bytes) > self.byte_limit
        {
            let Some(removed) = self.items.pop_front() else {
                break;
            };
            self.retained_bytes = self
                .retained_bytes
                .saturating_sub(serialized_size(&removed));
            self.dropped = self.dropped.saturating_add(1);
        }
        self.items.push_back(item);
        self.retained_bytes = self.retained_bytes.saturating_add(item_bytes);
        true
    }

    fn normalize_after_load(&mut self) {
        self.entry_limit = self.entry_limit.max(1);
        self.byte_limit = self.byte_limit.max(1);
        self.retained_bytes = self.items.iter().map(serialized_size).sum();
        while self.items.len() > self.entry_limit || self.retained_bytes > self.byte_limit {
            let Some(removed) = self.items.pop_front() else {
                break;
            };
            self.retained_bytes = self
                .retained_bytes
                .saturating_sub(serialized_size(&removed));
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// Retained records in append order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &T> {
        self.items.iter()
    }

    /// Adjacent retained records, used by ordering invariants.
    pub fn windows(&self, size: usize) -> impl Iterator<Item = Vec<&T>> {
        assert!(size != 0, "window size must be non-zero");
        let window_count = if self.items.len() < size {
            0
        } else {
            self.items.len() - size + 1
        };
        (0..window_count).map(move |start| {
            (start..start + size)
                .map(|index| &self.items[index])
                .collect()
        })
    }

    /// Most recently retained record.
    #[must_use]
    pub fn last(&self) -> Option<&T> {
        self.items.back()
    }

    /// Number of retained records.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether no records are retained.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Records evicted or refused by the configured bounds.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Approximate retained serialized bytes.
    #[must_use]
    pub const fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }

    /// Configured record bound.
    #[must_use]
    pub const fn entry_limit(&self) -> usize {
        self.entry_limit
    }

    /// Configured serialized-byte bound.
    #[must_use]
    pub const fn byte_limit(&self) -> usize {
        self.byte_limit
    }
}

impl<T> std::ops::Index<usize> for BoundedLog<T> {
    type Output = T;

    fn index(&self, index: usize) -> &Self::Output {
        &self.items[index]
    }
}

fn serialized_size<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |encoded| encoded.len())
}

/// Complete append-only performance word.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceLog {
    /// Recording metadata.
    pub header: LogHeader,
    /// Commands in successful delivery order.
    pub(crate) entries: BoundedLog<LogEntry>,
    /// Live-revision and adapter evidence in publication order.
    pub(crate) evidence: BoundedLog<EvidenceEntry>,
}

impl PerformanceLog {
    /// Construct an empty armed log.
    #[must_use]
    pub fn new(header: LogHeader) -> Self {
        Self {
            header,
            entries: BoundedLog::new(
                DEFAULT_PERFORMANCE_LOG_ENTRY_LIMIT,
                DEFAULT_PERFORMANCE_LOG_BYTE_LIMIT,
            ),
            evidence: BoundedLog::new(
                DEFAULT_PERFORMANCE_LOG_ENTRY_LIMIT,
                DEFAULT_PERFORMANCE_LOG_BYTE_LIMIT,
            ),
        }
    }

    /// Construct an empty log with explicit per-lane bounds.
    #[must_use]
    pub fn with_limits(header: LogHeader, entry_limit: usize, byte_limit: usize) -> Self {
        Self {
            header,
            entries: BoundedLog::new(entry_limit, byte_limit),
            evidence: BoundedLog::new(entry_limit, byte_limit),
        }
    }

    /// Append one successfully delivered deterministic command.
    pub fn push_command(&mut self, entry: LogEntry) -> bool {
        self.entries.push(entry)
    }

    /// Append one live-revision or adapter evidence event.
    pub fn push_evidence(&mut self, entry: EvidenceEntry) -> bool {
        self.evidence.push(entry)
    }

    /// Retained deterministic commands.
    #[must_use]
    pub const fn entries(&self) -> &BoundedLog<LogEntry> {
        &self.entries
    }

    /// Retained live-revision and adapter evidence.
    #[must_use]
    pub const fn evidence(&self) -> &BoundedLog<EvidenceEntry> {
        &self.evidence
    }

    /// Whether either bounded lane lost information.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.entries.dropped() != 0 || self.evidence.dropped() != 0
    }

    /// Persist this log as deterministic pretty JSON.
    pub fn save(&self, path: &Path) -> Result<(), PerfLogError> {
        let writer = BufWriter::new(File::create(path)?);
        serde_json::to_writer_pretty(writer, self)?;
        Ok(())
    }

    /// Read a `.neume-perf` JSON file.
    pub fn load(path: &Path) -> Result<Self, PerfLogError> {
        let reader = BufReader::new(File::open(path)?);
        let mut log: Self = serde_json::from_reader(reader)?;
        log.entries.normalize_after_load();
        log.evidence.normalize_after_load();
        Ok(log)
    }
}

/// Terminal replay status for one accepted source revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayedRevisionStatus {
    /// Accepted evidence had no later terminal event.
    Accepted,
    /// Revision reached the existing bounded queue.
    Queued,
    /// A newer revision coalesced this revision away.
    Coalesced,
    /// Revision was dropped before a boundary commit.
    Dropped,
    /// Compiler or runtime classification rejected the revision.
    Rejected,
    /// Revision became the sounding owner at an audio boundary.
    Committed,
}

/// Deterministic replay outcome for one stable revision identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayedRevision {
    /// Stable revision identity.
    pub revision_id: RevisionId,
    /// Final update classification, when published.
    pub classification: Option<RevisionClassification>,
    /// Terminal replay status.
    pub status: ReplayedRevisionStatus,
}

/// Final lifecycle projection for one adapter identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayedAdapterState {
    /// Capability family published by the adapter.
    pub adapter_kind: String,
    /// Last observed phase.
    pub phase: AdapterLifecyclePhase,
    /// Last diagnostic detail.
    pub detail: Option<String>,
}

/// Deterministic headless replay result.
#[derive(Clone, Debug)]
pub struct ReplayResult {
    pattern: Pattern<MidiEvent>,
    bpm: f64,
    end_tick: Ticks,
    transcript: Vec<String>,
    revisions: Vec<ReplayedRevision>,
    active_revision: Option<RevisionId>,
    adapters: BTreeMap<String, ReplayedAdapterState>,
    final_session: crate::Session,
    transport_playing: bool,
}

impl ReplayResult {
    /// Write replayed notes through the existing Standard MIDI File writer.
    pub fn write_midi(&self, path: &Path) -> Result<(), PerfLogError> {
        neume_output::write_midi(
            &self.pattern,
            path,
            self.bpm,
            DEFAULT_PPQ,
            "performance",
            &[],
            Some(self.end_tick.max(1)),
        )?;
        Ok(())
    }

    /// Human-readable applied-command transcript.
    #[must_use]
    pub fn transcript(&self) -> &[String] {
        &self.transcript
    }

    /// Replayed note pattern.
    #[must_use]
    pub fn pattern(&self) -> &Pattern<MidiEvent> {
        &self.pattern
    }

    /// Accepted revisions in deterministic identity order.
    #[must_use]
    pub fn revisions(&self) -> &[ReplayedRevision] {
        &self.revisions
    }

    /// Revision that owned the final sounding state.
    #[must_use]
    pub fn active_revision(&self) -> Option<&RevisionId> {
        self.active_revision.as_ref()
    }

    /// Final adapter lifecycle projection keyed by stable adapter identity.
    #[must_use]
    pub const fn adapters(&self) -> &BTreeMap<String, ReplayedAdapterState> {
        &self.adapters
    }

    /// Final sounding session projection after every committed revision.
    #[must_use]
    pub const fn final_session(&self) -> &crate::Session {
        &self.final_session
    }

    /// Whether replay left the transport rolling.
    #[must_use]
    pub const fn transport_playing(&self) -> bool {
        self.transport_playing
    }
}

/// Performance-log persistence or replay failure.
#[derive(Debug, thiserror::Error)]
pub enum PerfLogError {
    /// File access failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Invalid JSON log.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// Invalid neume source or session.
    #[error("cannot replay source: {0}")]
    Source(String),
    /// Source bytes do not match the recording header.
    #[error("source hash mismatch: log expects {expected}, got {actual}")]
    SourceHash {
        /// Header hash.
        expected: String,
        /// Supplied source hash.
        actual: String,
    },
    /// MIDI writer failure.
    #[error(transparent)]
    Midi(#[from] neume_output::MidiWriteError),
    /// A scheduled note could not be represented.
    #[error("cannot materialize replay event: {0}")]
    Event(String),
    /// A bounded lane evicted evidence required for deterministic replay.
    #[error(
        "performance log is truncated ({commands} command record(s), {evidence} evidence record(s) dropped)"
    )]
    Truncated {
        /// Dropped command records.
        commands: u64,
        /// Dropped evidence records.
        evidence: u64,
    },
    /// Live evidence violated its deterministic revision protocol.
    #[error("invalid live evidence: {0}")]
    Evidence(String),
}

/// Replay a command word against the existing headless runtime abstractions.
pub fn replay(log: &PerformanceLog, source: &str) -> Result<ReplayResult, PerfLogError> {
    replay_with_scheduler(log, source, neume_dsl::schedule)
}

/// Replay with the application's scheduler and its runtime provider attachments.
pub fn replay_with_scheduler(
    log: &PerformanceLog,
    source: &str,
    scheduler: impl FnOnce(&neume_dsl::Program) -> Result<neume_dsl::Schedule, neume_dsl::ScheduleError>,
) -> Result<ReplayResult, PerfLogError> {
    if log.is_truncated() {
        return Err(PerfLogError::Truncated {
            commands: log.entries.dropped(),
            evidence: log.evidence.dropped(),
        });
    }

    let actual_hash = crate::sha256_hex(source.as_bytes());
    if !log.header.source_hash.is_empty() && log.header.source_hash != actual_hash {
        return Err(PerfLogError::SourceHash {
            expected: log.header.source_hash.clone(),
            actual: actual_hash,
        });
    }

    let program =
        neume_dsl::parse(source).map_err(|errors| PerfLogError::Source(format!("{errors:?}")))?;
    let schedule = scheduler(&program).map_err(|error| PerfLogError::Source(error.to_string()))?;
    let bpm = schedule.bpm;
    let mut session =
        crate::from_program_with_scheduler(&program, "performance replay", |_| Ok(schedule))
            .map_err(|error| PerfLogError::Source(error.to_string()))?;
    let transport = Transport::new();
    transport.set_ppq(DEFAULT_PPQ);
    transport.set_meter(session.meter.beats_per_bar, session.meter.beat_unit);
    transport.set_cycle_ticks(session.bar_ticks(transport.ppq()));
    transport.set_bpm(bpm);
    let engine = Engine::new(transport.clone());
    let mut launcher = Launcher::new();
    let mut transcript = Vec::with_capacity(log.entries.len() + log.evidence.len());
    let timeline = replay_timeline(log);
    let max_logged_tick = timeline.last().map_or(0, ReplayTimelineItem::tick);
    let final_is_stop = timeline.last().is_some_and(|item| {
        matches!(
            item,
            ReplayTimelineItem::Command(entry, _)
                if matches!(
                    entry.cmd,
                    LoggedCommand::Stop | LoggedCommand::Rewind | LoggedCommand::MidiPanic
                )
        )
    });
    let mut revisions = BTreeMap::<RevisionId, RevisionReplayRecord>::new();
    let mut active_revision = None;
    let mut adapters = BTreeMap::new();
    let mut last_runtime_revision = None;
    let mut rendered_events = Vec::new();
    let mut segment_start = 0;
    let mut cursor = 0;
    let mut index = 0usize;
    while index < timeline.len() {
        let tick = timeline[index].tick();
        flush_launches_before(&mut launcher, &session, &engine, tick, &mut cursor);
        transport.set_tick(tick);
        while index < timeline.len() && timeline[index].tick() == tick {
            match timeline[index] {
                ReplayTimelineItem::Command(entry, _) => {
                    apply_headless_command(
                        entry.cmd.to_command(),
                        &transport,
                        &engine,
                        &mut launcher,
                        &mut session,
                    );
                    transcript.push(format!(
                        "{:>10}  +{:>10}ns  {}",
                        entry.tick,
                        entry.wall_ns,
                        entry.cmd.label()
                    ));
                }
                ReplayTimelineItem::Evidence(entry, _) => {
                    match &entry.event {
                        LiveEvidenceEvent::RevisionAccepted {
                            revision_id,
                            parent_revision_id,
                            source_hash,
                        } => {
                            if revisions.contains_key(revision_id) {
                                return Err(evidence_error(format!(
                                    "revision {revision_id} was accepted more than once"
                                )));
                            }
                            revisions.insert(
                                revision_id.clone(),
                                RevisionReplayRecord {
                                    parent_revision_id: parent_revision_id.clone(),
                                    source_hash: source_hash.clone(),
                                    classification: None,
                                    status: ReplayedRevisionStatus::Accepted,
                                },
                            );
                        }
                        LiveEvidenceEvent::RevisionClassified {
                            revision_id,
                            classification,
                        } => {
                            let revision = revision_mut(&mut revisions, revision_id)?;
                            if revision.classification.replace(*classification).is_some() {
                                return Err(evidence_error(format!(
                                    "revision {revision_id} was classified more than once"
                                )));
                            }
                            if *classification == RevisionClassification::RejectedLastKnownGood {
                                revision.status = ReplayedRevisionStatus::Rejected;
                            }
                        }
                        LiveEvidenceEvent::RevisionQueue {
                            revision_id,
                            action,
                        } => match action {
                            RevisionQueueAction::Queued { .. } => {
                                let revision = revision_mut(&mut revisions, revision_id)?;
                                if revision.status != ReplayedRevisionStatus::Accepted {
                                    return Err(invalid_transition(revision_id, revision.status));
                                }
                                revision.status = ReplayedRevisionStatus::Queued;
                            }
                            RevisionQueueAction::Coalesced { superseded } => {
                                let superseded_revision = revision_mut(&mut revisions, superseded)?;
                                if !matches!(
                                    superseded_revision.status,
                                    ReplayedRevisionStatus::Accepted
                                        | ReplayedRevisionStatus::Queued
                                ) {
                                    return Err(invalid_transition(
                                        superseded,
                                        superseded_revision.status,
                                    ));
                                }
                                superseded_revision.status = ReplayedRevisionStatus::Coalesced;
                                let revision = revision_mut(&mut revisions, revision_id)?;
                                if revision.status != ReplayedRevisionStatus::Accepted {
                                    return Err(invalid_transition(revision_id, revision.status));
                                }
                                revision.status = ReplayedRevisionStatus::Queued;
                            }
                            RevisionQueueAction::Dropped { .. } => {
                                let revision = revision_mut(&mut revisions, revision_id)?;
                                if matches!(
                                    revision.status,
                                    ReplayedRevisionStatus::Coalesced
                                        | ReplayedRevisionStatus::Committed
                                ) {
                                    return Err(invalid_transition(revision_id, revision.status));
                                }
                                if revision.status != ReplayedRevisionStatus::Rejected {
                                    revision.status = ReplayedRevisionStatus::Dropped;
                                }
                            }
                        },
                        LiveEvidenceEvent::RevisionBoundaryCommitted {
                            revision_id,
                            runtime_revision,
                            state,
                        } => {
                            let revision = revision_mut(&mut revisions, revision_id)?;
                            if !matches!(
                                revision.classification,
                                Some(
                                    RevisionClassification::Sparse
                                        | RevisionClassification::FullReload
                                )
                            ) || !matches!(
                                revision.status,
                                ReplayedRevisionStatus::Accepted | ReplayedRevisionStatus::Queued
                            ) {
                                return Err(invalid_transition(revision_id, revision.status));
                            }
                            if last_runtime_revision
                                .is_some_and(|previous| *runtime_revision <= previous)
                            {
                                return Err(evidence_error(format!(
                                    "runtime revision {runtime_revision} does not follow the prior commit"
                                )));
                            }

                            append_replay_segment(
                                &engine,
                                segment_start,
                                tick,
                                &mut rendered_events,
                            )?;
                            match state {
                                RevisionCommitEvidence::Sparse { .. } => {}
                                RevisionCommitEvidence::FullReload {
                                    session: candidate,
                                    runtime_tempo_map,
                                    launcher: candidate_launcher,
                                    ..
                                } => {
                                    engine.cut_schedule_generation().ok_or_else(|| {
                                        evidence_error("schedule generation space was exhausted")
                                    })?;
                                    launcher.clear();
                                    session = candidate.as_ref().clone();
                                    transport.set_meter(
                                        session.meter.beats_per_bar,
                                        session.meter.beat_unit,
                                    );
                                    transport.set_cycle_ticks(session.bar_ticks(transport.ppq()));
                                    transport.set_tempo_map(runtime_tempo_map.clone());
                                    apply_headless_command(
                                        Command::RestoreLauncher {
                                            states: candidate_launcher.clone(),
                                        },
                                        &transport,
                                        &engine,
                                        &mut launcher,
                                        &mut session,
                                    );
                                }
                            }
                            segment_start = tick;
                            cursor = tick;
                            revision.status = ReplayedRevisionStatus::Committed;
                            active_revision = Some(revision_id.clone());
                            last_runtime_revision = Some(*runtime_revision);
                        }
                        LiveEvidenceEvent::AdapterLifecycle {
                            adapter_id,
                            adapter_kind,
                            phase,
                            detail,
                        } => {
                            adapters.insert(
                                adapter_id.clone(),
                                ReplayedAdapterState {
                                    adapter_kind: adapter_kind.clone(),
                                    phase: *phase,
                                    detail: detail.clone(),
                                },
                            );
                        }
                        LiveEvidenceEvent::AudioClockMeasured { .. } => {}
                    }
                    transcript.push(format!(
                        "{:>10}  +{:>10}ns  {}",
                        entry.tick,
                        entry.wall_ns,
                        entry.event.label()
                    ));
                }
                ReplayTimelineItem::SparseStep(step, _, _) => {
                    append_replay_segment(&engine, segment_start, tick, &mut rendered_events)?;
                    for endpoint in &step.tracks {
                        let track = session
                            .tracks
                            .iter_mut()
                            .find(|track| track.name == endpoint.track_name)
                            .ok_or_else(|| {
                                evidence_error(format!(
                                    "sparse commit references unknown track `{}`",
                                    endpoint.track_name
                                ))
                            })?;
                        track.clip_slots.clone_from(&endpoint.clip_slots);
                    }
                    segment_start = tick;
                    cursor = tick;
                }
            }
            index += 1;
        }
        launcher.flush(&session, &engine, tick);
        cursor = cursor.max(tick);
    }
    let end_tick = if final_is_stop {
        max_logged_tick.saturating_add(1)
    } else {
        max_logged_tick.saturating_add(session.bar_ticks(DEFAULT_PPQ))
    };
    flush_launches_through(&mut launcher, &session, &engine, end_tick, &mut cursor);
    append_replay_segment(
        &engine,
        segment_start,
        end_tick.saturating_add(1),
        &mut rendered_events,
    )?;
    let pattern = Pattern::from_events(rendered_events, "performance");
    let revisions = revisions
        .into_iter()
        .map(|(revision_id, record)| ReplayedRevision {
            revision_id,
            classification: record.classification,
            status: record.status,
        })
        .collect();
    Ok(ReplayResult {
        pattern,
        bpm,
        end_tick,
        transcript,
        revisions,
        active_revision,
        adapters,
        final_session: session,
        transport_playing: transport.is_playing(),
    })
}

#[derive(Clone, Copy)]
enum ReplayTimelineItem<'a> {
    Command(&'a LogEntry, usize),
    Evidence(&'a EvidenceEntry, usize),
    SparseStep(&'a SparseCommitStepEvidence, &'a EvidenceEntry, usize),
}

impl ReplayTimelineItem<'_> {
    fn tick(&self) -> Ticks {
        match self {
            Self::Command(entry, _) => entry.tick.max(0),
            Self::Evidence(entry, _) => entry.tick.max(0),
            Self::SparseStep(step, _, _) => step.tick.max(0),
        }
    }

    fn sort_key(&self) -> (Ticks, u64, u8, usize) {
        match self {
            Self::Command(entry, index) => (entry.tick.max(0), entry.wall_ns, 0, *index),
            Self::Evidence(entry, index) => (entry.tick.max(0), entry.wall_ns, 1, *index),
            Self::SparseStep(step, entry, step_index) => {
                (step.tick.max(0), entry.wall_ns, 2, *step_index)
            }
        }
    }
}

fn replay_timeline(log: &PerformanceLog) -> Vec<ReplayTimelineItem<'_>> {
    let sparse_steps = log
        .evidence
        .iter()
        .map(|entry| match &entry.event {
            LiveEvidenceEvent::RevisionBoundaryCommitted {
                state: RevisionCommitEvidence::Sparse { steps },
                ..
            } => steps.len(),
            _ => 0,
        })
        .sum::<usize>();
    let mut timeline = Vec::with_capacity(log.entries.len() + log.evidence.len() + sparse_steps);
    timeline.extend(
        log.entries
            .iter()
            .enumerate()
            .map(|(index, entry)| ReplayTimelineItem::Command(entry, index)),
    );
    timeline.extend(
        log.evidence
            .iter()
            .enumerate()
            .map(|(index, entry)| ReplayTimelineItem::Evidence(entry, index)),
    );
    for entry in log.evidence.iter() {
        if let LiveEvidenceEvent::RevisionBoundaryCommitted {
            state: RevisionCommitEvidence::Sparse { steps },
            ..
        } = &entry.event
        {
            timeline.extend(
                steps.iter().enumerate().map(|(step_index, step)| {
                    ReplayTimelineItem::SparseStep(step, entry, step_index)
                }),
            );
        }
    }
    timeline.sort_by_key(ReplayTimelineItem::sort_key);
    timeline
}

struct RevisionReplayRecord {
    #[allow(dead_code)]
    parent_revision_id: Option<RevisionId>,
    #[allow(dead_code)]
    source_hash: String,
    classification: Option<RevisionClassification>,
    status: ReplayedRevisionStatus,
}

fn revision_mut<'a>(
    revisions: &'a mut BTreeMap<RevisionId, RevisionReplayRecord>,
    revision_id: &RevisionId,
) -> Result<&'a mut RevisionReplayRecord, PerfLogError> {
    revisions
        .get_mut(revision_id)
        .ok_or_else(|| evidence_error(format!("revision {revision_id} was not accepted")))
}

fn invalid_transition(revision_id: &RevisionId, status: ReplayedRevisionStatus) -> PerfLogError {
    evidence_error(format!(
        "revision {revision_id} cannot transition from {status:?}"
    ))
}

fn evidence_error(detail: impl Into<String>) -> PerfLogError {
    PerfLogError::Evidence(detail.into())
}

fn append_replay_segment(
    engine: &Engine,
    start: Ticks,
    end: Ticks,
    rendered_events: &mut Vec<MidiEvent>,
) -> Result<(), PerfLogError> {
    if end <= start {
        return Ok(());
    }
    let dispatched = engine.pump_block_window(start, end, u32::MAX);
    let segment = dispatched_to_pattern(dispatched, end)?;
    rendered_events.extend(segment.events().iter().copied());
    Ok(())
}

fn flush_launches_before(
    launcher: &mut Launcher,
    session: &crate::Session,
    engine: &Engine,
    before: Ticks,
    cursor: &mut Ticks,
) {
    while let Some(next) = launcher.next_pending_tick() {
        if next >= before {
            break;
        }
        launcher.flush(session, engine, next);
        *cursor = (*cursor).max(next);
    }
}

fn flush_launches_through(
    launcher: &mut Launcher,
    session: &crate::Session,
    engine: &Engine,
    through: Ticks,
    cursor: &mut Ticks,
) {
    while let Some(next) = launcher.next_pending_tick() {
        if next > through {
            break;
        }
        launcher.flush(session, engine, next);
        *cursor = (*cursor).max(next);
    }
}

fn dispatched_to_pattern(
    mut dispatched: Vec<neume_engine::DispatchedEvent>,
    end_tick: Ticks,
) -> Result<Pattern<MidiEvent>, PerfLogError> {
    type NoteKey = (String, u8, u8);

    dispatched.sort_by_key(|event| event.tick);
    let mut active: HashMap<NoteKey, VecDeque<(Ticks, u8)>> = HashMap::new();
    let mut notes = Vec::new();
    for event in dispatched {
        match event.event {
            SchedEvent::NoteOn {
                channel,
                key,
                velocity,
                destination,
            } if velocity > 0 => {
                active
                    .entry((destination.to_string(), channel, key))
                    .or_default()
                    .push_back((event.tick, velocity));
            }
            SchedEvent::NoteOff {
                channel,
                key,
                destination,
                ..
            }
            | SchedEvent::NoteOn {
                channel,
                key,
                velocity: 0,
                destination,
            } => {
                let note_key = (destination.to_string(), channel, key);
                let Some(queue) = active.get_mut(&note_key) else {
                    continue;
                };
                let Some((start, velocity)) = queue.pop_front() else {
                    continue;
                };
                notes.push(
                    MidiEvent::new(
                        start,
                        event.tick.saturating_sub(start).max(1),
                        key,
                        velocity,
                        channel,
                    )
                    .map_err(|error| PerfLogError::Event(error.to_string()))?,
                );
            }
            _ => {}
        }
    }
    for ((_, channel, key), queue) in active {
        for (start, velocity) in queue {
            notes.push(
                MidiEvent::new(
                    start,
                    end_tick.saturating_sub(start).max(1),
                    key,
                    velocity,
                    channel,
                )
                .map_err(|error| PerfLogError::Event(error.to_string()))?,
            );
        }
    }
    Ok(Pattern::from_events(notes, "performance"))
}

fn epoch_ns() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    u64::try_from(nanos).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const SOURCE: &str = include_str!("../tests/fixtures/live_revision_initial.neu");
    const COMMITTED_SOURCE: &str = include_str!("../tests/fixtures/live_revision_committed.neu");

    fn demo_log() -> PerformanceLog {
        let mut log = PerformanceLog::new(LogHeader {
            source_hash: crate::sha256_hex(SOURCE.as_bytes()),
            project_hash: "project".to_owned(),
            seed: 7,
            head_revision: Some("revision".to_owned()),
            created_ns: 1,
        });
        for entry in [
            LogEntry {
                tick: 0,
                wall_ns: 0,
                cmd: LoggedCommand::Play,
            },
            LogEntry {
                tick: 0,
                wall_ns: 1,
                cmd: LoggedCommand::SetLaunchQuantize {
                    quantize: LaunchQuantize::None,
                },
            },
            LogEntry {
                tick: 0,
                wall_ns: 2,
                cmd: LoggedCommand::LaunchClip { track: 0, scene: 0 },
            },
            LogEntry {
                tick: 480,
                wall_ns: 3,
                cmd: LoggedCommand::SetVolume { track: 0, db: -6.0 },
            },
            LogEntry {
                tick: 960,
                wall_ns: 4,
                cmd: LoggedCommand::Stop,
            },
        ] {
            assert!(log.push_command(entry));
        }
        log
    }

    fn revision_log() -> PerformanceLog {
        let mut log = demo_log();
        let program = neume_dsl::parse(COMMITTED_SOURCE).unwrap();
        let mut candidate = crate::from_program(&program, "committed revision").unwrap();
        candidate.launch_quantize = LaunchQuantize::None;
        let rejected = RevisionId::new("revision-rejected");
        let stale = RevisionId::new("revision-stale");
        let committed = RevisionId::new("revision-committed");
        let mut push = |tick, wall_ns, event| {
            assert!(log.push_evidence(EvidenceEntry {
                tick,
                wall_ns,
                event,
            }));
        };
        push(
            0,
            5,
            LiveEvidenceEvent::AdapterLifecycle {
                adapter_id: "midi-main".to_owned(),
                adapter_kind: "midi_input".to_owned(),
                phase: AdapterLifecyclePhase::Starting,
                detail: None,
            },
        );
        push(
            120,
            10,
            LiveEvidenceEvent::RevisionAccepted {
                revision_id: rejected.clone(),
                parent_revision_id: None,
                source_hash: "rejected-hash".to_owned(),
            },
        );
        push(
            120,
            11,
            LiveEvidenceEvent::RevisionClassified {
                revision_id: rejected.clone(),
                classification: RevisionClassification::RejectedLastKnownGood,
            },
        );
        push(
            120,
            12,
            LiveEvidenceEvent::RevisionQueue {
                revision_id: rejected,
                action: RevisionQueueAction::Dropped {
                    reason: "diagnostics".to_owned(),
                },
            },
        );
        push(
            240,
            20,
            LiveEvidenceEvent::RevisionAccepted {
                revision_id: stale.clone(),
                parent_revision_id: None,
                source_hash: "stale-hash".to_owned(),
            },
        );
        push(
            240,
            21,
            LiveEvidenceEvent::RevisionClassified {
                revision_id: stale.clone(),
                classification: RevisionClassification::Sparse,
            },
        );
        push(
            240,
            22,
            LiveEvidenceEvent::RevisionQueue {
                revision_id: stale.clone(),
                action: RevisionQueueAction::Queued { depth: 1 },
            },
        );
        push(
            360,
            30,
            LiveEvidenceEvent::RevisionAccepted {
                revision_id: committed.clone(),
                parent_revision_id: Some(stale.clone()),
                source_hash: crate::sha256_hex(COMMITTED_SOURCE.as_bytes()),
            },
        );
        push(
            360,
            31,
            LiveEvidenceEvent::RevisionClassified {
                revision_id: committed.clone(),
                classification: RevisionClassification::FullReload,
            },
        );
        push(
            360,
            32,
            LiveEvidenceEvent::RevisionQueue {
                revision_id: committed.clone(),
                action: RevisionQueueAction::Coalesced { superseded: stale },
            },
        );
        push(
            480,
            40,
            LiveEvidenceEvent::RevisionBoundaryCommitted {
                revision_id: committed,
                runtime_revision: 8,
                state: RevisionCommitEvidence::FullReload {
                    session: Box::new(candidate),
                    runtime_tempo_map: TempoMap::constant(90.0),
                    launcher: vec![LauncherTrackState {
                        track: 0,
                        playing_scene: Some(0),
                    }],
                    transfer: TransferReportEvidence::default(),
                },
            },
        );
        push(
            480,
            41,
            LiveEvidenceEvent::AdapterLifecycle {
                adapter_id: "midi-main".to_owned(),
                adapter_kind: "midi_input".to_owned(),
                phase: AdapterLifecyclePhase::Active,
                detail: Some("port 1".to_owned()),
            },
        );
        log
    }

    #[test]
    fn json_round_trip_preserves_command_word() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("demo.neume-perf");
        let log = demo_log();
        log.save(&path).unwrap();
        assert_eq!(PerformanceLog::load(&path).unwrap(), log);
    }

    #[test]
    fn replay_is_byte_identical_across_runs() {
        let directory = tempdir().unwrap();
        let first = directory.path().join("a.mid");
        let second = directory.path().join("b.mid");
        let log = demo_log();

        replay(&log, SOURCE).unwrap().write_midi(&first).unwrap();
        replay(&log, SOURCE).unwrap().write_midi(&second).unwrap();

        assert_eq!(
            std::fs::read(first).unwrap(),
            std::fs::read(second).unwrap()
        );
    }

    #[test]
    fn replay_reuses_command_application_and_produces_notes() {
        let result = replay(&demo_log(), SOURCE).unwrap();
        assert!(!result.pattern().events().is_empty());
        assert_eq!(result.transcript().len(), 5);
    }

    #[test]
    fn replay_uses_the_host_provider_table_when_reconstructing_routes() {
        let source = include_str!("../../../examples/small/effects/foreign_delay.neu");
        let log = PerformanceLog::new(LogHeader {
            source_hash: crate::sha256_hex(source.as_bytes()),
            ..demo_log().header
        });
        let result = replay_with_scheduler(&log, source, neume_standard::schedule).unwrap();
        let routes = &result.final_session().routes;
        assert_eq!(routes[0].cc_map.as_deref().unwrap()[40], 30);
        assert_eq!(routes[1].cc_map.as_deref().unwrap()[40], 46);
    }

    #[test]
    fn checked_revision_fixture_replays_decisions_and_final_sounding_state() {
        let result = replay(&revision_log(), SOURCE).unwrap();
        let status = |identity: &str| {
            result
                .revisions()
                .iter()
                .find(|revision| revision.revision_id.0 == identity)
                .map(|revision| revision.status)
        };

        assert_eq!(
            status("revision-rejected"),
            Some(ReplayedRevisionStatus::Rejected)
        );
        assert_eq!(
            status("revision-stale"),
            Some(ReplayedRevisionStatus::Coalesced)
        );
        assert_eq!(
            status("revision-committed"),
            Some(ReplayedRevisionStatus::Committed)
        );
        assert_eq!(
            result.active_revision().map(|revision| revision.0.as_str()),
            Some("revision-committed")
        );
        assert_eq!(result.final_session().name, "committed revision");
        assert!(
            result
                .pattern()
                .events()
                .iter()
                .any(|event| event.pitch() == 72 && event.start_tick() >= 480)
        );
        assert_eq!(
            result.adapters().get("midi-main"),
            Some(&ReplayedAdapterState {
                adapter_kind: "midi_input".to_owned(),
                phase: AdapterLifecyclePhase::Active,
                detail: Some("port 1".to_owned()),
            })
        );
        assert_eq!(result.transcript().len(), 17);
    }

    #[test]
    fn bounded_lanes_refuse_incomplete_replay_after_eviction() {
        let mut log = PerformanceLog::with_limits(demo_log().header, 2, 512);
        for wall_ns in 0..10 {
            assert!(log.push_command(LogEntry {
                tick: wall_ns,
                wall_ns: wall_ns as u64,
                cmd: LoggedCommand::Play,
            }));
        }

        assert_eq!(log.entries().len(), 2);
        assert!(log.entries().retained_bytes() <= log.entries().byte_limit());
        assert_eq!(log.entries().dropped(), 8);
        assert!(matches!(
            replay(&log, SOURCE),
            Err(PerfLogError::Truncated {
                commands: 8,
                evidence: 0
            })
        ));
    }

    #[test]
    fn one_edit_per_second_hour_replays_actual_revision_cycles_with_bounded_memory() {
        let base = demo_log();
        let mut log = PerformanceLog::new(base.header.clone());
        for entry in base.entries().iter().take(3).cloned() {
            assert!(log.push_command(entry));
        }
        let program = neume_dsl::parse(COMMITTED_SOURCE).unwrap();
        let candidate = crate::from_program(&program, "hour soak candidate").unwrap();
        let endpoint = SparseTrackCommitEvidence {
            track_name: candidate.tracks[0].name.clone(),
            clip_slots: candidate.tracks[0].clip_slots.clone(),
        };
        let mut parent_revision_id = None;
        for second in 0..3_600u64 {
            let tick = Ticks::try_from(second).unwrap();
            let wall_ns = second.saturating_mul(1_000_000_000);
            let revision_id = RevisionId::new(format!("hour-{second:04}"));
            for (offset, event) in [
                LiveEvidenceEvent::RevisionAccepted {
                    revision_id: revision_id.clone(),
                    parent_revision_id: parent_revision_id.clone(),
                    source_hash: format!("source-{second:04}"),
                },
                LiveEvidenceEvent::RevisionClassified {
                    revision_id: revision_id.clone(),
                    classification: RevisionClassification::Sparse,
                },
                LiveEvidenceEvent::RevisionQueue {
                    revision_id: revision_id.clone(),
                    action: RevisionQueueAction::Queued { depth: 1 },
                },
                LiveEvidenceEvent::RevisionBoundaryCommitted {
                    revision_id: revision_id.clone(),
                    runtime_revision: second + 1,
                    state: RevisionCommitEvidence::Sparse {
                        steps: vec![SparseCommitStepEvidence {
                            tick,
                            tracks: vec![endpoint.clone()],
                        }],
                    },
                },
            ]
            .into_iter()
            .enumerate()
            {
                assert!(log.push_evidence(EvidenceEntry {
                    tick,
                    wall_ns: wall_ns.saturating_add(offset as u64),
                    event,
                }));
            }
            parent_revision_id = Some(revision_id);
        }

        assert_eq!(log.evidence().len(), 14_400);
        assert_eq!(log.evidence().dropped(), 0);
        assert!(log.evidence().retained_bytes() <= log.evidence().byte_limit());
        let result = replay(&log, SOURCE).unwrap();
        assert!(!result.pattern().events().is_empty());
        assert!(result.transport_playing());
        assert_eq!(result.revisions().len(), 3_600);
        assert!(result.revisions().iter().all(|revision| {
            revision.status == ReplayedRevisionStatus::Committed
                && revision.classification == Some(RevisionClassification::Sparse)
        }));
        assert_eq!(
            result.final_session().tracks[0].clip_slots,
            endpoint.clip_slots
        );
    }

    #[test]
    fn runtime_audio_callback_section_does_not_reference_performance_logging() {
        let source = include_str!("runtime.rs");
        let callback = source
            .split_once("fn audio_tick(")
            .and_then(|(_, tail)| tail.split_once("fn apply_command_with_recording"))
            .map(|(body, _)| body)
            .expect("audio callback is present");
        assert!(!callback.contains("perf_log"));
        assert!(!callback.contains("PerformanceLog"));
    }

    #[test]
    fn runtime_audio_callback_has_no_search_schema_or_materialization_path() {
        let source = include_str!("runtime.rs");
        let callback = source
            .split_once("fn audio_tick(")
            .and_then(|(_, tail)| tail.split_once("fn apply_command_with_recording"))
            .map(|(body, _)| body)
            .expect("audio callback is present");
        for forbidden in [
            "panproto",
            "check_model",
            "parse(",
            "RealizationEngine",
            ".realize(",
            ".materialize(",
            "CandidateGenerator",
            "AnytimeSolver",
        ] {
            assert!(
                !callback.contains(forbidden),
                "audio callback contains forbidden control-plane operation `{forbidden}`"
            );
        }
    }

    #[test]
    fn device_callback_uses_nonblocking_single_owner_world_token() {
        let source = include_str!("runtime.rs");
        let callback = source
            .split_once("fn make_block_fn(")
            .and_then(|(_, tail)| tail.split_once("fn apply_due_schedule_swaps"))
            .map(|(body, _)| body)
            .expect("device callback wrapper is present");
        assert!(callback.contains("world.try_lock()"));
        assert!(!callback.contains("world.lock()"));
        assert!(callback.contains("out.fill(0.0)"));
    }
}
