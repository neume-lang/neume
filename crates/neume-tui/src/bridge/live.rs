//! Command channel + live session helpers.
//!
//! All mutating operations the TUI wants to apply to the engine flow
//! through a [`Command`]. The audio thread drains the channel at
//! block boundaries; the UI thread enqueues without ever taking a
//! lock on engine state.

use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use neume_dsl::Program;
use neume_live::param_runtime::Evaluator;
use neume_live::undo::{UndoableCommand, VisibilityCommand};
use neume_live::{LaunchQuantize, LivePlugins, Session, from_program_with_scheduler, live_plugins};

/// One mutating intent flowing UI -> audio thread.
#[derive(Clone, Debug)]
pub enum Command {
    /// Start playback.
    Play,
    /// Stop playback (keep play-head position).
    Stop,
    /// Rewind to bar 0.
    Rewind,
    /// Stop and jump to bar `bar` (0-indexed). Re-arms the
    /// arrangement so a subsequent `Play` resumes from there.
    SeekToBar {
        /// 0-indexed bar number.
        bar: u32,
    },
    /// Set tempo in BPM. Collapses any active tempo map to a constant.
    SetBpm(f64),
    /// Replace the active tempo automation map. Routed to
    /// `LiveRuntime::set_tempo_map`; the audio thread swaps the
    /// transport's `ArcSwap<TempoMap>` lock-free.
    SetTempoMap(neume_engine::TempoMap),
    /// Set time signature `(beats_per_bar, beat_unit)`.
    SetMeter(u32, u32),
    /// Replace the launch quantization.
    SetLaunchQuantize(LaunchQuantize),
    /// Post one source-typed solver command at the next launch boundary.
    SteerSolver {
        /// Descriptor lowered by the DSL scheduler.
        command: neume_dsl::schedule::SolverCueCommand,
    },
    /// Retract one solver constraint by stable id at the next launch
    /// boundary.
    RetractSolverConstraint {
        /// Target live-solved voice.
        voice: String,
        /// Stable constraint id.
        constraint_id: u64,
    },
    /// Launch a single clip at `(track, scene)`.
    LaunchClip {
        /// Track index.
        track: usize,
        /// Scene index.
        scene: usize,
    },
    /// Launch every non-empty clip in `scene`.
    LaunchScene {
        /// Scene index.
        scene: usize,
    },
    /// Stop all queued launches on `track`.
    StopTrack {
        /// Track index.
        track: usize,
    },
    /// Toggle mute on `track`.
    ToggleMute {
        /// Track index.
        track: usize,
    },
    /// Toggle solo on `track`.
    ToggleSolo {
        /// Track index.
        track: usize,
    },
    /// Toggle record-arm on `track`.
    ToggleArm {
        /// Track index.
        track: usize,
    },
    /// Set track volume, in dB.
    SetVolume {
        /// Track index.
        track: usize,
        /// dB value.
        db: f32,
    },
    /// Set track pan; `-1.0` left, `1.0` right.
    SetPan {
        /// Track index.
        track: usize,
        /// Pan value.
        pan: f32,
    },
    /// Append a send slot routing `track` to `target` at `amount_db`.
    AddSend {
        /// Source track index.
        track: usize,
        /// Destination return-track index.
        target: usize,
        /// Initial level in dB.
        amount_db: f32,
        /// Tap point in the source-track signal chain.
        mode: neume_live::SendMode,
    },
    /// Remove the send slot at `send_index` on `track`.
    RemoveSend {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
    },
    /// Set the dB level of one send slot.
    SetSendAmount {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
        /// New level in dB.
        amount_db: f32,
    },
    /// Switch a send slot's tap point.
    SetSendMode {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
        /// New tap-point mode.
        mode: neume_live::SendMode,
    },
    /// Enable / disable a send slot without losing its amount.
    SetSendEnabled {
        /// Source track index.
        track: usize,
        /// Index into `Track.sends`.
        send_index: usize,
        /// `true` to engage; `false` to bypass.
        enabled: bool,
    },
    /// Replace the loaded program through a prepared full-session load. The
    /// TUI publishes its candidate projection only after the correlated
    /// audio-boundary receipt commits.
    LoadProgram {
        /// Arc-shared program AST.
        program: Arc<Program>,
        /// Display name (used as session name).
        name: String,
    },
    /// Set a plugin parameter on `track` to a constant value. The
    /// audio thread calls `host.set_param` and clamps to the
    /// parameter's plain range.
    SetPluginParam {
        /// Track index that owns the plugin host.
        track: usize,
        /// Plugin-stable parameter id.
        param_id: u32,
        /// Plain (non-normalized) parameter value.
        value: f32,
    },
    /// Install (or replace) a compiled parameter-mapping evaluator on
    /// `(track, param_id)`. The audio thread evaluates it per block
    /// and emits a `ParamValue` event into the plugin host.
    SetPluginParamMapping {
        /// Track index that owns the plugin host.
        track: usize,
        /// Plugin-stable parameter id.
        param_id: u32,
        /// Plain `(min, max)` range used to rescale the evaluator's
        /// output.
        range: (f32, f32),
        /// Compiled evaluator.
        evaluator: Evaluator,
        /// Display name of the owning bus / track.
        host_name: String,
        /// Plugin parameter name.
        param_name: String,
    },
    /// Remove the parameter mapping on `(track, param_id)`.
    RemovePluginParamMapping {
        /// Track index that owns the plugin host.
        track: usize,
        /// Plugin-stable parameter id.
        param_id: u32,
    },
    /// Open the native plugin GUI for the plugin instrument on
    /// `track`. Routed by the runtime through its main-thread window
    /// manager.
    OpenPluginGui {
        /// Track index that owns the plugin host.
        track: usize,
    },
    /// Close the plugin GUI on `track`. No-op if no window is open.
    ClosePluginGui {
        /// Track index that owns the plugin host.
        track: usize,
    },
    /// Enable or disable the click track / metronome.
    SetClickEnabled(bool),
    /// Set the click volume in dB.
    SetClickVolume(f32),
    /// Set the click sine frequencies for regular and accent beats.
    SetClickFrequency {
        /// Regular-click frequency in Hz.
        regular: f32,
        /// Accent-click frequency in Hz.
        accent: f32,
    },
    /// Set the 1-based accent-beat index inside a bar.
    SetClickAccentOn(u32),
    /// Arm a count-in of N bars before the next play.
    ArmCountIn(u32),
    /// Silence every sounding note without stopping the transport. The
    /// runtime sends an all-notes-off to the built-in synth and arms a
    /// soft all-notes-off for the plugin instruments; the play-head
    /// keeps rolling.
    MidiPanic,
    /// Quit the run-loop: the audio thread will release its sinks.
    Quit,
    /// Append a new VCA or submix group to the live session.
    AddGroup {
        /// Group descriptor.
        group: neume_live::session::Group,
    },
    /// Remove the group at `index`.
    RemoveGroup {
        /// Group index in `Session.groups`.
        index: usize,
    },
    /// Set the group's fader.
    SetGroupVolume {
        /// Group index.
        index: usize,
        /// New fader in dB.
        db: f32,
    },
    /// Set the group's pan.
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
}

/// Sender half of the command channel.
pub type CommandTx = Sender<Command>;

/// Receiver half of the command channel.
pub type CommandRx = Receiver<Command>;

/// Construct a bounded command channel sized for the worst-case UI
/// burst between two audio blocks.
#[must_use]
pub fn channel() -> (CommandTx, CommandRx) {
    bounded(256)
}

/// Build a [`Session`] from a parsed `Program`. Mirrors
/// [`neume_live::from_program()`] but returns `anyhow::Error` for
/// uniform command-bar reporting.
///
/// This entry point is used by snapshot / view consumers that do not
/// need plugin hosts (e.g. the AST inspector or static session
/// metadata). Audio-thread consumers must use
/// [`session_and_plugins_from_program`] so that VST3 / CLAP buses get
/// their hosts wired and their `param ... = ...` mappings compiled.
pub fn session_from_program(program: &Program, name: &str) -> Result<Session, anyhow::Error> {
    let session = from_program_with_scheduler(program, name, neume_standard::schedule)?;
    Ok(session)
}

/// Build a [`Session`] **and** its [`LivePlugins`] sidecar. The
/// returned `LivePlugins` owns the plugin-instrument hosts for any
/// `bus name : vst3 ...` / `bus name : clap ...` declaration and the
/// compiled `param host.param = expr` mappings. Pass the pair to
/// [`neume_live::LiveRuntime::start_with_plugins`].
pub fn session_and_plugins_from_program(
    program: &Program,
    name: &str,
) -> Result<(Session, LivePlugins), anyhow::Error> {
    let mut session = session_from_program(program, name)?;
    let plugins = live_plugins::from_program(program, &mut session);
    Ok((session, plugins))
}

/// Classification of a TUI [`Command`] against the runtime's undo
/// taxonomy. The TUI dispatcher uses this to route a command into one
/// of three buckets: undoable (record with inverse), visibility-only
/// (record in the edit log without an inverse), or "fire and forget"
/// (no log entry at all, covering `LoadProgram`
/// and `Quit`).
#[derive(Debug)]
pub enum CommandClass {
    /// Paired with an inverse through
    /// `LiveRuntime::push_command_undoable`.
    Undoable(UndoableCommand),
    /// Recorded in the edit log only.
    Visibility(VisibilityCommand),
    /// Neither logged nor undoable; the dispatcher forwards the
    /// underlying command directly.
    Untracked,
}

/// Translate a TUI [`Command`] into its undo-taxonomy classification.
/// The conversion is total: every TUI command is assigned a class so
/// the dispatcher does not need to know the taxonomy itself.
#[must_use]
pub fn classify_command(cmd: &Command) -> CommandClass {
    match cmd {
        Command::Play => CommandClass::Visibility(VisibilityCommand::Play),
        Command::Stop => CommandClass::Visibility(VisibilityCommand::Stop),
        Command::Rewind | Command::SeekToBar { .. } => {
            CommandClass::Visibility(VisibilityCommand::Rewind)
        }
        Command::SetBpm(bpm) => CommandClass::Visibility(VisibilityCommand::SetBpm(*bpm)),
        Command::SetMeter(beats_per_bar, beat_unit) => {
            CommandClass::Visibility(VisibilityCommand::SetMeter {
                beats_per_bar: *beats_per_bar,
                beat_unit: *beat_unit,
            })
        }
        Command::SetLaunchQuantize(q) => {
            CommandClass::Undoable(UndoableCommand::SetLaunchQuantize(*q))
        }
        Command::LaunchClip { track, scene } => {
            CommandClass::Undoable(UndoableCommand::LaunchClip {
                track: *track,
                scene: *scene,
            })
        }
        Command::LaunchScene { scene } => {
            CommandClass::Undoable(UndoableCommand::LaunchScene { scene: *scene })
        }
        Command::StopTrack { track } => {
            CommandClass::Undoable(UndoableCommand::StopTrack { track: *track })
        }
        Command::ToggleMute { track } => {
            CommandClass::Undoable(UndoableCommand::ToggleMute { track: *track })
        }
        Command::ToggleSolo { track } => {
            CommandClass::Undoable(UndoableCommand::ToggleSolo { track: *track })
        }
        Command::ToggleArm { track } => {
            CommandClass::Undoable(UndoableCommand::ToggleArm { track: *track })
        }
        Command::SetVolume { track, db } => CommandClass::Undoable(UndoableCommand::SetVolume {
            track: *track,
            db: *db,
        }),
        Command::SetPan { track, pan } => CommandClass::Undoable(UndoableCommand::SetPan {
            track: *track,
            pan: *pan,
        }),
        Command::AddSend {
            track,
            target,
            amount_db,
            mode,
        } => CommandClass::Undoable(UndoableCommand::AddSend {
            track: *track,
            target: *target,
            amount_db: *amount_db,
            mode: *mode,
        }),
        Command::RemoveSend { track, send_index } => {
            CommandClass::Undoable(UndoableCommand::RemoveSend {
                track: *track,
                send_index: *send_index,
            })
        }
        Command::SetSendAmount {
            track,
            send_index,
            amount_db,
        } => CommandClass::Undoable(UndoableCommand::SetSendAmount {
            track: *track,
            send_index: *send_index,
            amount_db: *amount_db,
        }),
        Command::SetSendMode {
            track,
            send_index,
            mode,
        } => CommandClass::Undoable(UndoableCommand::SetSendMode {
            track: *track,
            send_index: *send_index,
            mode: *mode,
        }),
        Command::SetSendEnabled {
            track,
            send_index,
            enabled,
        } => CommandClass::Undoable(UndoableCommand::SetSendEnabled {
            track: *track,
            send_index: *send_index,
            enabled: *enabled,
        }),
        Command::SetPluginParam {
            track,
            param_id,
            value,
        } => CommandClass::Undoable(UndoableCommand::SetPluginParam {
            track_idx: *track,
            param_id: *param_id,
            value: *value,
        }),
        Command::SetPluginParamMapping {
            track,
            param_id,
            range,
            evaluator,
            host_name,
            param_name,
        } => CommandClass::Undoable(UndoableCommand::SetPluginParamMapping {
            track_idx: *track,
            param_id: *param_id,
            range: *range,
            evaluator: evaluator.clone(),
            host_name: host_name.clone(),
            param_name: param_name.clone(),
        }),
        Command::RemovePluginParamMapping { track, param_id } => {
            CommandClass::Undoable(UndoableCommand::RemovePluginParamMapping {
                track_idx: *track,
                param_id: *param_id,
            })
        }
        // Program load and quit are not session-level
        // mutations the operator would want to undo with M-z. Tempo
        // automation, click, count-in, and group commands are untracked
        // so the dispatcher can call their typed helpers directly.
        Command::LoadProgram { .. }
        | Command::Quit
        | Command::SetTempoMap(_)
        | Command::SteerSolver { .. }
        | Command::RetractSolverConstraint { .. }
        | Command::SetClickEnabled(_)
        | Command::SetClickVolume(_)
        | Command::SetClickFrequency { .. }
        | Command::SetClickAccentOn(_)
        | Command::ArmCountIn(_)
        | Command::MidiPanic
        | Command::AddGroup { .. }
        | Command::RemoveGroup { .. }
        | Command::SetGroupVolume { .. }
        | Command::SetGroupPan { .. }
        | Command::ToggleGroupMute { .. }
        | Command::ToggleGroupSolo { .. }
        | Command::OpenPluginGui { .. }
        | Command::ClosePluginGui { .. } => CommandClass::Untracked,
    }
}

/// Short human-readable label for the `:undo-list` modal. Keep one
/// line; the modal renders these directly.
#[must_use]
pub fn command_label(cmd: &Command) -> String {
    match cmd {
        Command::Play => "play".into(),
        Command::Stop => "stop".into(),
        Command::Rewind => "rewind".into(),
        Command::SeekToBar { bar } => format!("seek bar {bar}"),
        Command::SetBpm(bpm) => format!("bpm {bpm:.2}"),
        Command::SetMeter(n, d) => format!("meter {n}/{d}"),
        Command::SetLaunchQuantize(q) => format!("quantize {q:?}"),
        Command::SteerSolver { command } => {
            format!("steer {} post", command.voice())
        }
        Command::RetractSolverConstraint {
            voice,
            constraint_id,
        } => format!("steer {voice} retract({constraint_id})"),
        Command::LaunchClip { track, scene } => format!("launch t{track}/s{scene}"),
        Command::LaunchScene { scene } => format!("launch scene {scene}"),
        Command::StopTrack { track } => format!("stop t{track}"),
        Command::ToggleMute { track } => format!("mute t{track}"),
        Command::ToggleSolo { track } => format!("solo t{track}"),
        Command::ToggleArm { track } => format!("arm t{track}"),
        Command::SetVolume { track, db } => format!("vol t{track} {db:.1}dB"),
        Command::SetPan { track, pan } => format!("pan t{track} {pan:.2}"),
        Command::AddSend {
            track,
            target,
            amount_db,
            ..
        } => format!("send-add t{track}->t{target} {amount_db:.1}dB"),
        Command::RemoveSend { track, send_index } => {
            format!("send-remove t{track}/#{send_index}")
        }
        Command::SetSendAmount {
            track,
            send_index,
            amount_db,
        } => format!("send t{track}/#{send_index} {amount_db:.1}dB"),
        Command::SetSendMode {
            track,
            send_index,
            mode,
        } => format!("send-mode t{track}/#{send_index} {mode:?}"),
        Command::SetSendEnabled {
            track,
            send_index,
            enabled,
        } => format!(
            "send-enable t{track}/#{send_index} {}",
            if *enabled { "on" } else { "off" }
        ),
        Command::SetPluginParam {
            track,
            param_id,
            value,
        } => format!("param t{track}/#{param_id} = {value}"),
        Command::SetPluginParamMapping {
            track, param_id, ..
        } => format!("map t{track}/#{param_id}"),
        Command::RemovePluginParamMapping { track, param_id } => {
            format!("unmap t{track}/#{param_id}")
        }
        Command::LoadProgram { name, .. } => format!("load {name}"),
        Command::Quit => "quit".into(),
        Command::SetTempoMap(_) => "tempo map".into(),
        Command::SetClickEnabled(on) => format!("click {}", if *on { "on" } else { "off" }),
        Command::SetClickVolume(db) => format!("click vol {db:.1}dB"),
        Command::SetClickFrequency { regular, accent } => {
            format!("click freq {regular:.0}/{accent:.0}Hz")
        }
        Command::SetClickAccentOn(beat) => format!("click accent {beat}"),
        Command::ArmCountIn(bars) => format!("count-in {bars} bar(s)"),
        Command::MidiPanic => "midi panic".into(),
        Command::AddGroup { group } => format!("add group {}", group.name),
        Command::RemoveGroup { index } => format!("remove group #{index}"),
        Command::SetGroupVolume { index, db } => format!("group #{index} vol {db:.1}dB"),
        Command::SetGroupPan { index, pan } => format!("group #{index} pan {pan:.2}"),
        Command::ToggleGroupMute { index } => format!("group #{index} mute"),
        Command::ToggleGroupSolo { index } => format!("group #{index} solo"),
        Command::OpenPluginGui { track } => format!("gui open t{track}"),
        Command::ClosePluginGui { track } => format!("gui close t{track}"),
    }
}

/// Send a command non-blockingly; full / disconnected channels are
/// reported but never panic.
pub fn try_send(tx: &CommandTx, command: Command) -> Result<(), CommandSendError> {
    match tx.try_send(command) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(CommandSendError::Full),
        Err(TrySendError::Disconnected(_)) => Err(CommandSendError::Disconnected),
    }
}

/// Why a command could not be enqueued.
#[derive(Debug, thiserror::Error)]
pub enum CommandSendError {
    /// The command channel is currently full; the UI should retry on
    /// the next tick.
    #[error("command channel is full")]
    Full,
    /// The audio thread has shut down.
    #[error("command channel is disconnected")]
    Disconnected,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_roundtrip() {
        let (tx, rx) = channel();
        try_send(&tx, Command::Play).unwrap();
        assert!(matches!(rx.recv().unwrap(), Command::Play));
    }

    #[test]
    fn session_from_simple_program() {
        let src = "voice kick on drums = \"bd ~ bd ~\"\n";
        let prog = neume_dsl::parse(src).unwrap();
        let session = session_from_program(&prog, "test").unwrap();
        assert_eq!(session.name, "test");
        assert_eq!(session.track_count(), 1);
    }
}
