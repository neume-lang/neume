//! Long-lived application state and event loop.
//!
//! [`App`] owns:
//!
//! - the [`crate::theme::Theme`],
//! - the source-editor backing [`tui_textarea::TextArea`],
//! - the cross-thread [`crate::bridge::live::CommandTx`] handle,
//! - the current [`crate::bridge::snapshot::Snapshot`],
//! - the dispatch table for both modes' keymaps.
//!
//! `App::handle_event` is the single entry point for any input; tests
//! drive the same dispatch path the runtime uses.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use crossbeam_channel::{Receiver, select, tick};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::Backend;
use tui_textarea::{Input, TextArea};

use crate::bridge::dsl::{
    LoadDiagnostic, LoadedProgram, load_source, load_source_with_timing, read_source_file,
};
use crate::bridge::live::{
    Command, CommandClass, CommandRx, CommandTx, channel, classify_command, command_label,
    session_and_plugins_from_program, session_from_program, try_send,
};
use crate::bridge::snapshot::{Mode, Snapshot, TrackPlayState};
use crate::commands::registry::{CommandContext, CommandRegistry};
use crate::completion::SourceCompletionState;
use crate::event::InputEvent;
use crate::modes::composition::CompositionMode;
use crate::modes::improv::ImprovMode;
use crate::realization_editor::RealizationEditorState;
use crate::structure_view::StructureViewState;
use crate::theme::Theme;
use crate::widgets::instrument_picker::{
    InstrumentPickerState, Node, NodePath, build_tree, derive_unique_bus_name, existing_bus_names,
    filter_tree, flatten, format_bus_statement,
};
use crate::widgets::midi_monitor::MidiMonitor;
use crate::widgets::preset_picker::{
    PresetPicker, bus_at_cursor, resolve_vst3_class_id, rewrite_bus_preset,
};
use crate::widgets::scope::{Scope, ScopeSource};
use neume_app::document::{CompiledRevision, DiskChange, DocumentSession, SourceCheckpoint};
use neume_core::ticks::BAR;
use neume_dsl::lifecycle::{HookPhase, HookPlan};
use neume_dsl::{BusBody, EvalMusic, EvalSession, PortKind, Stmt};
use neume_history::session::SessionHistory;
use neume_live::monitors::{MonitorReaders, pair as monitor_pair};
use neume_live::runtime::{SparseRevisionReceipt, SparseRevisionStatus};
use neume_live::{LiveRuntime, RuntimeOptions};
use neume_rt::discovery::{PluginDescriptor, PresetDescriptor, enumerate_presets_for};

/// Which pane currently owns focus.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Focus {
    /// Source editor (composition).
    Source,
    /// AST inspector pane (composition).
    Ast,
    /// Timeline pane (composition).
    Timeline,
    /// Session grid (improv).
    Grid,
    /// Handler pane (improv).
    Handler,
    /// Transform chain pane (improv).
    TransformChain,
    /// Mixer / meters pane (improv).
    Mixer,
    /// Ex-style command bar.
    CommandBar,
}

/// Errors propagated out of the run-loop.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Terminal I/O failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Terminal backend failure.
    #[error("terminal backend failure: {0}")]
    Terminal(String),
    /// Bridge failure (parse / schedule / session).
    #[error(transparent)]
    Bridge(#[from] anyhow::Error),
}

enum ReparseRuntimeUpdate {
    Delta {
        delta: neume_live::ScheduleDelta,
        policy: neume_live::SwapPolicy,
    },
    Full {
        program: Arc<neume_dsl::Program>,
        name: String,
    },
}

/// Default quiet period for opt-in editor and watched-file reparsing.
pub const DEFAULT_SOURCE_REPARSE_DEBOUNCE: Duration = Duration::from_millis(150);

/// Minimum interval between opt-in source-file reads on the existing TUI tick.
pub const SOURCE_WATCH_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Interval for factual audio-device polling when no stream error is latched.
pub const AUDIO_FAULT_POLL_INTERVAL: Duration = Duration::from_secs(1);

const REDUCED_MOTION_FRAME_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceReparseTrigger {
    BufferEdit,
    ExternalFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingSourceReparse {
    generation: u64,
    due_at: Instant,
    trigger: SourceReparseTrigger,
}

enum SessionLoadReceiptHandle {
    Runtime(neume_live::SessionLoadReceipt),
    #[cfg(test)]
    Fixed(neume_live::SessionLoadStatus),
}

impl SessionLoadReceiptHandle {
    fn status(&self) -> neume_live::SessionLoadStatus {
        match self {
            Self::Runtime(receipt) => receipt.status(),
            #[cfg(test)]
            Self::Fixed(status) => *status,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum SessionLoadFollowUp {
    LaunchClip {
        track: String,
        scene: String,
    },
    ApplyProject {
        project: Box<neume_live::Project>,
        actual_source_sha: String,
        project_path: PathBuf,
    },
}

enum StagedProgramUi {
    Loaded(Box<LoadedProgram>),
    Program {
        program: Arc<neume_dsl::Program>,
        schedule: Option<Arc<neume_dsl::Schedule>>,
    },
}

struct StagedSessionUi {
    session: Arc<neume_live::Session>,
    track_states: Vec<TrackPlayState>,
    program: Option<StagedProgramUi>,
    success_message: String,
    checkpoint_label: Option<String>,
    follow_up: Option<SessionLoadFollowUp>,
    consumes_recording: bool,
    hooks: HookPlan,
    compiled_revision: Option<CompiledRevision>,
}

struct PendingSessionLoad {
    receipt: SessionLoadReceiptHandle,
    staged: StagedSessionUi,
}

struct PendingCompileHooks {
    receipt: Arc<SparseRevisionReceipt>,
    hooks: HookPlan,
    latest_noop: HookPlan,
    compiled_revision: CompiledRevision,
    latest_noop_revision: Option<CompiledRevision>,
}

fn launch_quantize_label(quantize: neume_live::LaunchQuantize) -> &'static str {
    match quantize {
        neume_live::LaunchQuantize::None => "none",
        neume_live::LaunchQuantize::Sixteenth => "1/16",
        neume_live::LaunchQuantize::Beat => "1/4",
        neume_live::LaunchQuantize::HalfBar => "1/2",
        neume_live::LaunchQuantize::Bar => "1",
    }
}

fn plan_reparse_runtime_update(
    previous_schedule: Option<&neume_dsl::Schedule>,
    new_schedule: Option<&neume_dsl::Schedule>,
    previous_session: Option<&neume_live::Session>,
    new_session: &neume_live::Session,
    program: &Arc<neume_dsl::Program>,
    label: &str,
    policy: neume_live::SwapPolicy,
) -> Option<ReparseRuntimeUpdate> {
    match (previous_schedule, new_schedule, previous_session) {
        (Some(old_schedule), Some(new_schedule), Some(old_session)) => {
            let delta = neume_live::diff_schedules(old_schedule, new_schedule);
            if neume_live::swap::session_matches_delta(old_session, new_session, &delta) {
                (!delta.is_identity()).then_some(ReparseRuntimeUpdate::Delta { delta, policy })
            } else {
                Some(ReparseRuntimeUpdate::Full {
                    program: Arc::clone(program),
                    name: label.to_owned(),
                })
            }
        }
        _ => Some(ReparseRuntimeUpdate::Full {
            program: Arc::clone(program),
            name: label.to_owned(),
        }),
    }
}

/// Mode discriminator re-exported as a convenience for callers; the
/// canonical type lives on [`crate::bridge::snapshot::Mode`].
pub use crate::bridge::snapshot::Mode as TuiMode;

/// The application state.
pub struct App {
    /// Currently active palette + style table.
    pub theme: Theme,
    /// Reduce continuous visual updates and source playback tinting.
    pub reduced_motion: bool,
    /// Which pane has focus right now.
    pub focus: Focus,
    /// Source-editor buffer.
    pub source: TextArea<'static>,
    /// On-disk path of the loaded program. `None` when authoring a
    /// scratch buffer.
    pub path: Option<PathBuf>,
    /// Loaded program (parsed + scheduled) the snapshot mirrors.
    pub loaded: Option<LoadedProgram>,
    /// Snapshot rendered each frame.
    pub snapshot: Snapshot,
    /// Composition mode state.
    pub composition: CompositionMode,
    /// Read-only structural/analysis/derivation/realization projection.
    pub structure_view: StructureViewState,
    /// Ranked realization audition and provenance-bearing manual pins.
    pub realization_editor: RealizationEditorState,
    /// Improv mode state.
    pub improv: ImprovMode,
    /// Current command-bar text.
    pub command_text: String,
    /// Character-indexed insertion cursor inside [`Self::command_text`].
    pub command_cursor: usize,
    /// Submitted command lines, oldest first.
    pub command_history: VecDeque<String>,
    /// Selected entry inside [`Self::command_history`] while browsing.
    command_history_index: Option<usize>,
    /// In-progress command restored after the newest history entry.
    command_history_draft: String,
    /// Persistent seeded evaluator behind `:eval`.
    pub eval_session: EvalSession,
    /// On-disk revision writer for the loaded source file.
    pub session_history: Option<SessionHistory>,
    /// Help overlay visibility.
    pub show_help: bool,
    /// Currently selected help-overlay tab index.
    pub help_tab: usize,
    /// Body scroll offset for the help overlay.
    pub help_scroll: u16,
    /// Vertical scroll offset for the AST inspector.
    pub ast_scroll: usize,
    /// Vertical scroll offset for the generic popup overlay.
    pub popup_scroll: usize,
    /// Log pane visibility.
    pub show_log: bool,
    /// Language-view picker visibility (Ctrl-Shift-L toggles).
    pub show_language_view: bool,
    /// Language-view menu cursor + selection state.
    pub language_view_menu: crate::language_view::LanguageMenu,
    /// Currently-active editor view. The editor pane's text content
    /// reflects the canonical neume AST rendered through the
    /// matching foreign-DSL bridge; `Native` shows the unmodified
    /// `.neu` source.
    pub active_language_view: crate::language_view::LanguageView,
    /// Master spectrum widget visibility (F10 / M-S-s toggles).
    pub show_spectrum: bool,
    /// Master LUFS / true-peak widget visibility (F11 / M-S-l toggles).
    pub show_lufs: bool,
    /// Plugin parameter pane visibility (Ctrl-P toggles).
    pub show_plugin_pane: bool,
    /// Cursor row inside the plugin parameter list.
    pub plugin_pane_cursor: usize,
    /// Tutorial step index when running with `--tutorial`. `None`
    /// when the tutorial is dismissed or not active.
    pub tutorial_step: Option<usize>,
    /// `true` to show the diagnostic pane on top of the workspace.
    /// Auto-set when a load surfaces a source or constraint diagnostic;
    /// user toggles via F3 or `:errors`.
    pub show_diagnostic: bool,
    /// `true` once the run-loop has been asked to quit.
    pub should_quit: bool,
    /// Command channel into the audio thread.
    pub commands: CommandTx,
    /// Receiver half drained by the app's run-loop each tick and
    /// forwarded into the [`LiveRuntime`].
    ///
    /// `window_handle` is the main-thread window-manager handle; when
    /// present, [`Self::start_runtime`] wires it into the runtime so
    /// `:gui open TRACK` can open native plugin GUIs.
    pub command_rx: CommandRx,
    /// Live runtime hosting the audio output, built-in synth, and any
    /// external MIDI sinks. `None` until the user opens a program.
    pub runtime: Option<LiveRuntime>,
    /// Correlated full-session load awaiting its audio-boundary receipt.
    /// The candidate UI projection remains private until this reports a
    /// complete commit.
    pending_session_load: Option<PendingSessionLoad>,
    pending_compile_hooks: Vec<PendingCompileHooks>,
    /// Finalised takes retained until their candidate session commits.
    finished_recordings: VecDeque<neume_live::FinishedRecording>,
    /// Application-selected explicit audio profile. The TUI reloads and
    /// parses this path before every runtime start or restart, then passes the
    /// semantic value into `neume-live`.
    pub audio_profile_path: Option<PathBuf>,
    /// Highest-precedence audio invocation fields selected by the TUI.
    pub audio_overrides: neume_rt::AudioInvocationOverrides,
    /// Most recent live-revision latency evidence. A clone travels through
    /// the runtime so this view observes the eventual audio-boundary commit.
    /// It is diagnostic evidence, never authoritative application state.
    pub last_live_revision_timing: Option<neume_live::LiveRevisionTiming>,
    /// Stable identity of the latest source generation admitted to the
    /// reparse pipeline, including a generation that retained last known good.
    last_live_revision_id: Option<neume_live::RevisionId>,
    /// Opt-in quiet period for automatic editor-buffer reparsing.
    pub auto_reparse_delay: Option<Duration>,
    /// Whether the existing TUI tick polls the bound source file for changes.
    pub watch_source_file: bool,
    /// Explicit live sparse-swap policy. `None` preserves the existing default
    /// of following the newly scheduled session's launch quantization.
    pub live_swap_policy: Option<neume_live::SwapPolicy>,
    /// Revisioned source document state shared with other applications.
    document: DocumentSession,
    displayed_revision: Option<CompiledRevision>,
    /// Most recent generation that reached the existing reparse pipeline.
    last_reparse_generation: Option<u64>,
    /// Newest scheduled automatic reparse. A later edit replaces this value.
    pending_source_reparse: Option<PendingSourceReparse>,
    /// Last bounded file-watch poll on the existing TUI tick.
    last_source_watch_poll: Instant,
    /// Main-thread window-manager handle. `None` for the test harness
    /// (no platform loop); `Some` when the binary boots through
    /// [`neume_rt::run_main_thread`]. The dispatcher passes it into
    /// `LiveRuntime::start_with_plugins_and_windows` so plugin GUIs
    /// can attach.
    pub window_manager: Option<neume_rt::WindowManagerHandle>,
    /// Local registry of textual commands; bound to ex-style prompt.
    pub registry: CommandRegistry,
    /// Immutable package registry queried by source completion.
    pub completion_registry: Option<neume_package::RegistrySnapshot>,
    /// Typed contextual package-completion menu and selection outbox.
    pub source_completion: SourceCompletionState,
    /// Cached result of `neume_rt::discovery::enumerate_plugins()`.
    /// Populated lazily the first time a picker that needs it opens,
    /// and reused by every picker so we never scan the user's plugin
    /// folders twice. Empty by default; tests inject fixtures directly.
    pub plugin_cache: Vec<PluginDescriptor>,
    /// `true` once the plugin cache has been populated at least once,
    /// even if the scan came back empty.
    pub plugin_cache_loaded: bool,
    /// `Some` while a discovery scan is running on a worker thread;
    /// the receiver fires exactly once with the scan's result. Pickers
    /// show a "Scanning plugins..." status while this is `Some`.
    pub plugin_discovery_rx: Option<crossbeam_channel::Receiver<Vec<PluginDescriptor>>>,
    /// Modal state for the Ctrl-E effect picker.
    pub effect_picker: crate::widgets::effect_picker::EffectPickerState,
    /// Instrument picker overlay state (Ctrl-I).
    pub instrument_picker: InstrumentPickerState,
    /// Preset picker modal (Ctrl-Alt-P). `None` when closed.
    pub preset_picker: Option<PresetPicker>,
    /// Cached `.vstpreset` index. Lazily populated on first preset
    /// picker open; reused across sessions until invalidated.
    pub preset_discovery_cache: Option<Vec<PresetDescriptor>>,
    /// Path of the `.neume-project` file last saved or loaded; used
    /// as the default target for `:save-project` and as the source
    /// label in status messages.
    pub project_path: Option<PathBuf>,
    /// Content hash (timestamps stripped) of the project at last
    /// save / load. Compared against a fresh capture each tick to
    /// drive the status-bar drift marker.
    pub project_hash: Option<String>,
    /// `true` when the live runtime state differs from the last
    /// saved project. Refreshed once per UI tick by
    /// [`Self::refresh_project_drift`].
    pub project_drift: bool,
    /// Coarse `(voice_name, source_span)` pairs extracted from the
    /// current `.neu` source for the strudel-style "currently
    /// playing" highlight in the source pane: one whole-declaration
    /// byte range per voice. Used as the voice-level fallback when
    /// a voice doesn't have per-token spans (expression bodies,
    /// non-linear mini-notation). Recomputed by [`Self::reparse`]
    /// whenever the source text changes.
    pub voice_spans: Vec<(String, neume_core::SourceSpan)>,
    /// Fine-grained per-event source spans keyed by voice name. For
    /// voices whose body is a linear mini-notation literal
    /// (`"bd ~ bd ~"`), the inner Vec is parallel to the voice's
    /// pattern events: the i-th span is the byte range of the i-th
    /// event's source token. Lookup wraps modulo the Vec length so
    /// pattern repeats / multiplication cycle back to the same
    /// source tokens: the live-coding UX where editing the source
    /// token immediately changes which slot lights up.
    ///
    /// Recomputed alongside [`Self::voice_spans`] by
    /// [`Self::reparse`]. Consumed by
    /// [`crate::playback_highlight::active_event_spans`].
    pub voice_event_spans: neume_dsl::voice_spans::VoiceEventSpans,
    /// Retained grammar tree and schema-derived highlight projection for the
    /// active foreign source buffer. Native Neume editing keeps using its
    /// dedicated lightweight walker.
    foreign_edit_state: Option<neume_foreign::IncrementalForeignDocument>,
    /// Typed semantic route retained across language-view switches.
    ///
    /// Its capability-specific complement preserves state omitted by the
    /// active concrete syntax, including a Tidal Mini pattern's identity.
    translation_route: Option<neume_foreign::routes::RoutedDocument>,
    /// Last wall-clock instant at which [`Self::refresh_project_drift`]
    /// ran. The ticker fires at 33ms, but drift checks lock the
    /// audio-thread world so we throttle to one check per second.
    pub last_drift_check: Instant,
    /// Last factual audio-device fault poll on the TUI control thread.
    pub last_audio_fault_poll: Instant,
    /// Last factual recovery probe label used to detect status transitions.
    last_audio_recovery_probe: Option<String>,
    /// Last recovery status key published into the rolling message log.
    last_audio_recovery_status: Option<String>,
    /// Last exact reopen attempt, used to bound retries on persistent failure.
    last_audio_recovery_attempt: Option<Instant>,
    /// Waveform-scope widget state. Toggled by F12 / M-S-w.
    pub scope: Scope,
    /// `true` to render the scope overlay.
    pub show_scope: bool,
    /// MIDI monitor widget state. Toggled by M-S-m.
    pub midi_monitor: MidiMonitor,
    /// `true` to render the MIDI monitor overlay.
    pub show_midi_monitor: bool,
    /// Modal state for the `:undo-list` overlay. `None` when the
    /// modal is closed.
    pub undo_list: Option<crate::widgets::undo_list::UndoListState>,
}

/// Maximum number of submitted command lines retained for recall.
pub const COMMAND_HISTORY_CAPACITY: usize = 64;

/// Bars armed by the M-c count-in key binding before the next play.
pub const DEFAULT_COUNT_IN_BARS: u32 = 1;

impl App {
    /// Build an app with a fresh empty buffer.
    #[must_use]
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self::with_command_channel(tx, rx)
    }

    /// Build an app pre-wired to a main-thread window-manager handle.
    /// Used by the `neume-tui` binary, which spawns its worker through
    /// [`neume_rt::run_main_thread`].
    #[must_use]
    pub fn new_with_window_manager(handle: neume_rt::WindowManagerHandle) -> Self {
        let mut app = Self::new();
        app.window_manager = Some(handle);
        app
    }

    /// Build an app wired to a caller-owned command channel; the test
    /// harness uses this to inspect produced commands without spinning
    /// up a real audio thread.
    #[must_use]
    pub fn with_command_tx(tx: CommandTx) -> Self {
        let (_unused_tx, rx) = channel();
        Self::with_command_channel(tx, rx)
    }

    /// Construct with both halves of the command channel; the run-loop
    /// uses this so it owns the receiver and can forward commands to
    /// the [`LiveRuntime`].
    #[must_use]
    pub fn with_command_channel(tx: CommandTx, rx: CommandRx) -> Self {
        let theme = Theme::default();
        let source = TextArea::default();
        Self {
            theme,
            reduced_motion: false,
            focus: Focus::Source,
            source,
            path: None,
            loaded: None,
            snapshot: Snapshot::default(),
            composition: CompositionMode::new(),
            structure_view: StructureViewState::default(),
            realization_editor: RealizationEditorState::default(),
            improv: ImprovMode::new(),
            command_text: String::new(),
            command_cursor: 0,
            command_history: VecDeque::new(),
            command_history_index: None,
            command_history_draft: String::new(),
            eval_session: EvalSession::new(0x00C0_FFEE),
            session_history: None,
            show_help: false,
            help_tab: 0,
            help_scroll: 0,
            ast_scroll: 0,
            popup_scroll: 0,
            show_log: false,
            show_language_view: false,
            language_view_menu: crate::language_view::LanguageMenu::new(),
            active_language_view: crate::language_view::LanguageView::Neume,
            show_spectrum: false,
            show_lufs: false,
            show_plugin_pane: false,
            plugin_pane_cursor: 0,
            tutorial_step: None,
            show_diagnostic: false,
            should_quit: false,
            commands: tx,
            command_rx: rx,
            runtime: None,
            pending_session_load: None,
            pending_compile_hooks: Vec::new(),
            finished_recordings: VecDeque::new(),
            audio_profile_path: None,
            audio_overrides: neume_rt::AudioInvocationOverrides::default(),
            last_live_revision_timing: None,
            last_live_revision_id: None,
            auto_reparse_delay: None,
            watch_source_file: false,
            live_swap_policy: None,
            document: DocumentSession::default(),
            displayed_revision: None,
            last_reparse_generation: None,
            pending_source_reparse: None,
            last_source_watch_poll: Instant::now(),
            window_manager: None,
            registry: CommandRegistry::with_defaults(),
            completion_registry: None,
            source_completion: SourceCompletionState::default(),
            plugin_cache: Vec::new(),
            plugin_cache_loaded: false,
            plugin_discovery_rx: None,
            effect_picker: crate::widgets::effect_picker::EffectPickerState::default(),
            instrument_picker: InstrumentPickerState::default(),
            preset_picker: None,
            preset_discovery_cache: None,
            project_path: None,
            project_hash: None,
            project_drift: false,
            voice_spans: Vec::new(),
            voice_event_spans: neume_dsl::voice_spans::VoiceEventSpans::default(),
            foreign_edit_state: None,
            translation_route: None,
            last_drift_check: Instant::now(),
            last_audio_fault_poll: Instant::now()
                .checked_sub(AUDIO_FAULT_POLL_INTERVAL)
                .unwrap_or_else(Instant::now),
            last_audio_recovery_probe: None,
            last_audio_recovery_status: None,
            last_audio_recovery_attempt: None,
            scope: Scope::new(),
            show_scope: false,
            midi_monitor: MidiMonitor::new(),
            show_midi_monitor: false,
            undo_list: None,
        }
    }

    /// Enable or disable the reduced-motion rendering policy.
    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
    }

    /// Install an evaluated music value as a reusable live clip.
    ///
    /// The dedicated `__eval__` track and scene are reused across
    /// commands. When a runtime is attached, the candidate session stays
    /// private until its correlated audio-boundary receipt commits, then the
    /// clip is launched against the committed track and scene identities.
    /// Without a runtime the updated snapshot remains directly inspectable by
    /// tests and the UI.
    pub fn schedule_eval_music(&mut self, music: EvalMusic) {
        const EVAL_NAME: &str = "__eval__";

        let mut session = self.snapshot.session.as_ref().map_or_else(
            || neume_live::Session::new("live eval"),
            |session| (**session).clone(),
        );
        let scene = session
            .scenes
            .iter()
            .position(|scene| scene.name == EVAL_NAME)
            .unwrap_or_else(|| session.add_scene(EVAL_NAME));
        let track = session
            .tracks
            .iter()
            .position(|track| track.name == EVAL_NAME)
            .unwrap_or_else(|| {
                let mut track = neume_live::Track::midi(EVAL_NAME, session.scene_count());
                track.output = String::from("synth:default").into();
                session.add_track(track)
            });
        let loop_ticks = music
            .looping
            .then_some(music.pattern.duration_ticks().max(BAR));
        session.set_clip(
            track,
            scene,
            neume_live::Clip::Midi {
                name: EVAL_NAME.to_owned(),
                pattern: music.pattern,
                loop_ticks,
            },
        );

        let plugins = self.plugins_for_candidate_session(&mut session);
        let staged = self.stage_session_ui(
            session,
            None,
            "evaluated music installed",
            None,
            Some(SessionLoadFollowUp::LaunchClip {
                track: EVAL_NAME.to_owned(),
                scene: EVAL_NAME.to_owned(),
            }),
        );
        self.admit_session_load(plugins, None, None, staged);
    }

    fn plugins_for_candidate_session(
        &self,
        session: &mut neume_live::Session,
    ) -> neume_live::LivePlugins {
        self.loaded
            .as_ref()
            .map_or_else(neume_live::LivePlugins::default, |loaded| {
                neume_live::live_plugins::from_program(loaded.program.as_ref(), session)
            })
    }

    fn stage_session_ui(
        &self,
        session: neume_live::Session,
        loaded: Option<LoadedProgram>,
        success_message: impl Into<String>,
        checkpoint_label: Option<String>,
        follow_up: Option<SessionLoadFollowUp>,
    ) -> StagedSessionUi {
        let track_states = remap_track_states(
            self.snapshot.session.as_deref(),
            &self.snapshot.track_states,
            &session,
        );
        StagedSessionUi {
            session: Arc::new(session),
            track_states,
            program: loaded.map(|loaded| StagedProgramUi::Loaded(Box::new(loaded))),
            success_message: success_message.into(),
            checkpoint_label,
            follow_up,
            consumes_recording: false,
            hooks: HookPlan::default(),
            compiled_revision: None,
        }
    }

    fn admit_session_load(
        &mut self,
        plugins: neume_live::LivePlugins,
        timing: Option<neume_live::LiveRevisionTiming>,
        revision_id: Option<neume_live::RevisionId>,
        staged: StagedSessionUi,
    ) -> bool {
        if self.pending_session_load.is_some() {
            if let Some(timing) = timing {
                timing.record_rejected_now();
            }
            if let (Some(runtime), Some(revision_id)) = (self.runtime.as_ref(), revision_id) {
                runtime.record_revision_rejected(revision_id, "another full reload is pending");
            }
            self.snapshot
                .push_message("runtime reload: another full load is pending", true);
            return false;
        }
        let Some(runtime) = self.runtime.as_ref() else {
            if let Some(timing) = timing {
                timing.record_delta_prepared_now();
                timing.record_sparse_noop_now();
            }
            self.publish_staged_session(staged, false);
            return true;
        };
        let session = (*staged.session).clone();
        let prepared_result = match (revision_id.as_ref(), timing.as_ref()) {
            (Some(revision_id), Some(timing)) => runtime.prepare_session_load_recorded(
                session,
                plugins,
                revision_id.clone(),
                timing.clone(),
            ),
            _ => runtime.prepare_session_load(session, plugins, timing.clone()),
        };
        let prepared = match prepared_result {
            Ok(prepared) => prepared,
            Err(error) => {
                if let Some(timing) = timing {
                    timing.record_rejected_now();
                }
                if let Some(revision_id) = revision_id {
                    runtime.record_revision_rejected(
                        revision_id,
                        format!("full reload preparation failed: {error}"),
                    );
                }
                self.snapshot
                    .push_message(format!("runtime reload preparation failed: {error}"), true);
                return false;
            }
        };
        if let Some(timing) = &timing {
            timing.record_delta_prepared_now();
        }
        let receipt = match runtime.commit_session_load(prepared) {
            Ok(receipt) => receipt,
            Err(error) => error.into_receipt(),
        };
        self.pending_session_load = Some(PendingSessionLoad {
            receipt: SessionLoadReceiptHandle::Runtime(receipt),
            staged,
        });
        true
    }

    fn poll_session_load(&mut self) {
        let Some(status) = self
            .pending_session_load
            .as_ref()
            .map(|pending| pending.receipt.status())
        else {
            return;
        };
        self.resolve_session_load(status);
    }

    fn resolve_session_load(&mut self, status: neume_live::SessionLoadStatus) {
        if status == neume_live::SessionLoadStatus::Pending {
            return;
        }
        let Some(pending) = self.pending_session_load.take() else {
            return;
        };
        if status == neume_live::SessionLoadStatus::Committed {
            self.publish_staged_session(pending.staged, true);
        } else {
            self.snapshot.push_message(
                format!(
                    "runtime reload did not commit: {}",
                    session_load_status_label(status)
                ),
                true,
            );
        }
    }

    fn publish_staged_session(&mut self, staged: StagedSessionUi, committed: bool) {
        self.snapshot.session = Some(Arc::clone(&staged.session));
        self.snapshot.track_states = staged.track_states;
        if let Some(program) = staged.program {
            let (program, schedule) = match program {
                StagedProgramUi::Loaded(loaded) => {
                    let loaded = *loaded;
                    self.snapshot.loaded = Some(loaded.clone());
                    if staged
                        .compiled_revision
                        .is_none_or(|compiled| compiled.document() == self.document.revision())
                    {
                        self.document.set_diagnostic(self.document.revision(), None);
                        self.show_diagnostic =
                            loaded.diagnostic.is_some() || !loaded.constraint_violations.is_empty();
                        self.refresh_source_spans(&loaded.source);
                    }
                    self.loaded = Some(loaded.clone());
                    (loaded.program, loaded.schedule)
                }
                StagedProgramUi::Program { program, schedule } => {
                    self.document.set_diagnostic(self.document.revision(), None);
                    self.snapshot.loaded = None;
                    self.loaded = None;
                    self.show_diagnostic = false;
                    (program, schedule)
                }
            };
            if let Err(error) = self.eval_session.load_program((*program).clone()) {
                self.snapshot
                    .push_message(format!("eval context: {error}"), true);
            }
            self.snapshot.program = Some(Arc::clone(&program));
            self.snapshot.schedule = schedule.as_ref().map(Arc::clone);
            self.structure_view
                .refresh_from_schedule(schedule.as_deref());
        }
        if committed {
            if let Some(runtime) = self.runtime.as_ref() {
                runtime.clear_undo();
            }
            self.undo_list = None;
        }
        if staged.consumes_recording {
            self.finished_recordings.pop_front();
        }
        if let Some(label) = staged.checkpoint_label {
            self.checkpoint_source(label);
        }
        if let Some(follow_up) = staged.follow_up {
            match follow_up {
                SessionLoadFollowUp::LaunchClip { track, scene } => {
                    let track_index = staged
                        .session
                        .tracks
                        .iter()
                        .position(|candidate| candidate.name == track);
                    let scene_index = staged
                        .session
                        .scenes
                        .iter()
                        .position(|candidate| candidate.name == scene);
                    if let (Some(runtime), Some(track_index), Some(scene_index)) =
                        (self.runtime.as_ref(), track_index, scene_index)
                    {
                        runtime.launch_clip(track_index, scene_index);
                        if let Some(state) = self.snapshot.track_states.get_mut(track_index) {
                            state.pending = Some(scene_index);
                        }
                    }
                }
                SessionLoadFollowUp::ApplyProject {
                    project,
                    actual_source_sha,
                    project_path,
                } => self.apply_loaded_project(&project, &actual_source_sha, &project_path),
            }
        }
        if let Some(revision) = staged.compiled_revision {
            self.displayed_revision = Some(revision);
            if committed {
                self.document.mark_sounding(revision);
            }
        }
        self.snapshot.push_message(staged.success_message, false);
        self.emit_hooks(staged.hooks);
    }

    fn poll_compile_hooks(&mut self) {
        let mut plans = Vec::new();
        let document = &mut self.document;
        self.pending_compile_hooks
            .retain_mut(|pending| match pending.receipt.status() {
                SparseRevisionStatus::Pending => true,
                SparseRevisionStatus::Committed => {
                    document.mark_sounding(
                        pending
                            .latest_noop_revision
                            .unwrap_or(pending.compiled_revision),
                    );
                    plans.push(std::mem::take(&mut pending.hooks));
                    plans.push(std::mem::take(&mut pending.latest_noop));
                    false
                }
                SparseRevisionStatus::Superseded => false,
            });
        for plan in plans {
            self.emit_hooks(plan);
        }
    }

    pub(crate) fn emit_hooks(&mut self, hooks: HookPlan) {
        hooks.emit(|phase, message| {
            self.snapshot
                .push_message(format!("{phase}: {message}"), false);
        });
    }

    fn stage_loaded_hooks(
        loaded: &LoadedProgram,
        phases: &[HookPhase],
    ) -> Result<HookPlan, anyhow::Error> {
        Self::stage_hooks(&loaded.program, &loaded.source, &loaded.path, phases)
    }

    pub(crate) fn stage_hooks(
        program: &neume_dsl::Program,
        source: &str,
        path: &str,
        phases: &[HookPhase],
    ) -> Result<HookPlan, anyhow::Error> {
        HookPlan::stage(program, phases).map_err(|error| {
            let diagnostic =
                neume_dsl::diagnostic::Diagnostic::from_hook_error(&error, source, path);
            anyhow::Error::new(error).context(LoadDiagnostic(diagnostic))
        })
    }

    /// Commit the evaluator's current program state to its on-disk
    /// content-addressed history.
    pub fn commit_eval_history(&mut self) -> Result<(), anyhow::Error> {
        let Some(history) = self.session_history.as_mut() else {
            return Ok(());
        };
        history
            .commit_program(self.eval_session.program(), "interactive eval")
            .map_err(anyhow::Error::from)?;
        Ok(())
    }

    /// Kick off a background plugin-discovery scan if the cache is
    /// empty and no scan is already running. The scan runs on a
    /// detached worker thread with `stderr` silenced for the scan's
    /// duration (commercial plugin bundles spray Objective-C class
    /// collision warnings and license-server connect errors during
    /// `dlopen`; in the TUI those bytes would corrupt the
    /// alternate-screen buffer). The result is drained on the UI
    /// thread by [`Self::pump_plugin_discovery`], called once per
    /// tick in the main run loop.
    pub fn ensure_plugin_cache(&mut self) {
        if self.plugin_cache_loaded || self.plugin_discovery_rx.is_some() {
            return;
        }
        // Integration tests opt out of the real-plugin scan to avoid
        // loading arbitrary system plugin DLLs on a background
        // thread; some installed plugins call `abort()` during
        // non-host-driven inspection and would otherwise SIGABRT the
        // test process. See
        // `widgets::instrument_picker::skip_plugin_scan_for_tests`.
        if crate::widgets::instrument_picker::plugin_scan_skipped() {
            self.plugin_cache = Vec::new();
            self.plugin_cache_loaded = true;
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded::<Vec<PluginDescriptor>>(1);
        self.plugin_discovery_rx = Some(rx);
        std::thread::spawn(move || {
            let plugins = neume_rt::discovery::enumerate_plugins_silenced();
            let _ = tx.send(plugins);
        });
    }

    /// Drain the background plugin-discovery channel, populating
    /// [`Self::plugin_cache`] when the worker thread finishes. Called
    /// from the main run loop once per UI tick.
    pub fn pump_plugin_discovery(&mut self) {
        let Some(rx) = self.plugin_discovery_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(plugins) => {
                self.plugin_cache = plugins;
                self.plugin_cache_loaded = true;
                self.plugin_discovery_rx = None;
                // Mirror the freshly-loaded cache into the instrument
                // picker so it doesn't spawn its own background scan
                // on first open. The three plugin pickers (instrument,
                // effect, preset) all draw from `App::plugin_cache` as
                // the canonical source.
                self.instrument_picker.set_cache(self.plugin_cache.clone());
                self.snapshot.push_message(
                    format!("plugin scan: {} plugin(s) found", self.plugin_cache.len()),
                    false,
                );
            }
            Err(crossbeam_channel::TryRecvError::Empty) => {}
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.plugin_cache_loaded = true;
                self.plugin_discovery_rx = None;
                self.snapshot
                    .push_message("plugin scan failed".to_owned(), true);
            }
        }
    }

    /// `true` while a plugin-discovery scan is running.
    #[must_use]
    pub fn plugin_discovery_in_progress(&self) -> bool {
        self.plugin_discovery_rx.is_some()
    }

    /// Open the effect picker, lazily scanning installed plugins if
    /// the cache hasn't been populated.
    pub fn open_effect_picker(&mut self) {
        self.ensure_plugin_cache();
        self.effect_picker.reset();
        self.effect_picker.open = true;
        self.effect_picker.filter_editing = false;
        self.effect_picker.cursor = 0;
    }

    /// Close the effect picker without inserting anything.
    pub fn close_effect_picker(&mut self) {
        self.effect_picker.reset();
    }

    /// Dispatch a key event while the effect picker owns input.
    fn handle_effect_picker_key(&mut self, key: KeyEvent) {
        use crate::widgets::effect_picker::{
            InsertOutcome, Row, apply_filter, effect_descriptors, flatten_tree, insert_into_source,
        };
        // Compute current rows so cursor / Enter / Tab can act on them.
        let effects = effect_descriptors(&self.plugin_cache);
        let filtered = apply_filter(&effects, &self.effect_picker.filter);
        let rows = flatten_tree(&filtered, &self.effect_picker);

        if self.effect_picker.filter_editing {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.effect_picker.filter_editing = false;
                    self.effect_picker.cursor = 0;
                    return;
                }
                KeyCode::Backspace => {
                    self.effect_picker.filter.pop();
                    self.effect_picker.cursor = 0;
                    return;
                }
                KeyCode::Char(c) => {
                    self.effect_picker.filter.push(c);
                    self.effect_picker.cursor = 0;
                    return;
                }
                _ => return,
            }
        }

        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => {
                self.close_effect_picker();
            }
            (KeyCode::Char('/'), _) => {
                self.effect_picker.filter_editing = true;
            }
            (KeyCode::Up, _) => {
                self.effect_picker.cursor = self.effect_picker.cursor.saturating_sub(1);
            }
            (KeyCode::Down, _) if !rows.is_empty() => {
                self.effect_picker.cursor = (self.effect_picker.cursor + 1).min(rows.len() - 1);
            }
            (KeyCode::Tab, _) => {
                if let Some(row) = rows.get(self.effect_picker.cursor) {
                    toggle_effect_row(&mut self.effect_picker, row);
                }
            }
            (KeyCode::Enter, _) => {
                let Some(row) = rows.get(self.effect_picker.cursor).cloned() else {
                    return;
                };
                let Row::Plugin { plugin_index, .. } = row else {
                    // Pressing Enter on a header collapses / expands it.
                    if let Some(r) = rows.get(self.effect_picker.cursor) {
                        toggle_effect_row(&mut self.effect_picker, r);
                    }
                    return;
                };
                let Some(descriptor) = filtered.get(plugin_index).cloned() else {
                    return;
                };
                let cursor_row = self.source.cursor().0;
                let mut text = self.source.lines().join("\n");
                let outcome = insert_into_source(&mut text, cursor_row, &descriptor);
                self.source =
                    TextArea::from(text.split('\n').map(str::to_owned).collect::<Vec<_>>());
                self.note_source_edit();
                let msg = match &outcome {
                    InsertOutcome::Inserted { name, row } => {
                        format!("inserted send `{name}` on row {}", row + 1)
                    }
                    InsertOutcome::Replaced { name, row } => format!(
                        "replaced send `{name}` on row {} (grammar supports only one effect per send)",
                        row + 1
                    ),
                };
                self.snapshot.push_message(msg, false);
                self.close_effect_picker();
            }
            _ => {}
        }
    }

    /// "Smart" play / stop toggle. When starting playback, if the
    /// program is a session-view file (no arrangement) and no track
    /// is currently playing anything, also launch scene 0 so the
    /// user hears something immediately. Matches the behaviour of
    /// `neume play` which auto-launches the first scene for
    /// session-view files.
    pub fn toggle_play_smart(&mut self) {
        let was_playing = self.snapshot.effective_playing();
        let cmd = if was_playing {
            Command::Stop
        } else {
            Command::Play
        };
        self.snapshot.request_playing(!was_playing);
        self.push_command(cmd);
        if was_playing {
            return;
        }
        // Just started: see if anything is queued or arranged. The
        // arrangement auto-starts via RuntimeOptions; session-view
        // files need an explicit scene launch.
        let session = match self.snapshot.session.as_ref() {
            Some(s) => Arc::clone(s),
            None => return,
        };
        if !session.arrangement.is_empty() {
            return;
        }
        let anything_active = self
            .snapshot
            .track_states
            .iter()
            .any(|s| s.playing.is_some() || s.pending.is_some());
        if anything_active {
            return;
        }
        if session.scene_count() == 0 {
            return;
        }
        self.push_command(Command::LaunchScene { scene: 0 });
        for state in &mut self.snapshot.track_states {
            state.pending = Some(0);
        }
        self.snapshot.push_message("auto-launched scene 0", false);
    }

    /// Start the interactive tutorial overlay at step 0.
    pub fn start_tutorial(&mut self) {
        self.tutorial_step = Some(0);
    }

    /// Advance the tutorial; closes the overlay if past the last
    /// step. No-op when the tutorial is not active.
    pub fn tutorial_next(&mut self) {
        let steps_len = crate::widgets::tutorial_overlay::steps().len();
        if let Some(i) = self.tutorial_step {
            if i + 1 >= steps_len {
                self.tutorial_step = None;
            } else {
                self.tutorial_step = Some(i + 1);
            }
        }
    }

    /// Step back in the tutorial.
    pub fn tutorial_prev(&mut self) {
        if let Some(i) = self.tutorial_step {
            self.tutorial_step = Some(i.saturating_sub(1));
        }
    }

    /// Dismiss the tutorial overlay.
    pub fn tutorial_dismiss(&mut self) {
        self.tutorial_step = None;
    }

    /// Cycle to the next help tab.
    pub fn help_next_tab(&mut self) {
        let n = crate::widgets::help_overlay::TAB_TITLES.len();
        self.help_tab = (self.help_tab + 1) % n;
        self.help_scroll = 0;
    }

    /// Cycle to the previous help tab.
    pub fn help_prev_tab(&mut self) {
        let n = crate::widgets::help_overlay::TAB_TITLES.len();
        self.help_tab = (self.help_tab + n - 1) % n;
        self.help_scroll = 0;
    }

    /// Scroll the help body by `delta` lines (negative = up).
    pub fn help_scroll_by(&mut self, delta: i32) {
        let next = i32::from(self.help_scroll).saturating_add(delta).max(0);
        self.help_scroll = u16::try_from(next).unwrap_or(u16::MAX);
    }

    /// Drain queued [`Command`]s from the UI thread, forwarding each
    /// one into the live runtime. Called once per UI tick.
    pub fn pump_runtime_commands(&mut self) {
        let mut pending: Vec<Command> = Vec::new();
        while let Ok(cmd) = self.command_rx.try_recv() {
            pending.push(cmd);
        }
        for cmd in pending {
            match cmd {
                Command::LoadProgram { program, name } => {
                    self.stage_program_command(program, &name);
                }
                command => {
                    if let Some(runtime) = self.runtime.as_mut() {
                        forward_command(runtime, command, &mut self.snapshot);
                    }
                }
            }
        }
    }

    fn stage_program_command(&mut self, program: Arc<neume_dsl::Program>, name: &str) {
        let (session, plugins) = match session_and_plugins_from_program(program.as_ref(), name) {
            Ok(candidate) => candidate,
            Err(error) => {
                self.snapshot
                    .push_message(format!("runtime reload preparation failed: {error}"), true);
                return;
            }
        };
        let loaded = self
            .loaded
            .as_ref()
            .filter(|loaded| Arc::ptr_eq(&loaded.program, &program))
            .cloned();
        let projects_loaded_program = loaded.is_some();
        let mut staged =
            self.stage_session_ui(session, loaded, format!("loaded {name}"), None, None);
        if !projects_loaded_program {
            staged.program = Some(StagedProgramUi::Program {
                schedule: neume_standard::schedule(program.as_ref())
                    .ok()
                    .map(Arc::new),
                program,
            });
        }
        self.admit_session_load(plugins, None, None, staged);
    }

    /// Drain finished `:rec` takes from the runtime. Each take is
    /// wrapped in a `Clip::Audio` and placed in the corresponding
    /// track's first empty slot, with a status message naming the
    /// take. No-op when the runtime is detached.
    pub fn collect_finished_recordings(&mut self) {
        if self.pending_session_load.is_some() {
            return;
        }
        if self.finished_recordings.is_empty()
            && let Some(take) = self
                .runtime
                .as_ref()
                .and_then(neume_live::LiveRuntime::try_recv_recording)
        {
            self.finished_recordings.push_back(take);
        }
        let Some(take) = self.finished_recordings.front() else {
            return;
        };
        let take_track = take.track;
        let take_name = take.name.clone();
        let mut clip = neume_live::Clip::from_audio_source(&take.name, &take.source);
        // Persist the take to a WAV asset beside the source so a
        // later project save references the file rather than
        // embedding raw samples, and a reload restores it. When no
        // source path is known yet the take stays in RAM (path
        // `None`); the next save still writes it once a path exists.
        if let Some(wav_path) = self.take_asset_path(take) {
            match clip.persist_take(&wav_path) {
                Ok(()) => self
                    .snapshot
                    .push_message(format!("wrote take asset {}", wav_path.display()), false),
                Err(err) => self
                    .snapshot
                    .push_message(format!("take asset write failed: {err}"), true),
            }
        }
        let mut session = match self.snapshot.session.as_ref() {
            Some(session) => (**session).clone(),
            None => return,
        };
        let Some(track) = session.tracks.get_mut(take_track) else {
            self.snapshot.push_message(
                format!("recorded take {take_name} targets missing track {take_track}"),
                true,
            );
            return;
        };
        let slot = track
            .clip_slots
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                track.clip_slots.push(None);
                track.clip_slots.len() - 1
            });
        track.clip_slots[slot] = Some(clip);
        let plugins = self.plugins_for_candidate_session(&mut session);
        let mut staged = self.stage_session_ui(
            session,
            None,
            format!("recorded {take_name} into track {take_track} slot {slot}"),
            None,
            None,
        );
        staged.consumes_recording = true;
        self.admit_session_load(plugins, None, None, staged);
    }

    /// Resolve the WAV asset path for a finished take: an `.assets`
    /// directory beside the loaded `.neu` source, named after the take
    /// and its track so concurrent arms never collide. `None` when no
    /// source path is loaded yet.
    fn take_asset_path(&self, take: &neume_live::FinishedRecording) -> Option<PathBuf> {
        let source = self.path.as_ref()?;
        let stem = source.file_stem().map_or_else(
            || "session".to_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        let dir = source.parent().map_or_else(
            || PathBuf::from(format!("{stem}.assets")),
            |p| p.join(format!("{stem}.assets")),
        );
        let safe: String = take
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        Some(dir.join(format!("track{}_{safe}.wav", take.track)))
    }

    /// Pull the latest telemetry from the runtime into [`Self::snapshot`].
    pub fn refresh_runtime_snapshot(&mut self) {
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        runtime.flush_recording_evidence();
        let snap = runtime.snapshot();
        // Update per-track playing state.
        let mask = snap.tracks_playing;
        for (i, state) in self.snapshot.track_states.iter_mut().enumerate() {
            let bit = if i < 64 { (mask >> i) & 1 } else { 0 };
            state.playing = if bit == 1 {
                Some(state.playing.unwrap_or(0))
            } else {
                None
            };
        }
        // Push a single short-term reading into the rolling history so
        // the LUFS widget can render a recent-values mini-histogram.
        if self.snapshot.master_lufs_history.len() >= 256 {
            self.snapshot.master_lufs_history.pop_front();
        }
        self.snapshot
            .master_lufs_history
            .push_back(snap.master_lufs_short_term);
        self.snapshot.install_runtime(snap);
    }

    /// Start (or restart) the live runtime against the current
    /// session. Idempotent - drops any prior runtime first so a fresh
    /// audio thread spins up.
    pub fn start_runtime(&mut self) {
        let Some(loaded) = self.loaded.as_ref() else {
            self.snapshot
                .push_message("no program loaded; cannot start runtime", true);
            return;
        };
        let label = self.label_for_status();
        let (session, plugins) =
            match session_and_plugins_from_program(loaded.program.as_ref(), &label) {
                Ok(pair) => pair,
                Err(err) => {
                    self.snapshot.push_message(format!("runtime: {err}"), true);
                    return;
                }
            };
        for diag in &plugins.diagnostics {
            self.snapshot
                .push_message(format!("plugin: {}", diag.summary()), true);
        }
        let audio_profile = match self.load_audio_profile() {
            Ok(profile) => profile,
            Err(error) => {
                self.snapshot.push_message(error, true);
                return;
            }
        };
        // Drop the prior runtime before starting a new one so the audio
        // device is released first.
        self.runtime = None;
        self.poll_compile_hooks();
        self.pending_compile_hooks.clear();
        self.pending_session_load = None;
        let arrangement_len = session.arrangement.len();
        let plugin_count = plugins.instruments.iter().filter(|p| p.is_some()).count();
        // Default behaviour matches `neume play`: if the file is an
        // arrangement, auto-schedule the timeline at start. Otherwise
        // leave the runtime idle; the user fires a scene with Space /
        // Enter / `:launch` when they want to hear it.
        let options = RuntimeOptions {
            auto_start_arrangement: arrangement_len > 0,
            loop_arrangement: false,
            audio_profile: Some(audio_profile),
            audio_overrides: self.audio_overrides.clone(),
            ..RuntimeOptions::default()
        };
        let start_result = if let Some(handle) = self.window_manager.clone() {
            LiveRuntime::start_with_plugins_and_windows(session, plugins, &options, handle)
        } else {
            LiveRuntime::start_with_plugins(session, plugins, &options)
        };
        match start_result {
            Ok(rt) => {
                let mode = if arrangement_len > 0 {
                    format!("arrangement ({arrangement_len} section(s))")
                } else {
                    "session view".to_owned()
                };
                // Match `neume play`: drop launch quantize so a
                // Space-press fires a clip at tick 0 rather than
                // sitting silent until the next bar boundary. Mirror the
                // installed value into the improv state so the transport
                // bar shows the same quantize the runtime is using.
                rt.set_launch_quantize(neume_live::LaunchQuantize::None);
                self.improv.quantize = neume_live::LaunchQuantize::None;
                let plugins_msg = if plugin_count == 0 {
                    String::new()
                } else {
                    format!(", {plugin_count} plugin instrument(s)")
                };
                self.snapshot.push_message(
                    format!(
                        "runtime: audio at {} Hz, synth on, {mode}{plugins_msg}",
                        rt.sample_rate()
                    ),
                    false,
                );
                self.runtime = Some(rt);
                if let Some(revision) = self.displayed_revision {
                    self.document.mark_sounding(revision);
                }
                self.install_monitors();
            }
            Err(err) => {
                self.snapshot.push_message(format!("runtime: {err}"), true);
            }
        }
    }

    /// Select the explicit profile loaded by this application edge.
    pub fn set_audio_profile_path(&mut self, path: impl Into<PathBuf>) {
        self.audio_profile_path = Some(path.into());
    }

    pub(crate) fn load_audio_profile(&self) -> Result<neume_rt::AudioProfile, String> {
        let path = self.audio_profile_path.as_ref().ok_or_else(|| {
            "runtime: select an audio profile with --audio-profile PATH or :audio-profile PATH"
                .to_owned()
        })?;
        let source = std::fs::read_to_string(path).map_err(|error| {
            format!(
                "runtime: could not read audio profile `{}`: {error}",
                path.display()
            )
        })?;
        neume_rt::AudioProfile::from_toml(&source)
            .map_err(|error| format!("runtime: audio profile `{}`: {error}", path.display()))
    }

    /// Stop the live runtime.
    pub fn stop_runtime(&mut self) {
        if self.runtime.take().is_some() {
            self.poll_compile_hooks();
            self.pending_compile_hooks.clear();
            self.pending_session_load = None;
            self.snapshot.push_message("runtime: stopped", false);
        }
    }

    /// Load a `.neu` file by path. Errors are surfaced through the
    /// status line rather than panicking.
    pub fn open(&mut self, path: impl AsRef<Path>) -> Result<(), AppError> {
        let path = path.as_ref().to_path_buf();
        let source = read_source_file(&path)?;
        self.install_source_buffer(Some(path.clone()), &source)?;
        let loaded = match load_source(&path.to_string_lossy(), &source) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.capture_source_diagnostic(&error);
                return Err(AppError::Bridge(error));
            }
        };
        self.set_loaded(Some(path), loaded)
    }

    /// Replace the in-memory program with the one loaded from `source`.
    pub fn load_buffer(&mut self, label: &str, source: &str) -> Result<(), AppError> {
        self.install_source_buffer(None, source)?;
        let loaded = match load_source(label, source) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.capture_source_diagnostic(&error);
                return Err(AppError::Bridge(error));
            }
        };
        self.set_loaded(None, loaded)
    }

    /// Install source text as the active editable document without
    /// requiring it to parse. This is the editor/semantic boundary:
    /// source state advances immediately, while [`Self::loaded`] keeps
    /// representing the last program that compiled successfully.
    fn install_source_buffer(
        &mut self,
        path: Option<PathBuf>,
        source: &str,
    ) -> Result<(), AppError> {
        if source.len() > neume_app::document::MAX_SOURCE_BYTES {
            return Err(AppError::Bridge(anyhow!(
                neume_app::document::DocumentError::SourceTooLarge
            )));
        }
        let editor = TextArea::from(source.lines().map(str::to_owned).collect::<Vec<_>>());
        self.document
            .load(editor.lines().join("\n"), path.as_ref().map(|_| source))
            .map_err(|error| AppError::Bridge(anyhow!(error)))?;
        self.show_document_in_editor(path, editor);
        Ok(())
    }

    fn show_document_in_editor(&mut self, path: Option<PathBuf>, editor: TextArea<'static>) {
        self.source = editor;
        self.translation_route = None;
        self.ast_scroll = 0;
        if path.is_none() {
            self.watch_source_file = false;
        }
        self.path = path;
        self.pending_source_reparse = None;
        self.last_reparse_generation = None;
        self.last_live_revision_id = None;
        let editor_source = self.current_source();
        self.refresh_source_spans(&editor_source);
        self.document.checkpoint("load");
    }

    fn capture_source_diagnostic(&mut self, error: &anyhow::Error) {
        let diagnostic = error
            .downcast_ref::<LoadDiagnostic>()
            .map(|load| load.0.clone());
        self.document
            .set_diagnostic(self.document.revision(), diagnostic);
        self.show_diagnostic = self.document.diagnostic().is_some();
    }

    fn refresh_source_spans(&mut self, source: &str) {
        if self.active_language_view == crate::language_view::LanguageView::Neume {
            self.foreign_edit_state = None;
            self.voice_spans = neume_dsl::voice_spans::voice_spans(source);
            self.voice_event_spans = neume_dsl::voice_spans::voice_event_spans(source);
            return;
        }
        if let Ok(state) =
            neume_foreign::IncrementalForeignDocument::new(self.active_language_view, source)
        {
            self.voice_spans = state.voice_spans().to_vec();
            self.voice_event_spans = state.voice_event_spans().clone();
            self.foreign_edit_state = Some(state);
        } else {
            self.foreign_edit_state = None;
            self.voice_spans = neume_foreign::views::voice_spans::extract_voice_spans_for_language(
                self.active_language_view,
                source,
            );
            self.voice_event_spans =
                neume_foreign::views::voice_spans::extract_voice_event_spans_for_language(
                    self.active_language_view,
                    source,
                );
        }
    }

    fn update_foreign_edit_projection(&mut self, source: &str) {
        if self.active_language_view == crate::language_view::LanguageView::Neume {
            return;
        }
        let updated = self
            .foreign_edit_state
            .as_mut()
            .filter(|state| state.language() == self.active_language_view)
            .and_then(|state| state.update(source).ok());
        if updated.is_some() {
            if let Some(state) = &self.foreign_edit_state {
                self.voice_spans = state.voice_spans().to_vec();
                self.voice_event_spans = state.voice_event_spans().clone();
            }
        } else {
            self.refresh_source_spans(source);
        }
    }

    fn set_loaded(&mut self, path: Option<PathBuf>, loaded: LoadedProgram) -> Result<(), AppError> {
        let hooks = if loaded.schedule_error.is_some() {
            HookPlan::default()
        } else {
            match Self::stage_loaded_hooks(&loaded, &[HookPhase::Compile, HookPhase::Load]) {
                Ok(hooks) => hooks,
                Err(error) => {
                    self.capture_source_diagnostic(&error);
                    return Err(AppError::Bridge(error));
                }
            }
        };
        self.install_source_buffer(path, &loaded.source)?;
        let revision = self.document.request_compile();
        let compiled_revision = self
            .document
            .finish_compile(revision, loaded.schedule_error.is_none());
        self.document.set_diagnostic(self.document.revision(), None);
        self.session_history = None;
        if let Some(source_path) = self.path.as_ref() {
            let store_path = history_path_for_source(source_path);
            match SessionHistory::open(&store_path, "neume-tui") {
                Ok(mut history) => {
                    match history.commit_program(loaded.program.as_ref(), "open composition") {
                        Ok(_) => self.session_history = Some(history),
                        Err(error) => self
                            .snapshot
                            .push_message(format!("history: {error}"), true),
                    }
                }
                Err(error) => self
                    .snapshot
                    .push_message(format!("history: {error}"), true),
            }
        }
        if self.runtime.is_some() {
            if let Some(error) = &loaded.schedule_error {
                self.document
                    .set_diagnostic(self.document.revision(), loaded.diagnostic.clone());
                self.show_diagnostic = self.document.diagnostic().is_some();
                self.snapshot.push_message(error.clone(), true);
                return Ok(());
            }
            let label = self.label_for_status();
            let (session, plugins) =
                match session_and_plugins_from_program(loaded.program.as_ref(), &label) {
                    Ok(candidate) => candidate,
                    Err(error) => {
                        self.snapshot.push_message(
                            format!("runtime reload preparation failed: {error}"),
                            true,
                        );
                        return Ok(());
                    }
                };
            let mut staged = self.stage_session_ui(
                session,
                Some(loaded),
                format!("loaded {label}"),
                Some("load".to_owned()),
                None,
            );
            staged.hooks = hooks;
            staged.compiled_revision = compiled_revision;
            self.admit_session_load(plugins, None, None, staged);
            return Ok(());
        }
        if let Err(error) = self.eval_session.load_program((*loaded.program).clone()) {
            self.snapshot
                .push_message(format!("eval context: {error}"), true);
        }
        self.snapshot.program = Some(Arc::clone(&loaded.program));
        self.snapshot.schedule = loaded.schedule.as_ref().map(Arc::clone);
        self.structure_view
            .refresh_from_schedule(loaded.schedule.as_deref());
        self.snapshot.loaded = Some(loaded.clone());
        if let Some(err) = &loaded.schedule_error {
            // Surface the bare error one-line on the status bar, and
            // auto-open the rich diagnostic pane so the user sees
            // the row/col, source snippet, and "did you mean …?"
            // hints without needing to ask for it.
            self.snapshot.push_message(err.clone(), true);
            self.show_diagnostic = loaded.diagnostic.is_some();
        } else if loaded.constraint_violations.is_empty() {
            self.snapshot
                .push_message(format!("loaded {}", self.label_for_status()), false);
            self.show_diagnostic = false;
        } else {
            self.snapshot.push_message(
                format!(
                    "constraints: {} violation(s)",
                    loaded.constraint_violations.len()
                ),
                true,
            );
            self.show_diagnostic = true;
        }
        // Re-derive the live session view for improv mode.
        match session_from_program(loaded.program.as_ref(), &self.label_for_status()) {
            Ok(session) => {
                let session = Arc::new(session);
                self.snapshot.session = Some(Arc::clone(&session));
                self.snapshot.track_states = track_states_from_session(&session);
                self.emit_hooks(hooks);
            }
            Err(err) => {
                self.snapshot.push_message(err.to_string(), true);
            }
        }
        self.loaded = Some(loaded);
        self.displayed_revision = compiled_revision;
        // Initial buffer state is itself a checkpoint so the user can
        // `:undo-buffer` all the way back to the as-loaded contents.
        self.start_runtime();
        Ok(())
    }

    /// Pull the buffer text out of the editor.
    pub fn current_source(&self) -> String {
        self.source.lines().join("\n")
    }

    /// Whether the editor has unsaved changes.
    pub fn modified(&self) -> bool {
        self.document.modified()
    }

    /// Shared source revisions, history, and diagnostics for this editor.
    pub const fn document(&self) -> &DocumentSession {
        &self.document
    }

    /// Path of the external edit that conflicts with the editor.
    pub fn source_watch_conflict(&self) -> Option<&Path> {
        self.path
            .as_deref()
            .filter(|_| self.document.has_disk_conflict())
    }

    /// Source checkpoints retained by the shared document session.
    pub fn source_history(&self) -> &VecDeque<SourceCheckpoint> {
        self.document.history().items()
    }

    fn source_generation(&self) -> u64 {
        self.document.revision().get()
    }

    /// Replace the visible editor text and notify document automation.
    pub fn replace_source_text(&mut self, source: &str) {
        self.source = TextArea::from(source.split('\n').map(str::to_owned).collect::<Vec<_>>());
        self.note_source_edit();
    }

    fn adopt_editor_text(&mut self) -> Result<bool, AppError> {
        let revision = self.document.revision();
        let next = self
            .document
            .replace(revision, self.current_source())
            .map_err(|error| AppError::Bridge(anyhow!(error)))?;
        Ok(next != revision)
    }

    fn queue_source_reparse_at(
        &mut self,
        trigger: SourceReparseTrigger,
        delay: Duration,
        now: Instant,
    ) {
        self.pending_source_reparse = Some(PendingSourceReparse {
            generation: self.source_generation(),
            due_at: now + delay,
            trigger,
        });
    }

    fn note_source_edit_at(&mut self, now: Instant) {
        match self.adopt_editor_text() {
            Ok(true) => self.schedule_editor_reparse(now),
            Ok(false) => {}
            Err(error) => {
                self.source = TextArea::from(
                    self.document
                        .source()
                        .split('\n')
                        .map(str::to_owned)
                        .collect::<Vec<_>>(),
                );
                self.snapshot.push_message(error.to_string(), true);
            }
        }
    }

    fn schedule_editor_reparse(&mut self, now: Instant) {
        if let Some(delay) = self
            .auto_reparse_delay
            .filter(|_| !self.document.has_disk_conflict())
        {
            self.queue_source_reparse_at(SourceReparseTrigger::BufferEdit, delay, now);
        }
    }

    fn note_source_edit(&mut self) {
        self.note_source_edit_at(Instant::now());
    }

    /// Enable editor-buffer autoreparse with `delay`, or disable it with
    /// `None`. Enabling while the buffer is already modified schedules the
    /// current generation immediately through the same debounce path.
    pub fn set_auto_reparse_delay(&mut self, delay: Option<Duration>) {
        self.auto_reparse_delay = delay;
        if let Some(delay) = delay {
            if self.modified() && !self.document.has_disk_conflict() {
                self.queue_source_reparse_at(
                    SourceReparseTrigger::BufferEdit,
                    delay,
                    Instant::now(),
                );
            }
            self.snapshot
                .push_message(format!("autoreparse on ({} ms)", delay.as_millis()), false);
        } else {
            if self
                .pending_source_reparse
                .is_some_and(|pending| pending.trigger == SourceReparseTrigger::BufferEdit)
            {
                self.pending_source_reparse = None;
            }
            self.snapshot.push_message("autoreparse off", false);
        }
    }

    /// Enable or disable bounded polling of the currently bound source file.
    pub fn set_source_watch_enabled(&mut self, enabled: bool) -> Result<(), AppError> {
        self.set_source_watch_enabled_at(enabled, Instant::now())
    }

    fn set_source_watch_enabled_at(&mut self, enabled: bool, now: Instant) -> Result<(), AppError> {
        if enabled {
            let path = self.path.as_ref().ok_or_else(|| {
                AppError::Bridge(anyhow!("no path bound; save or open a source file first"))
            })?;
            if !self.document.has_disk_baseline() {
                self.document.watch_baseline(&read_source_file(path)?);
            }
            self.watch_source_file = true;
            self.last_source_watch_poll = now;
            self.snapshot
                .push_message(format!("watching {}", path.display()), false);
        } else {
            self.watch_source_file = false;
            self.document.clear_disk_conflict();
            if self
                .pending_source_reparse
                .is_some_and(|pending| pending.trigger == SourceReparseTrigger::ExternalFile)
            {
                self.pending_source_reparse = None;
            }
            self.snapshot.push_message("source watch off", false);
        }
        Ok(())
    }

    /// Select an explicit sparse-swap policy. `None` follows the scheduled
    /// session's launch quantization, which is the original TUI behavior.
    pub fn set_live_swap_policy(&mut self, policy: Option<neume_live::SwapPolicy>) {
        self.live_swap_policy = policy;
        self.snapshot.push_message(
            format!("swap policy {}", self.live_swap_policy_description()),
            false,
        );
    }

    /// Human-readable current sparse-swap policy for the command surface.
    #[must_use]
    pub fn live_swap_policy_description(&self) -> String {
        match self.live_swap_policy {
            None => "boundary session (default)".to_owned(),
            Some(neume_live::SwapPolicy::Cut) => "cut".to_owned(),
            Some(neume_live::SwapPolicy::Boundary(quantize)) => {
                format!("boundary {}", launch_quantize_label(quantize))
            }
            Some(neume_live::SwapPolicy::Crossfade { over }) => {
                format!("crossfade {over} ticks")
            }
        }
    }

    fn pump_source_automation_at(&mut self, now: Instant) {
        let pending_is_due = self
            .pending_source_reparse
            .is_some_and(|pending| pending.due_at <= now);
        let watch_poll_is_due = now.saturating_duration_since(self.last_source_watch_poll)
            >= SOURCE_WATCH_POLL_INTERVAL;
        if self.watch_source_file && (watch_poll_is_due || pending_is_due) {
            self.last_source_watch_poll = now;
            if !self.poll_watched_source_at(now) {
                if pending_is_due && let Some(pending) = self.pending_source_reparse.as_mut() {
                    pending.due_at = now + SOURCE_WATCH_POLL_INTERVAL;
                }
                return;
            }
        }

        let Some(pending) = self.pending_source_reparse else {
            return;
        };
        if pending.due_at > now {
            return;
        }
        self.pending_source_reparse = None;
        if pending.generation != self.source_generation() {
            return;
        }
        if let Err(error) = self.reparse_generation(pending.generation) {
            self.snapshot
                .push_message(format!("automatic reparse: {error}"), true);
        }
    }

    fn poll_watched_source_at(&mut self, now: Instant) -> bool {
        let Some(path) = self.path.clone() else {
            self.watch_source_file = false;
            return false;
        };
        let source = match read_source_file(&path) {
            Ok(source) => source,
            Err(error) => {
                self.snapshot
                    .push_message(format!("source watch: {error}"), true);
                return false;
            }
        };
        let editor = TextArea::from(source.lines().map(str::to_owned).collect::<Vec<_>>());
        match self
            .document
            .observe_disk(&source, editor.lines().join("\n"))
        {
            Ok(DiskChange::Unchanged) => return true,
            Ok(DiskChange::Conflict) => {
                self.pending_source_reparse = None;
                self.snapshot.push_message(
                    format!(
                        "external change conflict for {}; editor and sounding revision retained",
                        path.display()
                    ),
                    true,
                );
                return true;
            }
            Ok(DiskChange::Reloaded(_)) => {}
            Err(error) => {
                self.snapshot
                    .push_message(format!("source watch: {error}"), true);
                return false;
            }
        }
        self.show_document_in_editor(Some(path.clone()), editor);
        let delay = self
            .auto_reparse_delay
            .unwrap_or(DEFAULT_SOURCE_REPARSE_DEBOUNCE);
        self.queue_source_reparse_at(SourceReparseTrigger::ExternalFile, delay, now);
        self.snapshot.push_message(
            format!("external source update queued from {}", path.display()),
            false,
        );
        true
    }

    /// Retain a bounded snapshot of the current source with the supplied label.
    pub fn checkpoint_source(&mut self, label: impl Into<String>) {
        match self.adopt_editor_text() {
            Ok(_) => self.document.checkpoint(label),
            Err(error) => self.snapshot.push_message(error.to_string(), true),
        }
    }

    /// Restore the latest source checkpoint as an unsaved edit.
    pub fn undo_buffer(&mut self) -> Option<String> {
        let checkpoint = match self.document.restore_checkpoint() {
            Ok(checkpoint) => checkpoint?,
            Err(error) => {
                self.snapshot.push_message(error.to_string(), true);
                return None;
            }
        };
        let lines = checkpoint
            .text
            .split('\n')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.source = TextArea::from(lines);
        self.schedule_editor_reparse(Instant::now());
        self.refresh_source_spans(&checkpoint.text);
        Some(checkpoint.label)
    }

    /// Command-level undo: ask the live runtime to dispatch the
    /// inverse of the most recent undoable record. Returns `true`
    /// when something was undone.
    pub fn undo_command(&mut self) -> bool {
        let Some(rt) = self.runtime.as_ref() else {
            self.snapshot
                .push_message("no runtime; nothing to undo", true);
            return false;
        };
        if rt.undo() {
            self.snapshot.push_message("undo", false);
            true
        } else {
            self.snapshot.push_message("nothing to undo", false);
            false
        }
    }

    /// Command-level redo: re-apply the most recently undone record.
    pub fn redo_command(&mut self) -> bool {
        let Some(rt) = self.runtime.as_ref() else {
            self.snapshot
                .push_message("no runtime; nothing to redo", true);
            return false;
        };
        if rt.redo() {
            self.snapshot.push_message("redo", false);
            true
        } else {
            self.snapshot.push_message("nothing to redo", false);
            false
        }
    }

    /// Open / close the `:undo-list` modal overlay.
    pub fn toggle_undo_list(&mut self) {
        if self.undo_list.is_some() {
            self.undo_list = None;
        } else {
            let records = self
                .runtime
                .as_ref()
                .map(neume_live::LiveRuntime::undo_log)
                .unwrap_or_default();
            self.undo_list = Some(crate::widgets::undo_list::UndoListState::new(records));
        }
    }

    /// Save the source buffer to `path` (defaults to the currently
    /// loaded path).
    pub fn save(&mut self, target: Option<&Path>) -> Result<(), AppError> {
        let Some(path) = target.map(Path::to_path_buf).or_else(|| self.path.clone()) else {
            return Err(AppError::Bridge(anyhow!(
                "no path bound; use `:save <path>`"
            )));
        };
        self.adopt_editor_text()?;
        let source = self.document.source().to_owned();
        let revision = self.document.revision();
        // Preserve saving an in-progress draft. Parsed buffers stage hooks
        // from the exact source about to be written.
        let program = neume_dsl::parse(&source).ok();
        let hooks = program
            .as_ref()
            .map(|program| {
                Self::stage_hooks(
                    program,
                    &source,
                    &path.to_string_lossy(),
                    &[HookPhase::Save],
                )
            })
            .transpose()
            .map_err(AppError::Bridge)?;
        std::fs::write(&path, &source)?;
        if let Some(hooks) = hooks {
            self.emit_hooks(hooks);
        }
        self.checkpoint_source(format!("save {}", path.display()));
        self.path = Some(path.clone());
        self.document
            .mark_saved(revision)
            .map_err(|error| AppError::Bridge(anyhow!(error)))?;
        if let Some(program) = program {
            self.eval_session
                .load_program(program)
                .map_err(|error| AppError::Bridge(anyhow!(error)))?;
            if self.session_history.is_none() {
                let store_path = history_path_for_source(&path);
                self.session_history = Some(
                    SessionHistory::open(&store_path, "neume-tui")
                        .map_err(|error| AppError::Bridge(anyhow!(error)))?,
                );
            }
            let history = self
                .session_history
                .as_mut()
                .ok_or_else(|| AppError::Bridge(anyhow!("history initialization failed")))?;
            history
                .commit_program(self.eval_session.program(), "save composition")
                .map_err(|error| AppError::Bridge(anyhow!(error)))?;
        }
        match self.reparse() {
            Ok(()) => self
                .snapshot
                .push_message(format!("saved {}", path.display()), false),
            Err(error) => self.snapshot.push_message(
                format!(
                    "saved {}; live reparse failed, runtime unchanged: {error}",
                    path.display()
                ),
                true,
            ),
        }
        Ok(())
    }

    /// Capture the current live runtime state to a `.neume-project`
    /// file. The default path is `<source-basename>.neume-project`
    /// next to the source file. Sets [`Self::project_path`] and
    /// [`Self::project_hash`] so the status-bar drift indicator
    /// resets to "clean".
    pub fn save_project(&mut self, target: Option<&Path>) -> Result<(), AppError> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| AppError::Bridge(anyhow!("no runtime; load a program first")))?;
        let source_path = self
            .path
            .as_ref()
            .ok_or_else(|| AppError::Bridge(anyhow!("no source path bound; :save first")))?
            .clone();
        let source_bytes = std::fs::read(&source_path)?;
        let hooks = std::str::from_utf8(&source_bytes)
            .ok()
            .and_then(|source| {
                neume_dsl::parse(source).ok().map(|program| {
                    Self::stage_hooks(
                        &program,
                        source,
                        &source_path.to_string_lossy(),
                        &[HookPhase::Save],
                    )
                })
            })
            .transpose()
            .map_err(AppError::Bridge)?;
        let source_sha = neume_live::sha256_hex(&source_bytes);
        let source_file = source_path.to_string_lossy().to_string();
        let (mut project, state_diagnostics) = runtime
            .capture_project_with_plugin_state(&source_file, &source_sha)
            .ok_or_else(|| AppError::Bridge(anyhow!("audio thread poisoned; cannot capture")))?;
        for diagnostic in state_diagnostics {
            self.snapshot
                .push_message(format!("project: {}", diagnostic.summary()), true);
        }
        let out_path = target.map_or_else(|| default_project_path(&source_path), Path::to_path_buf);
        project
            .save(&out_path)
            .map_err(|e| AppError::Bridge(anyhow!("project save failed: {e}")))?;
        self.project_path = Some(out_path.clone());
        self.project_hash = runtime.capture_project("", "").map(|p| p.content_hash());
        if let Some(hooks) = hooks {
            self.emit_hooks(hooks);
        }
        self.snapshot
            .push_message(format!("saved project -> {}", out_path.display()), false);
        Ok(())
    }

    /// Read a `.neume-project` file, open the source it references
    /// (if not already loaded), and apply its overrides through the
    /// live runtime. Diagnostics from
    /// [`neume_live::Project::apply_with_source`] are surfaced to the
    /// status bar.
    pub fn load_project(&mut self, path: &Path) -> Result<(), AppError> {
        let project = neume_live::Project::load(path)
            .map_err(|e| AppError::Bridge(anyhow!("project load failed: {e}")))?;
        if self.pending_session_load.is_some() {
            return Err(AppError::Bridge(anyhow!(
                "cannot load a project while another full session load is pending"
            )));
        }
        // Open the source the project names if we don't already have
        // it loaded. Relative paths resolve next to the project file.
        let source_path = resolve_project_source(path, &project.source_file);
        let already_loaded = self.path.as_ref() == Some(&source_path);
        if !already_loaded {
            let had_runtime = self.runtime.is_some();
            self.open(&source_path)?;
            if let Some(pending) = self.pending_session_load.as_mut() {
                pending.staged.success_message = format!("loaded project {}", path.display());
                pending.staged.follow_up = Some(SessionLoadFollowUp::ApplyProject {
                    project: Box::new(project),
                    actual_source_sha: neume_live::sha256_hex(&std::fs::read(&source_path)?),
                    project_path: path.to_path_buf(),
                });
                return Ok(());
            }
            if had_runtime {
                return Err(AppError::Bridge(anyhow!(
                    "project source was not admitted by the live runtime"
                )));
            }
        }
        if self.runtime.is_none() {
            return Err(AppError::Bridge(anyhow!("runtime did not start")));
        }
        let source_bytes = std::fs::read(&source_path)?;
        let actual_sha = neume_live::sha256_hex(&source_bytes);
        self.apply_loaded_project(&project, &actual_sha, path);
        Ok(())
    }

    fn apply_loaded_project(
        &mut self,
        project: &neume_live::Project,
        actual_source_sha: &str,
        path: &Path,
    ) {
        let Some(runtime) = self.runtime.as_ref() else {
            self.snapshot
                .push_message("project: runtime is unavailable", true);
            return;
        };
        let mut diagnostic_count = 0;
        for diagnostic in runtime.restore_project_plugin_states(project) {
            diagnostic_count += 1;
            self.snapshot
                .push_message(format!("project: {}", diagnostic.summary()), true);
        }
        let diagnostics = project.apply_with_source(runtime, actual_source_sha);
        diagnostic_count += diagnostics.len();
        for diagnostic in diagnostics {
            self.snapshot
                .push_message(format!("project: {}", diagnostic.summary()), true);
        }
        self.project_path = Some(path.to_path_buf());
        self.project_hash = runtime.capture_project("", "").map(|p| p.content_hash());
        self.snapshot.push_message(
            format!(
                "loaded project {} ({diagnostic_count} diagnostic(s))",
                path.display()
            ),
            false,
        );
    }

    /// Recompute the live project hash and update
    /// [`Self::project_drift`]. Called once per UI tick from the run
    /// loop so the status-bar drift indicator stays current.
    pub fn refresh_project_drift(&mut self) {
        let Some(runtime) = self.runtime.as_ref() else {
            self.project_drift = false;
            return;
        };
        let Some(baseline) = self.project_hash.as_ref() else {
            self.project_drift = false;
            return;
        };
        // Use an empty source file / SHA for the hash check: the
        // content_hash deliberately excludes timestamps and the
        // source-binding header reduces to the same constant on both
        // sides of the comparison.
        let Some(project) = runtime.capture_project("", "") else {
            return;
        };
        let current = project.content_hash();
        self.project_drift = &current != baseline;
    }

    /// Re-parse + re-walk + re-schedule the in-buffer source.
    pub fn reparse(&mut self) -> Result<(), AppError> {
        self.adopt_editor_text()?;
        self.pending_source_reparse = None;
        self.reparse_generation(self.source_generation())
    }

    fn reparse_generation(&mut self, generation: u64) -> Result<(), AppError> {
        if generation != self.source_generation() {
            return Ok(());
        }
        self.poll_compile_hooks();
        self.last_reparse_generation = Some(generation);
        let document_revision = self.document.request_compile();
        let label = self.label_for_status();
        let source = self.current_source();
        let revision_timing = neume_live::LiveRevisionTiming::begin();
        self.last_live_revision_timing = Some(revision_timing.clone());
        let revision_id =
            neume_live::RevisionId::new(format!("source-generation-{generation:016x}"));
        let parent_revision_id = self.last_live_revision_id.replace(revision_id.clone());
        if let Some(runtime) = self.runtime.as_ref() {
            runtime.record_revision_accepted(
                revision_id.clone(),
                parent_revision_id,
                neume_live::sha256_hex(source.as_bytes()),
            );
        }
        let previous_schedule = self.snapshot.schedule.clone();
        let previous_session = self.snapshot.session.clone();
        let loaded = match load_source_with_timing(&label, &source, &revision_timing) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.document.finish_compile(document_revision, false);
                revision_timing.record_rejected_now();
                if let Some(runtime) = self.runtime.as_ref() {
                    runtime.record_revision_rejected(
                        revision_id,
                        format!("source parse failed: {error}"),
                    );
                }
                self.capture_source_diagnostic(&error);
                return Err(AppError::Bridge(error));
            }
        };
        if let Some(err) = &loaded.schedule_error {
            self.document.finish_compile(document_revision, false);
            revision_timing.record_rejected_now();
            if let Some(runtime) = self.runtime.as_ref() {
                runtime.record_revision_rejected(
                    revision_id,
                    format!("source scheduling failed: {err}"),
                );
            }
            self.document
                .set_diagnostic(self.document.revision(), loaded.diagnostic.clone());
            self.show_diagnostic = self.document.diagnostic().is_some();
            self.snapshot.push_message(err.clone(), true);
            return Ok(());
        }
        let session = match session_from_program(loaded.program.as_ref(), &label) {
            Ok(session) => session,
            Err(error) => {
                self.document.finish_compile(document_revision, false);
                revision_timing.record_rejected_now();
                if let Some(runtime) = self.runtime.as_ref() {
                    runtime.record_revision_rejected(
                        revision_id,
                        format!("session construction failed: {error}"),
                    );
                }
                self.snapshot.push_message(error.to_string(), true);
                return Ok(());
            }
        };
        let hooks = match Self::stage_loaded_hooks(&loaded, &[HookPhase::Compile]) {
            Ok(hooks) => hooks,
            Err(error) => {
                self.document.finish_compile(document_revision, false);
                revision_timing.record_rejected_now();
                if let Some(runtime) = self.runtime.as_ref() {
                    runtime.record_revision_rejected(revision_id, error.to_string());
                }
                self.capture_source_diagnostic(&error);
                return Err(AppError::Bridge(error));
            }
        };
        let compiled = self
            .document
            .finish_compile(document_revision, true)
            .expect("synchronous compile retains current editor revision");
        let policy = self
            .live_swap_policy
            .unwrap_or(neume_live::SwapPolicy::Boundary(session.launch_quantize));
        let runtime_update = plan_reparse_runtime_update(
            previous_schedule.as_deref(),
            loaded.schedule.as_deref(),
            previous_session.as_deref(),
            &session,
            &loaded.program,
            &label,
            policy,
        );
        match runtime_update {
            Some(ReparseRuntimeUpdate::Delta { delta, policy }) => {
                let mut staged = self.stage_session_ui(
                    session,
                    Some(loaded),
                    "reparsed",
                    Some("reparse".to_owned()),
                    None,
                );
                if let Some(runtime) = self.runtime.as_ref() {
                    revision_timing.record_delta_prepared_now();
                    if let Some(receipt) = runtime.apply_delta_recorded_with_receipt(
                        revision_id.clone(),
                        &delta,
                        policy,
                        revision_timing.clone(),
                    ) {
                        self.pending_compile_hooks.push(PendingCompileHooks {
                            receipt,
                            hooks,
                            latest_noop: HookPlan::default(),
                            compiled_revision: compiled,
                            latest_noop_revision: None,
                        });
                    } else {
                        self.snapshot
                            .push_message("runtime reload: sparse swap admission rejected", true);
                        return Ok(());
                    }
                } else {
                    revision_timing.record_delta_prepared_now();
                    revision_timing.record_sparse_noop_now();
                    staged.hooks = hooks;
                }
                staged.compiled_revision = Some(compiled);
                self.publish_staged_session(staged, false);
            }
            Some(ReparseRuntimeUpdate::Full { program, name }) => {
                let (session, plugins) =
                    match session_and_plugins_from_program(program.as_ref(), &name) {
                        Ok(candidate) => candidate,
                        Err(error) => {
                            revision_timing.record_rejected_now();
                            if let Some(runtime) = self.runtime.as_ref() {
                                runtime.record_revision_rejected(
                                    revision_id,
                                    format!("full reload construction failed: {error}"),
                                );
                            }
                            self.snapshot.push_message(
                                format!("runtime reload preparation failed: {error}"),
                                true,
                            );
                            return Ok(());
                        }
                    };
                let mut staged = self.stage_session_ui(
                    session,
                    Some(loaded),
                    "reparsed",
                    Some("reparse".to_owned()),
                    None,
                );
                staged.hooks = hooks;
                staged.compiled_revision = Some(compiled);
                self.admit_session_load(plugins, Some(revision_timing), Some(revision_id), staged);
            }
            None => {
                revision_timing.record_delta_prepared_now();
                revision_timing.record_sparse_noop_now();
                if let Some(runtime) = self.runtime.as_ref() {
                    runtime.record_live_evidence(
                        neume_live::LiveEvidenceEvent::RevisionClassified {
                            revision_id: revision_id.clone(),
                            classification: neume_live::RevisionClassification::Sparse,
                        },
                    );
                    runtime.record_revision_queue_action(
                        revision_id,
                        neume_live::RevisionQueueAction::Dropped {
                            reason: "source revision changed no runtime schedule".to_owned(),
                        },
                    );
                }
                let mut staged = self.stage_session_ui(
                    session,
                    Some(loaded),
                    "reparsed",
                    Some("reparse".to_owned()),
                    None,
                );
                if let Some(pending) = self.pending_compile_hooks.last_mut() {
                    pending.latest_noop = hooks;
                    pending.latest_noop_revision = Some(compiled);
                } else {
                    if self.runtime.is_some() {
                        self.document.mark_sounding(compiled);
                    }
                    staged.hooks = hooks;
                }
                staged.compiled_revision = Some(compiled);
                self.publish_staged_session(staged, false);
            }
        }
        Ok(())
    }

    /// Reload from disk (discarding buffer changes); returns an error
    /// when no file is bound.
    pub fn reload(&mut self) -> Result<(), AppError> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| AppError::Bridge(anyhow!("no file-bound buffer loaded")))?;
        self.open(path)
    }

    /// Toggle composition / improv.
    pub fn toggle_mode(&mut self) {
        self.snapshot.mode = match self.snapshot.mode {
            Mode::Composition => Mode::Improv,
            Mode::Improv => Mode::Composition,
        };
        self.focus = match self.snapshot.mode {
            Mode::Composition => Focus::Source,
            Mode::Improv => Focus::Grid,
        };
    }

    /// True when the command bar owns input.
    #[must_use]
    pub fn command_bar_open(&self) -> bool {
        self.focus == Focus::CommandBar
    }

    /// Open the ex-style command bar.
    pub fn open_command_bar(&mut self) {
        self.focus = Focus::CommandBar;
        self.command_text.clear();
        self.command_cursor = 0;
        self.command_history_index = None;
        self.command_history_draft.clear();
    }

    /// Close the command bar; does not run anything.
    pub fn close_command_bar(&mut self) {
        if self.focus == Focus::CommandBar {
            self.focus = match self.snapshot.mode {
                Mode::Composition => Focus::Source,
                Mode::Improv => Focus::Grid,
            };
        }
        self.command_text.clear();
        self.command_cursor = 0;
        self.command_history_index = None;
        self.command_history_draft.clear();
    }

    /// Execute the line currently in the command bar.
    pub fn submit_command(&mut self) {
        let line = std::mem::take(&mut self.command_text);
        if !line.trim().is_empty() {
            if self.command_history.len() == COMMAND_HISTORY_CAPACITY {
                self.command_history.pop_front();
            }
            self.command_history.push_back(line.clone());
        }
        self.close_command_bar();
        self.run_command_line(&line);
    }

    /// Load and apply a theme file. Invalid or unreadable files reset
    /// the palette to the default and add an error to the status log.
    pub fn load_theme_path(&mut self, path: &Path) {
        match Theme::from_toml_file(path) {
            Ok(theme) => {
                self.theme = theme;
                self.snapshot
                    .push_message(format!("theme loaded: {}", path.display()), false);
            }
            Err(error) => {
                self.theme = Theme::default();
                self.snapshot.push_message(
                    format!("theme {}: {error}; using default", path.display()),
                    true,
                );
            }
        }
    }

    /// Apply the theme named by `NEUME_THEME`, if the variable is set.
    pub fn load_theme_from_env(&mut self) {
        let Some(path) = std::env::var_os("NEUME_THEME") else {
            return;
        };
        self.load_theme_path(Path::new(&path));
    }

    /// Parse and run a single command line (no leading `:`).
    pub fn run_command_line(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        // Commands that open a popup should always start at the top,
        // even when they replace another popup without an intervening
        // dismissal.
        self.popup_scroll = 0;
        let registry = self.registry.clone();
        let mut ctx = CommandContext { app: self };
        if let Err(err) = registry.dispatch(trimmed, &mut ctx) {
            self.snapshot.push_message(err.to_string(), true);
        }
    }

    /// Run any keymap-mapped input event.
    pub fn handle_event(&mut self, event: &InputEvent) {
        match event {
            InputEvent::Key(k) => self.handle_key(*k),
            InputEvent::Paste(text) => self.handle_paste(text),
            InputEvent::Tick
            | InputEvent::Resize(_, _)
            | InputEvent::FocusGained
            | InputEvent::FocusLost
            | InputEvent::Mouse(_) => {}
        }
    }

    fn handle_paste(&mut self, text: &str) {
        if self.command_bar_open() {
            for character in text.chars() {
                self.command_insert(character);
            }
            return;
        }
        let source_modal_open = self.undo_list.is_some()
            || self.effect_picker.open
            || self.snapshot.popup.is_some()
            || self.source_completion.is_open()
            || self.instrument_picker.open
            || self.show_language_view
            || self.preset_picker.is_some();
        if source_modal_open
            || self.snapshot.mode != Mode::Composition
            || self.focus != Focus::Source
        {
            return;
        }
        let before = self.current_source();
        let _ = self.source.insert_str(text);
        let after = self.current_source();
        if after != before {
            self.update_foreign_edit_projection(&after);
            self.note_source_edit();
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        // Input priority follows render priority from front to back:
        // undo-list is painted last, then the effect picker, then the
        // generic popup. Every other overlay and workspace pane is
        // visually beneath those three.
        if self.undo_list.is_some() {
            self.handle_undo_list_key(key);
            return;
        }
        if self.effect_picker.open {
            self.handle_effect_picker_key(key);
            return;
        }
        if self.snapshot.popup.is_some() {
            match (key.code, key.modifiers) {
                (KeyCode::Up | KeyCode::Char('k'), _) => {
                    self.popup_scroll_by(-1);
                    return;
                }
                (KeyCode::Down | KeyCode::Char('j'), _) => {
                    self.popup_scroll_by(1);
                    return;
                }
                (KeyCode::PageUp, _) => {
                    self.popup_scroll_by(-8);
                    return;
                }
                (KeyCode::PageDown, _) => {
                    self.popup_scroll_by(8);
                    return;
                }
                (KeyCode::Esc, _) => {
                    self.snapshot.popup = None;
                    self.popup_scroll = 0;
                    return;
                }
                _ => {}
            }
            // A popup is modal even for keys it does not handle.
            // Never leak arbitrary input, focus changes, or global
            // overlay toggles into the workspace underneath it.
            return;
        }
        if self.source_completion.is_open() {
            self.handle_source_completion_key(key);
            return;
        }
        // Global keys (command bar must consume Esc first).
        if self.command_bar_open() {
            self.handle_command_bar_key(key);
            return;
        }
        // Instrument picker captures everything while open, except
        // its own toggle (F4 / M-i), which closes the modal.
        if self.instrument_picker.open {
            let is_toggle = matches!(
                (key.code, key.modifiers),
                (KeyCode::F(4), _) | (KeyCode::Char('i'), KeyModifiers::ALT)
            );
            if is_toggle {
                self.toggle_instrument_picker();
                return;
            }
            self.handle_instrument_picker_key(key);
            return;
        }
        // Language-view picker, when open, intercepts every key so
        // the underlying composition / improv keymaps don't see them.
        if self.show_language_view {
            self.handle_language_view_key(key);
            return;
        }
        // Tutorial captures Enter / arrows / Esc when active.
        if self.tutorial_step.is_some() && self.focus != Focus::Source {
            match (key.code, key.modifiers) {
                (KeyCode::Enter | KeyCode::Right, _) => {
                    self.tutorial_next();
                    return;
                }
                (KeyCode::Backspace | KeyCode::Left, _) => {
                    self.tutorial_prev();
                    return;
                }
                (KeyCode::Esc, _) => {
                    self.tutorial_dismiss();
                    return;
                }
                _ => {}
            }
        }
        // Help overlay captures its own nav (tabs, scroll) before
        // falling through to the rest of the keymap.
        if self.show_help {
            match (key.code, key.modifiers) {
                (KeyCode::Left, _) => {
                    self.help_prev_tab();
                    return;
                }
                (KeyCode::Right, _) => {
                    self.help_next_tab();
                    return;
                }
                (KeyCode::Up | KeyCode::Char('k'), _) => {
                    self.help_scroll_by(-1);
                    return;
                }
                (KeyCode::Down | KeyCode::Char('j'), _) => {
                    self.help_scroll_by(1);
                    return;
                }
                (KeyCode::PageUp, _) => {
                    self.help_scroll_by(-8);
                    return;
                }
                (KeyCode::PageDown, _) => {
                    self.help_scroll_by(8);
                    return;
                }
                (KeyCode::Esc, _) => {
                    self.show_help = false;
                    return;
                }
                _ => {}
            }
        }
        // Preset picker captures input while open.
        if self.preset_picker.is_some() {
            self.handle_preset_picker_key(key);
            return;
        }
        // While the scope is visible, plain w/a/t control its time
        // window, amplitude scale, and trigger. Higher-priority modals
        // above have already had first refusal, and all other keys
        // continue to the global and workspace keymaps below.
        if self.show_scope {
            match (key.code, key.modifiers) {
                (KeyCode::Char('w'), KeyModifiers::NONE) => {
                    self.scope.cycle_window();
                    self.snapshot.push_message(
                        format!("scope window {}", self.scope.time_window.label()),
                        false,
                    );
                    return;
                }
                (KeyCode::Char('a'), KeyModifiers::NONE) => {
                    self.scope.toggle_amp_scale();
                    self.snapshot.push_message(
                        format!("scope scale {}", self.scope.amp_scale.label()),
                        false,
                    );
                    return;
                }
                (KeyCode::Char('t'), KeyModifiers::NONE) => {
                    self.scope.toggle_trigger();
                    self.snapshot.push_message(
                        format!(
                            "scope trigger {}",
                            if self.scope.trigger.enabled {
                                "on"
                            } else {
                                "off"
                            }
                        ),
                        false,
                    );
                    return;
                }
                _ => {}
            }
        }
        // Esc dismisses overlay popups + the diagnostic pane.
        if matches!(key.code, KeyCode::Esc) {
            if self.show_diagnostic {
                self.show_diagnostic = false;
                return;
            }
            if self.snapshot.popup.is_some() {
                self.snapshot.popup = None;
                self.popup_scroll = 0;
                return;
            }
        }
        #[allow(clippy::match_same_arms)]
        match (key.code, key.modifiers) {
            (KeyCode::F(1), _) => {
                self.show_help = !self.show_help;
                return;
            }
            (KeyCode::F(3), _) => {
                self.show_diagnostic = !self.show_diagnostic;
                return;
            }
            // F5 is the universal "play / stop" toggle. It works
            // from any focus (including the source editor) and any
            // mode, so a user in composition mode can hit play
            // without context-switching or learning Ctrl-Space.
            (KeyCode::F(5), _) => {
                self.toggle_play_smart();
                return;
            }
            // F6 rewinds the transport. Universal counterpart to
            // F5, focus-independent.
            (KeyCode::F(6), _) => {
                self.snapshot.request_transport_tick(0);
                self.push_command(Command::Rewind);
                return;
            }
            (KeyCode::F(2), _) => {
                self.toggle_mode();
                return;
            }
            // Emacs convention: every Ctrl-<letter> chord that
            // emacs binds to a cursor / edit command is reserved for
            // the tui-textarea editor when focus is on the source.
            // That covers C-a / C-b / C-d / C-e / C-f / C-h / C-k /
            // C-n / C-p / C-t / C-v / C-w / C-y. Neume commands use
            // F-keys and Meta- (Alt-) chords instead.

            // M-x / `:` open the command bar (emacs convention for
            // "execute extended command"). `:` is the vim-style
            // alias; both are accepted.
            (KeyCode::Char(':'), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.open_command_bar();
                return;
            }
            (KeyCode::Char('x'), KeyModifiers::ALT) => {
                self.open_command_bar();
                return;
            }
            // M-/ requests typed package completion at the source cursor.
            (KeyCode::Char('/'), KeyModifiers::ALT) if self.focus == Focus::Source => {
                self.open_source_completion();
                return;
            }
            // M-s save, M-r reparse, M-o reload, M-l log-toggle.
            // tui-textarea does not bind any of M-s / M-r / M-o /
            // M-l, so these are safe to use everywhere including
            // inside the source editor.
            (KeyCode::Char('s'), KeyModifiers::ALT) => {
                if let Err(err) = self.save(None) {
                    self.snapshot.push_message(err.to_string(), true);
                }
                return;
            }
            (KeyCode::Char('r'), KeyModifiers::ALT) => {
                if let Err(err) = self.reparse() {
                    self.snapshot.push_message(err.to_string(), true);
                }
                return;
            }
            (KeyCode::Char('o'), KeyModifiers::ALT) => {
                if let Err(err) = self.reload() {
                    self.snapshot.push_message(err.to_string(), true);
                }
                return;
            }
            (KeyCode::Char('l'), KeyModifiers::ALT) => {
                self.show_log = !self.show_log;
                return;
            }
            // M-c arms a one-bar count-in before the next play; M-k
            // fires a MIDI panic (all-notes-off) without stopping the
            // transport. tui-textarea binds neither chord, so they are
            // safe everywhere including the source editor.
            (KeyCode::Char('c'), KeyModifiers::ALT) => {
                self.push_command(Command::ArmCountIn(DEFAULT_COUNT_IN_BARS));
                self.snapshot.count_in_bars = DEFAULT_COUNT_IN_BARS;
                self.snapshot
                    .push_message(format!("count-in {DEFAULT_COUNT_IN_BARS} bar(s)"), false);
                return;
            }
            (KeyCode::Char('k'), KeyModifiers::ALT) => {
                self.push_command(Command::MidiPanic);
                self.snapshot.push_message("midi panic", false);
                return;
            }
            // Language View picker. The primary chord is M-S-v (V
            // for "View"), matching the existing M-S-<letter> family
            // used by other overlay toggles (M-S-s spectrum, M-S-l
            // LUFS, M-S-w scope, M-S-m MIDI monitor, M-S-p preset
            // picker). This chord is reliable on every terminal that
            // supports the Alt modifier.
            //
            // Ctrl-Shift-L is accepted as a secondary chord on
            // terminals that speak the kitty keyboard protocol
            // (which disambiguates Ctrl-Shift-<letter>). Classic
            // xterm-protocol terminals collapse Shift into the
            // character, so this chord is fragile there. The
            // Alt-Shift-V primary always works, and the `:language`
            // ex-command is the keyboard-free fallback for terminals
            // that intercept the M-S-v chord at the OS level.
            (KeyCode::Char('V'), m)
                if m.contains(KeyModifiers::ALT) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.toggle_language_view_menu();
                return;
            }
            // Kitty-protocol form 1: terminal disambiguates the
            // chord and reports `KeyCode::Char('L')` with the
            // CONTROL modifier alone (the uppercase letter already
            // encodes the shift).
            (KeyCode::Char('L'), m) if m.contains(KeyModifiers::CONTROL) => {
                self.toggle_language_view_menu();
                return;
            }
            // Kitty-protocol form 2: terminal reports
            // `KeyCode::Char('l')` with CONTROL|SHIFT (lowercase
            // letter + both modifier flags).
            (KeyCode::Char('l'), m)
                if m.contains(KeyModifiers::CONTROL) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.toggle_language_view_menu();
                return;
            }
            // M-z command-level undo; M-Z redo. Ctrl-_ (emacs canonical
            // undo) is the secondary undo alias for terminals that
            // forward the underscore chord. These are intentionally
            // disjoint from the tui-textarea binding (Ctrl-U undo /
            // Ctrl-R redo) which remains for source-buffer character
            // undo when focus is on the editor.
            (KeyCode::Char('z'), KeyModifiers::ALT) => {
                self.undo_command();
                return;
            }
            (KeyCode::Char('Z'), m)
                if m.contains(KeyModifiers::ALT) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.redo_command();
                return;
            }
            (KeyCode::Char('y'), KeyModifiers::ALT) => {
                self.redo_command();
                return;
            }
            (KeyCode::Char('_'), KeyModifiers::CONTROL) => {
                self.undo_command();
                return;
            }
            // F9 / M-9 toggles the plugin parameter pane. C-p was
            // wrong (it's emacs previous-line); the function-key
            // primary is paired with a Meta- chord secondary.
            (KeyCode::F(9), _) => {
                self.toggle_plugin_pane();
                return;
            }
            // F10 / M-S-s toggles the master spectrum analyser overlay.
            (KeyCode::F(10), _) => {
                self.show_spectrum = !self.show_spectrum;
                return;
            }
            (KeyCode::Char('S'), m)
                if m.contains(KeyModifiers::ALT) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.show_spectrum = !self.show_spectrum;
                return;
            }
            // F11 / M-S-l toggles the master LUFS / true-peak overlay.
            (KeyCode::F(11), _) => {
                self.show_lufs = !self.show_lufs;
                return;
            }
            (KeyCode::Char('L'), m)
                if m.contains(KeyModifiers::ALT) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.show_lufs = !self.show_lufs;
                return;
            }
            // F12 / M-S-w toggles the waveform scope.
            (KeyCode::F(12), _) => {
                self.toggle_scope();
                return;
            }
            (KeyCode::Char('W'), m)
                if m.contains(KeyModifiers::ALT) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.toggle_scope();
                return;
            }
            // M-S-m toggles the live MIDI / plugin event monitor.
            // (F-key slots F1..F12 are all occupied by other overlays
            // and pickers, so the MIDI monitor is reachable through
            // an emacs-aligned Meta chord only.)
            (KeyCode::Char('M'), m)
                if m.contains(KeyModifiers::ALT) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.toggle_midi_monitor();
                return;
            }
            // F4 / M-i opens the Ableton-style instrument picker. F4
            // is the cross-terminal primary; the M-i secondary lets
            // emacs-fluent users keep their hands on the home row.
            (KeyCode::F(4), _) => {
                self.toggle_instrument_picker();
                return;
            }
            (KeyCode::Char('i'), KeyModifiers::ALT) => {
                self.toggle_instrument_picker();
                return;
            }
            // F7 / M-e opens the effect picker. (M-e in emacs is
            // forward-sentence which we don't bind; the override is
            // intentional and consistent with M-i for the instrument
            // picker.)
            (KeyCode::F(7), _) => {
                self.open_effect_picker();
                return;
            }
            (KeyCode::Char('e'), KeyModifiers::ALT) => {
                self.open_effect_picker();
                return;
            }
            (KeyCode::Char('g'), KeyModifiers::ALT) => {
                self.toggle_focused_plugin_gui();
                return;
            }
            // F8 / M-S-p opens the preset picker for the bus at the
            // cursor.
            (KeyCode::F(8), _) => {
                self.open_preset_picker();
                return;
            }
            (KeyCode::Char('P'), m)
                if m.contains(KeyModifiers::ALT) && m.contains(KeyModifiers::SHIFT) =>
            {
                self.open_preset_picker();
                return;
            }
            // Source-focused Tab inserts a literal tab character.
            // BackTab remains available to leave the source pane.
            (KeyCode::Tab, _) if self.focus != Focus::Source => {
                self.cycle_focus_forward();
                return;
            }
            (KeyCode::BackTab, _) => {
                self.cycle_focus_back();
                return;
            }
            // Ctrl-Space: play / stop, works on any focus including
            // the source editor (for terminals that forward the
            // chord). The match-arm body is identical to the F5
            // handler above by design; both share the
            // `toggle_play_smart` entry point.
            (KeyCode::Char(' '), KeyModifiers::CONTROL) => {
                self.toggle_play_smart();
                return;
            }
            // Plain Space: play / stop only when focus is not on the
            // source editor (where Space must insert a literal
            // character).
            (KeyCode::Char(' '), _) if self.focus != Focus::Source => {
                self.toggle_play_smart();
                return;
            }
            // Backspace rewinds, with the same focus guard so a
            // source-edit Backspace still deletes a character.
            (KeyCode::Backspace, _) if self.focus != Focus::Source => {
                self.snapshot.request_transport_tick(0);
                self.push_command(Command::Rewind);
                return;
            }
            _ => {}
        }
        // Plugin pane cursor: Up/Down navigate the parameter list when
        // the pane is open and the editor doesn't own focus.
        if self.show_plugin_pane && self.focus != Focus::Source {
            match key.code {
                KeyCode::Up => {
                    self.plugin_pane_cursor_up();
                    return;
                }
                KeyCode::Down => {
                    self.plugin_pane_cursor_down();
                    return;
                }
                _ => {}
            }
        }
        match self.snapshot.mode {
            Mode::Composition => self.handle_composition_key(key),
            Mode::Improv => self.handle_improv_key(key),
        }
    }

    /// Return the semantic capability retained for the active translation.
    #[must_use]
    pub fn active_translation_capability(&self) -> Option<neume_foreign::routes::RouteCapability> {
        self.translation_route
            .as_ref()
            .map(neume_foreign::routes::RoutedDocument::capability)
    }

    /// Switch through one explicit semantic route. Returns `true` when the
    /// target was constructed and installed.
    pub fn switch_language_route(&mut self, route: crate::language_view::LanguageRoute) -> bool {
        let from = self.active_language_view;
        let already_selected =
            from == route.target && self.active_translation_capability() == Some(route.capability);
        if !already_selected && !self.retranslate_source(from, route) {
            return false;
        }
        self.active_language_view = route.target;
        self.refresh_voice_spans_for_active_view();
        true
    }

    /// Re-emit the current source-pane text through a valid typed semantic
    /// route. An ambiguous document is refused until its capability is
    /// selected by a prior routed view.
    ///
    /// Returns `true` when the translation succeeded and the buffer
    /// was replaced. On a parse or emit failure the buffer is left
    /// unchanged, a diagnostic naming the target language and error is
    /// pushed, and the function returns `false` so a failed
    /// translation never destroys the user's source.
    fn retranslate_source(
        &mut self,
        from: crate::language_view::LanguageView,
        route: crate::language_view::LanguageRoute,
    ) -> bool {
        let current = self.source.lines().to_vec().join("\n");
        let policy = neume_foreign::routes::TranslationPolicy::default();
        let translated =
            if let Some(mut routed) = self.translation_route.clone().filter(|routed| {
                routed.language() == from && routed.capability() == route.capability
            }) {
                routed.replace_source(neume_foreign::routes::ScoreSource::text(current));
                neume_foreign::routes::translate_routed_document(&routed, route.target, policy)
            } else {
                neume_foreign::routes::translate_with_capability(
                    &neume_foreign::routes::ForeignDocument::text(from, current),
                    route.target,
                    route.capability,
                    policy,
                )
            };
        match translated {
            Ok(translated) => {
                let neume_foreign::routes::ScoreSource::Text(source) = translated.source() else {
                    let label = crate::language_view::route_label(route);
                    self.snapshot.push_message(
                        format!("{label} view unavailable: target carrier is binary"),
                        true,
                    );
                    return false;
                };
                let lines: Vec<String> = source.lines().map(str::to_owned).collect();
                self.source = tui_textarea::TextArea::from(lines);
                self.translation_route = Some(translated);
                true
            }
            Err(err) => {
                let label = crate::language_view::route_label(route);
                self.snapshot
                    .push_message(format!("{label} view unavailable: {err}"), true);
                false
            }
        }
    }

    /// Recompute [`Self::voice_spans`] (and the fine-grained
    /// [`Self::voice_event_spans`] when applicable) against the
    /// currently-displayed source, dispatched by
    /// [`Self::active_language_view`]. Called after switching the
    /// active view so the playback-highlight overlay keeps painting
    /// the correct byte ranges in the new foreign-rendered text.
    pub fn refresh_voice_spans_for_active_view(&mut self) {
        let source = self.current_source();
        self.refresh_source_spans(&source);
    }

    /// Toggle the Ctrl-Shift-L language-view picker. Resets the
    /// menu cursor to the entry matching the currently-active view
    /// when opening.
    pub fn toggle_language_view_menu(&mut self) {
        if self.show_language_view {
            self.show_language_view = false;
            return;
        }
        let active = self.active_language_view;
        let active_capability = self.active_translation_capability();
        let entries = self.available_language_routes();
        self.language_view_menu =
            crate::language_view::LanguageMenu::for_entries(entries, active, active_capability);
        self.show_language_view = true;
    }

    fn available_language_routes(&self) -> Vec<crate::language_view::LanguageRoute> {
        let policy = neume_foreign::routes::TranslationPolicy::default();
        let current = self.source.lines().to_vec().join("\n");
        let active = self.active_language_view;
        if let Some(mut routed) = self
            .translation_route
            .clone()
            .filter(|routed| routed.language() == active)
        {
            routed.replace_source(neume_foreign::routes::ScoreSource::text(current));
            let capability = routed.capability();
            neume_foreign::Language::all()
                .into_iter()
                .filter_map(|target| {
                    neume_foreign::routes::translate_routed_document(&routed, target, policy)
                        .is_ok_and(|document| document.source().as_text().is_some())
                        .then_some(neume_foreign::routes::RouteDescriptor { capability, target })
                })
                .collect::<Vec<_>>()
        } else {
            let document = neume_foreign::routes::ForeignDocument::text(active, current);
            neume_foreign::routes::available_document_routes(&document, policy)
                .into_iter()
                .filter(|route| {
                    neume_foreign::routes::translate_with_capability(
                        &document,
                        route.target,
                        route.capability,
                        policy,
                    )
                    .is_ok_and(|routed| routed.source().as_text().is_some())
                })
                .collect::<Vec<_>>()
        }
    }

    /// Install the immutable package registry used by source completion.
    ///
    /// Registration and law checking remain control-side responsibilities;
    /// the TUI only queries this frozen snapshot.
    pub fn install_completion_registry(&mut self, registry: neume_package::RegistrySnapshot) {
        self.completion_registry = Some(registry);
    }

    /// Query active imports plus the typed cursor context and open completion.
    pub fn open_source_completion(&mut self) {
        let Some(registry) = self.completion_registry.as_ref() else {
            self.snapshot
                .push_message("package completion registry is not installed", true);
            return;
        };
        self.source_completion
            .open(registry, self.snapshot.program.as_deref());
        if !self.source_completion.is_open() {
            self.snapshot
                .push_message("no applicable package completions", false);
        }
    }

    fn handle_source_completion_key(&mut self, key: KeyEvent) {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => self.source_completion.close(),
            (KeyCode::Up | KeyCode::Char('k'), _) => {
                self.source_completion.select_previous();
            }
            (KeyCode::Down | KeyCode::Char('j'), _) => {
                self.source_completion.select_next();
            }
            (KeyCode::Enter, _) => {
                if let Some(selection) = self.source_completion.accept_selected() {
                    let applicability = match selection.record.applicability {
                        neume_app::completion::ApplicabilityRecord::Applicable => {
                            "applicable".to_owned()
                        }
                        neume_app::completion::ApplicabilityRecord::RequiresBridge { from, to } => {
                            format!("requires bridge {from} -> {to}")
                        }
                    };
                    self.snapshot.push_message(
                        format!(
                            "selected package completion `{}` ({applicability})",
                            selection.record.key
                        ),
                        false,
                    );
                }
            }
            _ => {}
        }
    }

    fn handle_language_view_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.show_language_view = false;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.language_view_menu.move_up();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.language_view_menu.move_down();
            }
            KeyCode::Enter => {
                let Some(route) = self.language_view_menu.current() else {
                    self.show_language_view = false;
                    return;
                };
                let switched = self.switch_language_route(route);
                self.show_language_view = false;
                if switched {
                    let label = crate::language_view::route_label(route);
                    self.snapshot
                        .push_message(format!("language view: {label}"), false);
                }
            }
            _ => {}
        }
    }

    fn handle_undo_list_key(&mut self, key: KeyEvent) {
        let Some(state) = self.undo_list.as_mut() else {
            return;
        };
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) | (KeyCode::Char('q'), _) => {
                self.undo_list = None;
            }
            (KeyCode::Up | KeyCode::Char('k'), _) => state.cursor_up(),
            (KeyCode::Down | KeyCode::Char('j'), _) => state.cursor_down(),
            (KeyCode::Enter, _) => {
                let count = state.undo_count();
                self.undo_list = None;
                if count == 0 {
                    self.snapshot
                        .push_message("undo-list: nothing to undo", false);
                    return;
                }
                let Some(rt) = self.runtime.as_ref() else {
                    self.snapshot.push_message("no runtime; cannot undo", true);
                    return;
                };
                let mut applied = 0;
                for _ in 0..count {
                    if !rt.undo() {
                        break;
                    }
                    applied += 1;
                }
                self.snapshot
                    .push_message(format!("undid {applied} record(s)"), false);
            }
            _ => {}
        }
    }

    fn handle_preset_picker_key(&mut self, key: KeyEvent) {
        let Some(picker) = self.preset_picker.as_mut() else {
            return;
        };
        if picker.filtering {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => picker.filtering = false,
                KeyCode::Backspace => picker.filter_pop(),
                KeyCode::Char(c) => picker.filter_push(c),
                _ => {}
            }
            return;
        }
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => self.close_preset_picker(),
            (KeyCode::Enter, _) => self.apply_preset_picker(),
            (KeyCode::Down | KeyCode::Char('j'), _) => picker.cursor_down(),
            (KeyCode::Up | KeyCode::Char('k'), _) => picker.cursor_up(),
            (KeyCode::Char(' '), _) | (KeyCode::Right, _) | (KeyCode::Left, _) => {
                picker.toggle_under_cursor();
            }
            (KeyCode::Char('/'), _) => picker.filtering = true,
            _ => {}
        }
    }

    fn handle_command_bar_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.close_command_bar(),
            KeyCode::Enter => self.submit_command(),
            KeyCode::Left => {
                self.command_cursor = self.command_cursor.saturating_sub(1);
            }
            KeyCode::Right => {
                self.command_cursor =
                    (self.command_cursor + 1).min(self.command_text.chars().count());
            }
            KeyCode::Home => self.command_cursor = 0,
            KeyCode::End => self.command_cursor = self.command_text.chars().count(),
            KeyCode::Backspace => self.command_backspace(),
            KeyCode::Delete => self.command_delete(),
            KeyCode::Up => self.command_history_up(),
            KeyCode::Down => self.command_history_down(),
            KeyCode::Tab => self.command_complete(),
            KeyCode::Char(c) => self.command_insert(c),
            _ => {}
        }
    }

    fn command_insert(&mut self, c: char) {
        self.stop_command_history_browse();
        let byte = char_to_byte_index(&self.command_text, self.command_cursor);
        self.command_text.insert(byte, c);
        self.command_cursor += 1;
    }

    fn command_backspace(&mut self) {
        if self.command_cursor == 0 {
            return;
        }
        self.stop_command_history_browse();
        let start = char_to_byte_index(&self.command_text, self.command_cursor - 1);
        let end = char_to_byte_index(&self.command_text, self.command_cursor);
        self.command_text.replace_range(start..end, "");
        self.command_cursor -= 1;
    }

    fn command_delete(&mut self) {
        if self.command_cursor >= self.command_text.chars().count() {
            return;
        }
        self.stop_command_history_browse();
        let start = char_to_byte_index(&self.command_text, self.command_cursor);
        let end = char_to_byte_index(&self.command_text, self.command_cursor + 1);
        self.command_text.replace_range(start..end, "");
    }

    fn command_history_up(&mut self) {
        if self.command_history.is_empty() {
            return;
        }
        let next = if let Some(index) = self.command_history_index {
            index.saturating_sub(1)
        } else {
            self.command_history_draft.clone_from(&self.command_text);
            self.command_history.len() - 1
        };
        self.command_history_index = Some(next);
        self.command_text.clone_from(&self.command_history[next]);
        self.command_cursor = self.command_text.chars().count();
    }

    fn command_history_down(&mut self) {
        let Some(index) = self.command_history_index else {
            return;
        };
        if index + 1 < self.command_history.len() {
            let next = index + 1;
            self.command_history_index = Some(next);
            self.command_text.clone_from(&self.command_history[next]);
        } else {
            self.command_history_index = None;
            self.command_text = std::mem::take(&mut self.command_history_draft);
        }
        self.command_cursor = self.command_text.chars().count();
    }

    fn stop_command_history_browse(&mut self) {
        self.command_history_index = None;
        self.command_history_draft.clear();
    }

    fn command_complete(&mut self) {
        let prefix = self.command_text.clone();
        let matches = self.registry.completions(&prefix);
        if matches.len() == 1 {
            self.stop_command_history_browse();
            self.command_text.clone_from(&matches[0]);
            self.command_text.push(' ');
            self.command_cursor = self.command_text.chars().count();
        } else if !matches.is_empty() {
            let summary = matches.join("  ");
            self.snapshot
                .push_message(format!("matches: {summary}"), false);
        }
    }

    fn handle_composition_key(&mut self, key: KeyEvent) {
        if self.focus == Focus::Source {
            let before = self.source.lines().join("\n");
            if matches!(
                (key.code, key.modifiers),
                (KeyCode::Tab, KeyModifiers::NONE)
            ) {
                self.source.insert_char('\t');
            } else {
                let input: Input = key.into();
                // tui-textarea returns false if it ignored the input.
                let _ = self.source.input(input);
            }
            let after = self.source.lines().join("\n");
            if before != after {
                self.update_foreign_edit_projection(&after);
                self.note_source_edit();
            }
            return;
        }
        if self.focus == Focus::Ast {
            if self.structure_view.pane() == crate::structure_view::StructurePane::Realization {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k')
                        if !self.realization_editor.candidates().is_empty() =>
                    {
                        self.realization_editor.select_previous();
                        return;
                    }
                    KeyCode::Down | KeyCode::Char('j')
                        if !self.realization_editor.candidates().is_empty() =>
                    {
                        self.realization_editor.select_next();
                        return;
                    }
                    KeyCode::Enter => {
                        if let Some(audition) = self.realization_editor.request_audition() {
                            self.snapshot.push_message(
                                format!(
                                    "audition candidate #{} ({})",
                                    audition.rank, audition.result_id
                                ),
                                false,
                            );
                        }
                        return;
                    }
                    _ => {}
                }
            }
            match key.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    self.structure_view.previous_pane();
                    self.ast_scroll = 0;
                    return;
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    self.structure_view.next_pane();
                    self.ast_scroll = 0;
                    return;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    self.ast_scroll_by(-1);
                    return;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.ast_scroll_by(1);
                    return;
                }
                KeyCode::PageUp => {
                    self.ast_scroll_by(-8);
                    return;
                }
                KeyCode::PageDown => {
                    self.ast_scroll_by(8);
                    return;
                }
                _ => {}
            }
        }
        if let KeyCode::Char(']') = key.code {
            self.composition.bar_forward();
            return;
        }
        if let KeyCode::Char('[') = key.code {
            self.composition.bar_back();
        }
    }

    /// Move the AST inspector viewport by a signed row delta.
    pub fn ast_scroll_by(&mut self, delta: i32) {
        self.ast_scroll = scroll_offset_by(self.ast_scroll, delta);
    }

    /// Move the generic popup viewport by a signed row delta.
    pub fn popup_scroll_by(&mut self, delta: i32) {
        self.popup_scroll = scroll_offset_by(self.popup_scroll, delta);
    }

    fn handle_improv_key(&mut self, key: KeyEvent) {
        if self.focus != Focus::Grid
            && self.focus != Focus::Handler
            && self.focus != Focus::TransformChain
            && self.focus != Focus::Mixer
        {
            return;
        }
        let track_count = self
            .snapshot
            .session
            .as_ref()
            .map_or(0, |s| s.track_count());
        let scene_count = self
            .snapshot
            .session
            .as_ref()
            .map_or(0, |s| s.scene_count());
        match (key.code, key.modifiers) {
            // Space / Backspace are handled globally in `handle_key`
            // before delegation, so the improv-mode handler no
            // longer needs its own bindings.
            (KeyCode::Enter, KeyModifiers::SHIFT) => {
                let scene = self.improv.cursor_scene(scene_count);
                self.push_command(Command::LaunchScene { scene });
                self.mark_pending_scene(scene);
            }
            (KeyCode::Enter, KeyModifiers::CONTROL) => {
                let track = self.improv.cursor_track(track_count);
                self.push_command(Command::StopTrack { track });
                if let Some(state) = self.snapshot.track_states.get_mut(track) {
                    state.playing = None;
                    state.pending = None;
                }
            }
            (KeyCode::Enter, _) => {
                let track = self.improv.cursor_track(track_count);
                let scene = self.improv.cursor_scene(scene_count);
                self.push_command(Command::LaunchClip { track, scene });
                if let Some(state) = self.snapshot.track_states.get_mut(track) {
                    state.pending = Some(scene);
                }
            }
            (KeyCode::Up, _) => self.improv.cursor_up(),
            (KeyCode::Down, _) => self.improv.cursor_down(track_count),
            (KeyCode::Left, _) => self.improv.cursor_left(),
            (KeyCode::Right, _) => self.improv.cursor_right(scene_count),
            (KeyCode::Char('m'), KeyModifiers::NONE) => {
                let track = self.improv.cursor_track(track_count);
                if let Some(state) = self.snapshot.track_states.get_mut(track) {
                    state.mute = !state.mute;
                }
                let cmd = Command::ToggleMute { track };
                self.snapshot.push_message(command_label(&cmd), false);
                self.push_command(cmd);
            }
            (KeyCode::Char('s'), KeyModifiers::NONE) => {
                let track = self.improv.cursor_track(track_count);
                if let Some(state) = self.snapshot.track_states.get_mut(track) {
                    state.solo = !state.solo;
                }
                let cmd = Command::ToggleSolo { track };
                self.snapshot.push_message(command_label(&cmd), false);
                self.push_command(cmd);
            }
            (KeyCode::Char('r'), KeyModifiers::NONE) => {
                let track = self.improv.cursor_track(track_count);
                if let Some(state) = self.snapshot.track_states.get_mut(track) {
                    state.armed = !state.armed;
                }
                let cmd = Command::ToggleArm { track };
                self.snapshot.push_message(command_label(&cmd), false);
                self.push_command(cmd);
            }
            (KeyCode::Char('['), m) => self.nudge_bpm(-bpm_delta(m)),
            (KeyCode::Char(']'), m) => self.nudge_bpm(bpm_delta(m)),
            (KeyCode::Char('+'), _) => self.nudge_volume(1.0),
            (KeyCode::Char('-'), _) => self.nudge_volume(-1.0),
            (KeyCode::Char(','), _) => self.nudge_pan(-0.05),
            (KeyCode::Char('.'), _) => self.nudge_pan(0.05),
            (KeyCode::Char(c @ '1'..='9'), _) => {
                let scene = (c as u8 - b'1') as usize;
                if scene < scene_count {
                    self.push_command(Command::LaunchScene { scene });
                    self.mark_pending_scene(scene);
                }
            }
            (KeyCode::Char('q'), KeyModifiers::NONE) => {
                self.improv.cycle_quantize();
                let cmd = Command::SetLaunchQuantize(self.improv.quantize);
                self.snapshot.push_message(command_label(&cmd), false);
                self.push_command(cmd);
            }
            _ => {}
        }
    }

    fn mark_pending_scene(&mut self, scene: usize) {
        for state in &mut self.snapshot.track_states {
            state.pending = Some(scene);
        }
    }

    fn nudge_bpm(&mut self, delta: f64) {
        let next = (self.snapshot.effective_bpm() + delta).max(1.0);
        self.snapshot.request_bpm(next);
        self.push_command(Command::SetBpm(next));
    }

    fn nudge_volume(&mut self, delta: f32) {
        let track = self.improv.cursor_track(
            self.snapshot
                .session
                .as_ref()
                .map_or(0, |s| s.track_count()),
        );
        let Some(state) = self.snapshot.track_states.get_mut(track) else {
            return;
        };
        state.volume_db += delta;
        let db = state.volume_db;
        self.push_command(Command::SetVolume { track, db });
    }

    fn nudge_pan(&mut self, delta: f32) {
        let track = self.improv.cursor_track(
            self.snapshot
                .session
                .as_ref()
                .map_or(0, |s| s.track_count()),
        );
        let Some(state) = self.snapshot.track_states.get_mut(track) else {
            return;
        };
        state.pan = (state.pan + delta).clamp(-1.0, 1.0);
        let pan = state.pan;
        self.push_command(Command::SetPan { track, pan });
    }

    fn cycle_focus_forward(&mut self) {
        self.focus = match (self.snapshot.mode, self.focus) {
            (Mode::Composition, Focus::Source) => Focus::Ast,
            (Mode::Composition, Focus::Ast) => Focus::Timeline,
            (Mode::Composition, Focus::Timeline) => Focus::Source,
            (Mode::Improv, Focus::Grid) => Focus::Handler,
            (Mode::Improv, Focus::Handler) => Focus::TransformChain,
            (Mode::Improv, Focus::TransformChain) => Focus::Mixer,
            (Mode::Improv, Focus::Mixer) => Focus::Grid,
            (mode, _) => default_focus(mode),
        };
    }

    fn cycle_focus_back(&mut self) {
        self.focus = match (self.snapshot.mode, self.focus) {
            (Mode::Composition, Focus::Source) => Focus::Timeline,
            (Mode::Composition, Focus::Ast) => Focus::Source,
            (Mode::Composition, Focus::Timeline) => Focus::Ast,
            (Mode::Improv, Focus::Grid) => Focus::Mixer,
            (Mode::Improv, Focus::Handler) => Focus::Grid,
            (Mode::Improv, Focus::TransformChain) => Focus::Handler,
            (Mode::Improv, Focus::Mixer) => Focus::TransformChain,
            (mode, _) => default_focus(mode),
        };
    }

    /// Convenience accessor for the panel-focus indicator used in the
    /// title bar.
    #[must_use]
    pub fn focus_label(&self) -> &'static str {
        match self.focus {
            Focus::Source => "source",
            Focus::Ast => "ast",
            Focus::Timeline => "timeline",
            Focus::Grid => "grid",
            Focus::Handler => "handler",
            Focus::TransformChain => "transform",
            Focus::Mixer => "mixer",
            Focus::CommandBar => "command",
        }
    }

    /// String used as the session / status name when no path is bound.
    #[must_use]
    pub fn label_for_status(&self) -> String {
        self.path
            .as_ref()
            .map_or_else(|| "scratch".to_owned(), |p| p.display().to_string())
    }

    /// Snapshot the plugin-parameter list for `track_idx`, locking the
    /// runtime's audio-thread world briefly to read the live values.
    /// Returns `None` when no runtime is attached or the track has no
    /// plugin instrument; returns an empty vec when the plugin exposes
    /// no parameter introspection extension.
    #[must_use]
    pub fn plugin_params(
        &self,
        track_idx: usize,
    ) -> Option<Vec<neume_rt::plugin_host::PluginParam>> {
        self.runtime.as_ref()?.plugin_params(track_idx)
    }

    /// Display name + vendor of the plugin instrument on `track_idx`,
    /// if any.
    #[must_use]
    pub fn plugin_info(&self, track_idx: usize) -> Option<(String, String)> {
        self.runtime.as_ref()?.plugin_info(track_idx)
    }

    /// Resolved MIDI -> plugin-parameter mapping for the plugin on
    /// `track_idx`. Returns `None` when no runtime is attached, the
    /// track has no plugin, or the plugin does not implement
    /// VST3 `IMidiMapping` (CLAP plugins included).
    #[must_use]
    pub fn plugin_midi_mapping_summary(
        &self,
        track_idx: usize,
    ) -> Option<neume_rt::plugin_host::MidiMappingSummary> {
        self.runtime
            .as_ref()?
            .plugin_midi_mapping_summary(track_idx)
    }

    /// Toggle the plugin parameter pane.
    pub fn toggle_plugin_pane(&mut self) {
        self.show_plugin_pane = !self.show_plugin_pane;
        self.plugin_pane_cursor = 0;
    }

    /// Toggle the waveform scope overlay (F12 / M-S-w).
    pub fn toggle_scope(&mut self) {
        self.show_scope = !self.show_scope;
    }

    /// Toggle the MIDI monitor overlay (F11).
    pub fn toggle_midi_monitor(&mut self) {
        self.show_midi_monitor = !self.show_midi_monitor;
    }

    /// Install lock-free monitor taps on the running [`LiveRuntime`]
    /// and wire the consumer halves into [`Self::scope`] and
    /// [`Self::midi_monitor`]. Called from [`Self::start_runtime`].
    /// No-op when no runtime is attached.
    pub fn install_monitors(&mut self) {
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        let track_count = self.snapshot.session.as_ref().map_or(0, |s| s.tracks.len());
        let (taps, readers) = monitor_pair(track_count);
        runtime.install_monitor_taps(taps);
        let MonitorReaders {
            master_audio,
            midi_events,
            track_audio: _,
        } = readers;
        self.scope.set_master_consumer(master_audio);
        self.scope.set_sample_rate(runtime.sample_rate());
        self.scope.switch_source(ScopeSource::Master);
        self.midi_monitor.set_consumer(midi_events);
        self.midi_monitor.set_meter(
            self.snapshot.transport.ppq,
            self.snapshot.transport.beats_per_bar,
        );
    }

    /// Drain the per-tick monitor consumers into the widget state.
    /// Called from the run loop on every tick.
    pub fn pump_monitors(&mut self) {
        self.scope.drain();
        self.midi_monitor.drain();
        self.midi_monitor.set_meter(
            self.snapshot.transport.ppq,
            self.snapshot.transport.beats_per_bar,
        );
    }

    /// Switch the scope source to a per-track tap (resolved by name).
    /// Enrols a per-track ring on the runtime if one is not already
    /// open for `track_idx`. Returns an error string when the track
    /// can't be found or no runtime is attached.
    pub fn scope_to_track(&mut self, name: &str) -> Result<(), String> {
        if name.eq_ignore_ascii_case("master") {
            self.scope.switch_source(ScopeSource::Master);
            self.scope.clear_track_consumer();
            return Ok(());
        }
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| "no runtime attached; start playback first".to_owned())?;
        let session = self
            .snapshot
            .session
            .as_ref()
            .ok_or_else(|| "no session loaded".to_owned())?;
        let (idx, _) = session
            .tracks
            .iter()
            .enumerate()
            .find(|(_, t)| t.name == name)
            .ok_or_else(|| format!("track `{name}` not found"))?;
        let cons = runtime
            .enroll_track_monitor(idx, neume_live::DEFAULT_AUDIO_RING_SAMPLES)
            .ok_or_else(|| "monitor taps not installed; toggle F12 or F11 first".to_owned())?;
        self.scope.set_track_consumer(cons);
        self.scope.switch_source(ScopeSource::Track {
            index: idx,
            name: name.to_owned(),
        });
        Ok(())
    }

    /// Toggle the instrument picker overlay. Triggers a background
    /// discovery scan the first time it opens.
    pub fn toggle_instrument_picker(&mut self) {
        if self.instrument_picker.open {
            self.instrument_picker.close();
        } else {
            // Seed the picker from the canonical `App::plugin_cache`
            // before opening so it never spawns its own background
            // scan (the App-level scan is the only one allowed).
            if self.plugin_cache_loaded && self.instrument_picker.cache.is_none() {
                self.instrument_picker.set_cache(self.plugin_cache.clone());
            } else {
                self.ensure_plugin_cache();
            }
            self.instrument_picker.open();
        }
    }

    /// Drain a completed plugin-discovery scan; called every UI tick.
    pub fn pump_instrument_picker(&mut self) {
        self.instrument_picker.pump();
    }

    /// Dispatch a key while the instrument picker owns input. Splits
    /// into a "filter input" sub-mode (after `/`) and a "tree
    /// navigation" mode.
    fn handle_instrument_picker_key(&mut self, key: KeyEvent) {
        if self.instrument_picker.filter_focused {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.instrument_picker.filter_focused = false;
                }
                KeyCode::Backspace => {
                    self.instrument_picker.filter.pop();
                    self.reset_picker_cursor();
                }
                KeyCode::Char(c) => {
                    self.instrument_picker.filter.push(c);
                    self.reset_picker_cursor();
                }
                _ => {}
            }
            return;
        }
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => self.instrument_picker.close(),
            (KeyCode::Char('/'), _) => {
                self.instrument_picker.filter_focused = true;
            }
            (KeyCode::Up, _) => self.picker_move(-1),
            (KeyCode::Down, _) => self.picker_move(1),
            (KeyCode::Right, _) => self.picker_expand(true),
            (KeyCode::Left, _) => self.picker_expand(false),
            (KeyCode::Tab, _) => self.picker_toggle_expand(),
            (KeyCode::Enter, _) => self.picker_insert(),
            _ => {}
        }
    }

    fn reset_picker_cursor(&mut self) {
        let first_path = self.picker_visible_rows().first().map(|r| r.path.clone());
        self.instrument_picker.cursor = first_path.unwrap_or_default();
    }

    /// Collect the currently visible rows under the active filter.
    fn picker_visible_rows(&self) -> Vec<crate::widgets::instrument_picker::VisibleRow<'_>> {
        let Some(cache) = self.instrument_picker.cache.as_ref() else {
            return Vec::new();
        };
        let tree = build_tree(cache);
        let filtered = filter_tree(&tree, &self.instrument_picker.filter);
        let auto_expand = !self.instrument_picker.filter.is_empty();
        // We need owned `Node`s with `'static` lifetime independence from
        // `tree`; `flatten` borrows from `filtered`, so clone the rows
        // out by value.
        flatten(&filtered, &self.instrument_picker.expanded, auto_expand)
            .into_iter()
            .collect()
    }

    fn picker_move(&mut self, delta: i32) {
        let paths: Vec<NodePath> = self
            .picker_visible_rows()
            .into_iter()
            .map(|r| r.path)
            .collect();
        if paths.is_empty() {
            return;
        }
        let cur = paths
            .iter()
            .position(|p| *p == self.instrument_picker.cursor)
            .unwrap_or(0);
        let last = i32::try_from(paths.len() - 1).unwrap_or(0);
        let next = i32::try_from(cur)
            .unwrap_or(0)
            .saturating_add(delta)
            .clamp(0, last);
        let idx = usize::try_from(next).unwrap_or(0);
        self.instrument_picker.cursor.clone_from(&paths[idx]);
    }

    fn picker_expand(&mut self, expand: bool) {
        let path = self.instrument_picker.cursor.clone();
        if path.is_empty() {
            return;
        }
        // Don't expand leaves.
        let rows = self.picker_visible_rows();
        let Some(row) = rows.iter().find(|r| r.path == path) else {
            return;
        };
        if row.node.is_leaf() {
            if !expand {
                // Collapsing on a leaf: move the cursor up to the parent.
                let mut parent = path.clone();
                parent.pop();
                if !parent.is_empty() {
                    self.instrument_picker.cursor = parent;
                }
            }
            return;
        }
        if expand {
            self.instrument_picker.expanded.insert(path);
        } else {
            self.instrument_picker.expanded.remove(&path);
        }
    }

    fn picker_toggle_expand(&mut self) {
        let path = self.instrument_picker.cursor.clone();
        if path.is_empty() {
            return;
        }
        if self.instrument_picker.expanded.contains(&path) {
            self.instrument_picker.expanded.remove(&path);
        } else {
            self.instrument_picker.expanded.insert(path);
        }
    }

    fn picker_insert(&mut self) {
        let rows = self.picker_visible_rows();
        let Some(row) = rows
            .iter()
            .find(|r| r.path == self.instrument_picker.cursor)
        else {
            return;
        };
        let descriptor = match &row.node {
            Node::Leaf(d) => (*d).clone(),
            Node::Group { .. } => {
                // Enter on a group toggles expansion.
                drop(rows);
                self.picker_toggle_expand();
                return;
            }
        };
        let source = self.current_source();
        let existing = existing_bus_names(&source);
        let name = derive_unique_bus_name(&descriptor.name, &existing);
        let statement = format_bus_statement(&name, &descriptor);
        self.insert_bus_line(&statement);
        self.instrument_picker.close();
        self.note_source_edit();
        if let Err(err) = self.reparse() {
            self.snapshot.push_message(err.to_string(), true);
        }
    }

    /// Insert `statement` as its own line above the cursor row in the
    /// source buffer, leaving the cursor on the new bus line.
    fn insert_bus_line(&mut self, statement: &str) {
        // Move to the beginning of the current row.
        self.source.move_cursor(tui_textarea::CursorMove::Head);
        // Insert text + newline; cursor ends up after the inserted text
        // on the new line, then the newline pushes the rest down.
        let _ = self.source.insert_str(statement);
        self.source.insert_newline();
        // Cursor is now on the line below the inserted statement; step
        // back so it lands on the bus we just added.
        self.source.move_cursor(tui_textarea::CursorMove::Up);
        self.source.move_cursor(tui_textarea::CursorMove::Head);
    }

    /// Move the plugin pane cursor down one row, clamping to the
    /// number of parameters on the focused track.
    pub fn plugin_pane_cursor_down(&mut self) {
        let track = self.focused_plugin_track();
        let len = self.plugin_params(track).map_or(0, |p| p.len());
        if len == 0 {
            self.plugin_pane_cursor = 0;
            return;
        }
        self.plugin_pane_cursor = (self.plugin_pane_cursor + 1).min(len - 1);
    }

    /// Move the plugin pane cursor up one row.
    pub fn plugin_pane_cursor_up(&mut self) {
        self.plugin_pane_cursor = self.plugin_pane_cursor.saturating_sub(1);
    }

    /// Toggle the native plugin GUI on the focused plugin track.
    /// Used by the `M-g` keybind; the `:gui toggle TRACK` command
    /// targets arbitrary tracks.
    pub fn toggle_focused_plugin_gui(&mut self) {
        let track = self.focused_plugin_track();
        let currently_open = self
            .runtime
            .as_ref()
            .is_some_and(|rt| rt.plugin_gui_is_open(track));
        let cmd = if currently_open {
            Command::ClosePluginGui { track }
        } else {
            Command::OpenPluginGui { track }
        };
        let verb = if currently_open { "closing" } else { "opening" };
        self.push_command(cmd);
        self.snapshot
            .push_message(format!("gui: {verb} plugin GUI on track {track}"), false);
    }

    /// Index of the track whose plugin params drive the pane: the
    /// improv-mode cursor row clamped to the session's track count.
    #[must_use]
    pub fn focused_plugin_track(&self) -> usize {
        let track_count = self
            .snapshot
            .session
            .as_ref()
            .map_or(0, |s| s.track_count());
        self.improv.cursor_track(track_count)
    }

    /// Open the preset picker for the bus the source cursor is
    /// currently inside. No-op (with a status hint) when the cursor
    /// is not inside a bus declaration, or when the bus is not a VST3
    /// bus.
    pub fn open_preset_picker(&mut self) {
        let lines: Vec<String> = self.source.lines().to_vec();
        let cursor_row = self.source.cursor().0;
        let Some((bus_name, bus_row)) = bus_at_cursor(&lines, cursor_row) else {
            self.snapshot
                .push_message("no bus at cursor".to_owned(), true);
            return;
        };
        // Find the matching BusDecl in the parsed AST so we can read
        // the typed `BusTarget`.
        let target = self.loaded.as_ref().and_then(|l| {
            l.program.statements.iter().find_map(|s| match s {
                Stmt::BusDecl {
                    name,
                    body: BusBody::Target(t),
                    ..
                } if *name == bus_name => Some(t.clone()),
                _ => None,
            })
        });
        let Some(target) = target else {
            self.snapshot
                .push_message(format!("bus `{bus_name}` has no VST3 target"), true);
            return;
        };
        if !matches!(target.kind, PortKind::Vst3) {
            self.snapshot.push_message(
                format!("bus `{bus_name}` is not a VST3 bus; preset picker is VST3-only"),
                true,
            );
            return;
        }
        // Populate the shared plugin discovery cache (used to map a
        // display name selector to a TUID).
        self.ensure_plugin_cache();
        let Some(class_id) =
            resolve_vst3_class_id(&target.value, target.plugin.as_deref(), &self.plugin_cache)
        else {
            self.snapshot.push_message(
                format!(
                    "could not resolve plugin class id for bus `{bus_name}` (path `{}`)",
                    target.value
                ),
                true,
            );
            return;
        };
        // Plugin label for the picker title: prefer the display name
        // from the descriptor cache; fall back to the selector or
        // class id.
        let plugin_label = self
            .plugin_cache
            .iter()
            .find(|d| {
                d.path == Path::new(target.value.as_str())
                    && target.plugin.as_deref().is_none_or(|sel| {
                        d.name.eq_ignore_ascii_case(sel) || d.class_id == class_id
                    })
            })
            .map(|d| d.name.clone())
            .or_else(|| target.plugin.clone());
        // Populate the preset cache once per session; rebuild only on
        // explicit user action (re-opening the picker after this is
        // fine, the same cached list is reused).
        if self.preset_discovery_cache.is_none() {
            self.preset_discovery_cache = Some(enumerate_presets_for(&class_id));
        }
        let presets = self
            .preset_discovery_cache
            .as_ref()
            .map(|all| {
                all.iter()
                    .filter(|p| normalise_hex(&p.class_id_hex) == normalise_hex(&class_id))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.preset_picker = Some(PresetPicker::new(
            bus_name,
            bus_row,
            plugin_label,
            class_id,
            presets,
        ));
    }

    /// Close the preset picker without applying.
    pub fn close_preset_picker(&mut self) {
        self.preset_picker = None;
    }

    /// Apply the currently selected preset: rewrite the bus
    /// declaration line, push the new text back into the source
    /// buffer, and trigger a reparse so the snapshot reflects the
    /// change.
    pub fn apply_preset_picker(&mut self) {
        let Some(picker) = self.preset_picker.take() else {
            return;
        };
        let Some(preset) = picker.selected_preset() else {
            self.snapshot
                .push_message("no preset selected".to_owned(), true);
            self.preset_picker = Some(picker);
            return;
        };
        let preset_path = preset.path.to_string_lossy().into_owned();
        let cursor = self.source.cursor();
        let lines: Vec<String> = self.source.lines().to_vec();
        let rewritten = rewrite_bus_preset(&lines, picker.bus_row, &preset_path);
        self.source = TextArea::from(rewritten);
        // Best-effort: restore cursor row + column.
        let target_row = cursor.0;
        let target_col = cursor.1;
        let total_rows = self.source.lines().len();
        let clamped_row = target_row.min(total_rows.saturating_sub(1));
        let row_len = self
            .source
            .lines()
            .get(clamped_row)
            .map_or(0, |l| l.chars().count());
        let clamped_col = target_col.min(row_len);
        // tui-textarea places the cursor by moving it from (0,0); we
        // just rebuild and step over with explicit moves to avoid an
        // extra dependency on its private APIs.
        for _ in 0..clamped_row {
            self.source.move_cursor(tui_textarea::CursorMove::Down);
        }
        for _ in 0..clamped_col {
            self.source.move_cursor(tui_textarea::CursorMove::Forward);
        }
        self.note_source_edit();
        self.snapshot.push_message(
            format!(
                "inserted preset `{preset_path}` on bus `{}`",
                picker.bus_name
            ),
            false,
        );
        if let Err(err) = self.reparse() {
            self.snapshot.push_message(err.to_string(), true);
        }
    }

    /// Enqueue a command non-blockingly.
    pub fn push_command(&mut self, cmd: Command) {
        if let Err(err) = try_send(&self.commands, cmd) {
            self.snapshot.push_message(err.to_string(), true);
        }
    }

    /// Render one frame.
    pub fn render(&mut self, terminal: &mut Terminal<impl Backend>) -> Result<(), AppError> {
        let mode = self.snapshot.mode;
        terminal
            .draw(|f| {
                crate::modes::draw(f, self, mode);
            })
            .map_err(|error| AppError::Terminal(error.to_string()))?;
        Ok(())
    }

    /// Perform one tick of periodic run-loop work: forward queued UI
    /// commands to the runtime, pull the latest transport / meter
    /// snapshot, pick up finished `:rec` takes, advance background
    /// plugin discovery and the instrument picker, drain the waveform
    /// scope and MIDI-monitor rings, and check for on-disk project
    /// drift at most once per second. Without the scope / monitor
    /// drain the F12 waveform and the M-S-m MIDI monitor render frozen
    /// frames; without the command pump nothing calls `runtime.play()`
    /// when Space / F5 enqueues a `Command::Play`.
    pub fn run_tick(&mut self) {
        self.pump_source_automation_at(Instant::now());
        self.poll_runtime_audio_fault();
        self.pump_runtime_commands();
        self.poll_compile_hooks();
        self.poll_session_load();
        self.refresh_runtime_snapshot();
        self.collect_finished_recordings();
        self.pump_plugin_discovery();
        self.pump_instrument_picker();
        self.pump_monitors();
        if self.last_drift_check.elapsed() >= Duration::from_secs(1) {
            self.refresh_project_drift();
            self.last_drift_check = Instant::now();
        }
    }

    fn poll_runtime_audio_fault(&mut self) {
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        let now = Instant::now();
        if !runtime.audio_stream_failed()
            && now.duration_since(self.last_audio_fault_poll) < AUDIO_FAULT_POLL_INTERVAL
        {
            return;
        }
        self.last_audio_fault_poll = now;
        let (probe, incident) = {
            let runtime = self.runtime.as_mut().expect("runtime checked above");
            let probe = runtime.poll_audio_fault();
            let incident = runtime.audio_fault_incident().cloned();
            (probe, incident)
        };
        let probe_key = probe.as_ref().map(audio_recovery_probe_label);
        if probe_key != self.last_audio_recovery_probe {
            self.last_audio_recovery_probe.clone_from(&probe_key);
            self.last_audio_recovery_status = None;
            self.last_audio_recovery_attempt = None;
            if let (Some(probe_key), Some(incident)) = (probe_key.as_ref(), incident) {
                self.push_audio_recovery_message_once(
                    format!("probe:{probe_key}"),
                    format!(
                        "audio fault: kind={:?}; transport stopped; notes silenced; probe={probe_key}",
                        incident.kind,
                    )
                    .to_lowercase(),
                    true,
                );
            }
        }
        if should_attempt_audio_recovery(probe.as_ref(), self.last_audio_recovery_attempt, now) {
            self.last_audio_recovery_attempt = Some(now);
            let profile = match self.load_audio_profile() {
                Ok(profile) => profile,
                Err(error) => {
                    self.push_audio_recovery_message_once(
                        format!("profile-error:{error}"),
                        format!("audio recovery failed: {error}"),
                        true,
                    );
                    return;
                }
            };
            let result = self
                .runtime
                .as_mut()
                .expect("runtime retained during recovery")
                .recover_audio_exact(&profile, &self.audio_overrides);
            match result {
                Ok(report) => {
                    self.snapshot.push_message(
                        format!(
                            "audio recovered: gap={:.3}ms; config=exact; transport_and_session_revision={}; stale_commands_before_report={}; stale_input_events_before_report={}",
                            report.gap_ns as f64 / 1_000_000.0,
                            if report.transport_and_session_revision_preserved {
                                "preserved"
                            } else {
                                "changed"
                            },
                            report.stale_commands_discarded_before_report,
                            report.stale_input_events_discarded_before_report,
                        ),
                        false,
                    );
                    self.last_audio_recovery_probe = None;
                    self.last_audio_recovery_status = None;
                    self.last_audio_recovery_attempt = None;
                }
                Err(error) => self.push_audio_recovery_message_once(
                    format!("exact-error:{error}"),
                    format!("audio exact recovery failed: {error}"),
                    true,
                ),
            }
        }
    }

    fn push_audio_recovery_message_once(&mut self, key: String, message: String, error: bool) {
        if should_publish_audio_recovery_status(self.last_audio_recovery_status.as_deref(), &key) {
            self.snapshot.push_message(message, error);
            self.last_audio_recovery_status = Some(key);
        }
    }

    /// Drive the run-loop until `should_quit` is set.
    pub fn run<B: Backend>(
        &mut self,
        terminal: &mut Terminal<B>,
        input_rx: &Receiver<InputEvent>,
    ) -> Result<(), AppError> {
        let ticker = tick(Duration::from_millis(33));
        let started = Instant::now();
        let mut last_render = Instant::now();
        self.render(terminal)?;
        while !self.should_quit {
            let render_now;
            select! {
                recv(input_rx) -> msg => {
                    if let Ok(ev) = msg {
                        self.handle_event(&ev);
                        render_now = true;
                    } else {
                        self.should_quit = true;
                        render_now = false;
                    }
                }
                recv(ticker) -> _ => {
                    self.run_tick();
                    render_now = !self.reduced_motion
                        || last_render.elapsed() >= REDUCED_MOTION_FRAME_INTERVAL;
                }
            }
            if render_now {
                self.render(terminal)?;
                last_render = Instant::now();
            }
            if started.elapsed() > Duration::from_hours(24) {
                // Pathological run-time guard for tests.
                break;
            }
        }
        Ok(())
    }
}

fn audio_recovery_probe_label(probe: &neume_rt::AudioRecoveryProbe) -> String {
    match probe {
        neume_rt::AudioRecoveryProbe::ExactReopenReady => "exact_reopen_ready".to_owned(),
        neume_rt::AudioRecoveryProbe::DeviceAbsent {
            endpoints,
            available_replacements,
        } => {
            let missing = serde_json::to_string(endpoints)
                .expect("serializing missing audio endpoint identities cannot fail");
            format!(
                "device_absent(missing={missing},available_replacements={available_replacements})"
            )
        }
        neume_rt::AudioRecoveryProbe::ConfigurationChanged { diagnostic } => {
            format!("configuration_changed({diagnostic})")
        }
    }
}

fn should_publish_audio_recovery_status(last: Option<&str>, next: &str) -> bool {
    last != Some(next)
}

fn should_attempt_audio_recovery(
    probe: Option<&neume_rt::AudioRecoveryProbe>,
    last_attempt: Option<Instant>,
    now: Instant,
) -> bool {
    matches!(probe, Some(neume_rt::AudioRecoveryProbe::ExactReopenReady))
        && last_attempt
            .is_none_or(|attempt| now.duration_since(attempt) >= AUDIO_FAULT_POLL_INTERVAL)
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// Convert a UI [`Command`] into the runtime's command set and forward
/// it. Every UI command has an explicit mapping; `Quit` is handled
/// entirely on the UI thread (the run-loop's `should_quit` flag), so
/// it has nothing to send to the audio thread.
fn forward_command(runtime: &mut LiveRuntime, cmd: Command, snapshot: &mut Snapshot) {
    // Route through the runtime's undo-aware dispatcher whenever
    // possible. Untracked commands fall through to the typed helpers
    // below.
    let label = command_label(&cmd);
    match classify_command(&cmd) {
        CommandClass::Undoable(u) => {
            runtime.push_command_undoable(u, label);
            return;
        }
        CommandClass::Visibility(v) => {
            runtime.push_visibility(v, label);
            return;
        }
        CommandClass::Untracked => {}
    }
    match cmd {
        Command::Play => runtime.play(),
        Command::Stop => runtime.stop(),
        Command::Rewind => runtime.rewind(),
        Command::SeekToBar { bar } => {
            if let Err(error) = runtime.seek_to_bar(bar) {
                snapshot.push_message(format!("seek rejected: {error}"), true);
            }
        }
        Command::SetBpm(bpm) => runtime.set_bpm(bpm),
        Command::SetTempoMap(map) => runtime.set_tempo_map(map),
        Command::SetMeter(beats_per_bar, beat_unit) => {
            runtime.set_meter(beats_per_bar, beat_unit);
        }
        Command::SteerSolver { command } => {
            for edit in command.edits() {
                if let Err(error) = runtime.edit_anytime_solver(command.voice(), edit) {
                    snapshot.push_message(format!("solver steer failed: {error}"), true);
                }
            }
        }
        Command::RetractSolverConstraint {
            voice,
            constraint_id,
        } => {
            if let Err(error) = runtime.retract_anytime_constraint(&voice, constraint_id) {
                snapshot.push_message(format!("solver retract failed: {error}"), true);
            }
        }
        Command::LoadProgram { .. } => {
            unreachable!("program loads are staged by App before runtime dispatch")
        }
        Command::OpenPluginGui { track } => {
            runtime.open_plugin_gui(track);
        }
        Command::ClosePluginGui { track } => {
            runtime.close_plugin_gui(track);
        }
        Command::SetClickEnabled(enabled) => runtime.set_click_enabled(enabled),
        Command::SetClickVolume(db) => runtime.set_click_volume(db),
        Command::SetClickFrequency { regular, accent } => {
            runtime.set_click_frequency(regular, accent);
        }
        Command::SetClickAccentOn(beat) => runtime.set_click_accent_on(beat),
        Command::ArmCountIn(bars) => runtime.arm_count_in(bars),
        Command::MidiPanic => runtime.midi_panic(),
        Command::AddGroup { group } => runtime.add_group(group),
        Command::RemoveGroup { index } => runtime.remove_group(index),
        Command::SetGroupVolume { index, db } => runtime.set_group_volume(index, db),
        Command::SetGroupPan { index, pan } => runtime.set_group_pan(index, pan),
        Command::ToggleGroupMute { index } => runtime.toggle_group_mute(index),
        Command::ToggleGroupSolo { index } => runtime.toggle_group_solo(index),
        // The undoable and visibility commands are short-circuited by
        // the classifier above. The fallback keeps classification
        // exhaustive even when a command has no direct runtime action.
        _ => {}
    }
}

fn normalise_hex(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_hexdigit)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn default_focus(mode: Mode) -> Focus {
    match mode {
        Mode::Composition => Focus::Source,
        Mode::Improv => Focus::Grid,
    }
}

fn scroll_offset_by(offset: usize, delta: i32) -> usize {
    let magnitude = usize::try_from(delta.unsigned_abs()).unwrap_or(usize::MAX);
    if delta.is_negative() {
        offset.saturating_sub(magnitude)
    } else {
        offset.saturating_add(magnitude)
    }
}

fn char_to_byte_index(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(byte, _)| byte)
}

/// Build the per-track play-state vector for a session, seeding the
/// optimistic UI-side mixer mirror from each track's declared fader,
/// pan, mute, solo, and arm values.
fn track_states_from_session(session: &neume_live::Session) -> Vec<TrackPlayState> {
    session
        .tracks
        .iter()
        .map(track_state_from_session_track)
        .collect()
}

fn track_state_from_session_track(track: &neume_live::Track) -> TrackPlayState {
    TrackPlayState {
        playing: None,
        pending: None,
        volume_db: track.volume_db,
        pan: track.pan,
        mute: track.mute,
        solo: track.solo,
        armed: track.armed,
    }
}

fn remap_track_states(
    previous_session: Option<&neume_live::Session>,
    previous_states: &[TrackPlayState],
    candidate: &neume_live::Session,
) -> Vec<TrackPlayState> {
    let Some(previous_session) = previous_session else {
        return track_states_from_session(candidate);
    };
    candidate
        .tracks
        .iter()
        .map(|candidate_track| {
            let Some(previous_index) = previous_session
                .tracks
                .iter()
                .position(|track| track.name == candidate_track.name)
            else {
                return track_state_from_session_track(candidate_track);
            };
            let Some(previous) = previous_states.get(previous_index) else {
                return track_state_from_session_track(candidate_track);
            };
            let mut mapped = previous.clone();
            mapped.playing = remap_scene_index(previous.playing, previous_session, candidate);
            mapped.pending = remap_scene_index(previous.pending, previous_session, candidate);
            mapped
        })
        .collect()
}

fn remap_scene_index(
    previous_index: Option<usize>,
    previous_session: &neume_live::Session,
    candidate: &neume_live::Session,
) -> Option<usize> {
    let scene_name = &previous_session.scenes.get(previous_index?)?.name;
    candidate
        .scenes
        .iter()
        .position(|scene| &scene.name == scene_name)
}

fn session_load_status_label(status: neume_live::SessionLoadStatus) -> &'static str {
    match status {
        neume_live::SessionLoadStatus::Pending => "pending",
        neume_live::SessionLoadStatus::Committed => "committed",
        neume_live::SessionLoadStatus::Stale => "candidate became stale",
        neume_live::SessionLoadStatus::ScheduleGenerationExhausted => {
            "schedule generation exhausted"
        }
        neume_live::SessionLoadStatus::AdmissionChannelFull => "admission channel was full",
        neume_live::SessionLoadStatus::AdmissionStreamDead => "audio stream is unavailable",
        neume_live::SessionLoadStatus::Cancelled => "load was cancelled",
    }
}

/// Toggle the expanded / collapsed flag for a vendor or subcategory
/// row in the effect picker. Pure helper kept out of [`App`] so the
/// key handler stays at module scope (clippy bans items-after-stmts).
fn toggle_effect_row(
    state: &mut crate::widgets::effect_picker::EffectPickerState,
    row: &crate::widgets::effect_picker::Row,
) {
    use crate::widgets::effect_picker::Row;
    match row {
        Row::Vendor { name, .. } => {
            if state.collapsed_vendors.contains(name) {
                state.collapsed_vendors.remove(name);
            } else {
                state.collapsed_vendors.insert(name.clone());
            }
        }
        Row::Subcategory { vendor, name, .. } => {
            let key = (vendor.clone(), name.clone());
            if state.collapsed_subs.contains(&key) {
                state.collapsed_subs.remove(&key);
            } else {
                state.collapsed_subs.insert(key);
            }
        }
        Row::Plugin { .. } => {}
    }
}

fn bpm_delta(modifiers: KeyModifiers) -> f64 {
    if modifiers.contains(KeyModifiers::SHIFT) {
        1.0
    } else if modifiers.contains(KeyModifiers::CONTROL) {
        0.01
    } else {
        0.1
    }
}

/// Default `.neume-project` path for `source.neu`:
/// `source.neu.neume-project` in the same directory.
fn default_project_path(source: &Path) -> PathBuf {
    let mut out = source.to_path_buf();
    let name = source.file_name().and_then(|s| s.to_str()).unwrap_or("out");
    out.set_file_name(format!("{name}.neume-project"));
    out
}

/// Conventional hidden history directory next to a source file.
fn history_path_for_source(source: &Path) -> PathBuf {
    source
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(".neume-history")
}

/// Resolve a project file's `source_file` field to an absolute path:
/// honour absolute paths, otherwise look next to the project file.
fn resolve_project_source(project_path: &Path, source_file: &str) -> PathBuf {
    let candidate = PathBuf::from(source_file);
    if candidate.is_absolute() && candidate.exists() {
        return candidate;
    }
    if let Some(parent) = project_path.parent() {
        let beside = parent.join(&candidate);
        if beside.exists() {
            return beside;
        }
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{key, key_mod};
    use crossterm::event::KeyModifiers;

    fn scheduled_program(source: &str) -> (Arc<neume_dsl::Program>, Arc<neume_dsl::Schedule>) {
        let program = Arc::new(neume_dsl::parse(source).unwrap());
        let schedule = Arc::new(neume_dsl::schedule(program.as_ref()).unwrap());
        (program, schedule)
    }

    #[test]
    fn repeated_audio_recovery_status_keys_are_suppressed() {
        assert!(should_publish_audio_recovery_status(None, "exact-error:x"));
        assert!(!should_publish_audio_recovery_status(
            Some("exact-error:x"),
            "exact-error:x"
        ));
        assert!(should_publish_audio_recovery_status(
            Some("probe:device_absent"),
            "probe:configuration_changed"
        ));
    }

    #[test]
    fn absent_audio_recovery_probe_names_every_exact_endpoint_identity() {
        let probe = neume_rt::AudioRecoveryProbe::DeviceAbsent {
            endpoints: vec![
                neume_rt::MissingAudioEndpoint {
                    direction: neume_rt::AudioDirection::Output,
                    backend: "coreaudio".to_owned(),
                    backend_device_id: "uid:with:colons".to_owned(),
                },
                neume_rt::MissingAudioEndpoint {
                    direction: neume_rt::AudioDirection::Input,
                    backend: "jack".to_owned(),
                    backend_device_id: "capture 1".to_owned(),
                },
            ],
            available_replacements: 2,
        };

        assert_eq!(
            audio_recovery_probe_label(&probe),
            concat!(
                "device_absent(missing=",
                r#"[{"direction":"output","backend":"coreaudio","backend_device_id":"uid:with:colons"},{"direction":"input","backend":"jack","backend_device_id":"capture 1"}]"#,
                ",available_replacements=2)"
            )
        );
    }

    #[test]
    fn exact_audio_recovery_retries_are_bounded() {
        let now = Instant::now();
        let exact = neume_rt::AudioRecoveryProbe::ExactReopenReady;
        let absent = neume_rt::AudioRecoveryProbe::DeviceAbsent {
            endpoints: Vec::new(),
            available_replacements: 0,
        };
        assert!(should_attempt_audio_recovery(Some(&exact), None, now));
        assert!(!should_attempt_audio_recovery(Some(&exact), Some(now), now));
        assert!(!should_attempt_audio_recovery(Some(&absent), None, now));
        assert!(should_attempt_audio_recovery(
            Some(&exact),
            Some(now),
            now + AUDIO_FAULT_POLL_INTERVAL
        ));
    }

    #[test]
    fn application_edge_reloads_and_parses_selected_audio_profile() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("studio.toml");
        let profile = neume_rt::AudioProfile {
            schema_version: neume_rt::AUDIO_PROFILE_SCHEMA_VERSION,
            id: "studio".to_owned(),
            output: neume_rt::AudioStreamRequest {
                device: neume_rt::AudioDeviceIdentity {
                    backend: "test".to_owned(),
                    backend_device_id: "persistent-main".to_owned(),
                },
                sample_rate_hz: 48_000,
                buffer_frames: 256,
                sample_format: neume_rt::AudioSampleFormat::F32,
                channels: 2,
                roles: Vec::new(),
            },
            input: None,
            clock: None,
            fallback: neume_rt::AudioFallbackPolicy {
                device: neume_rt::AudioDeviceFallback::Reject,
                sample_rate: neume_rt::SampleRateFallback::Reject,
                buffer_size: neume_rt::BufferSizeFallback::Reject,
                sample_format: neume_rt::SampleFormatFallback::Reject,
                channels: neume_rt::ChannelFallback::Reject,
                input: neume_rt::AudioInputFallback::Reject,
            },
        };
        std::fs::write(&path, profile.to_canonical_toml().unwrap()).unwrap();
        let mut app = App::new();
        app.set_audio_profile_path(&path);
        assert_eq!(app.load_audio_profile().unwrap(), profile);

        std::fs::write(&path, "not a profile").unwrap();
        assert!(app.load_audio_profile().is_err());
    }

    #[test]
    fn reparse_plan_changes_only_the_edited_voice() {
        let (old_program, old_schedule) =
            scheduled_program("voice a on default = \"60\"\nvoice b on default = \"62\"\n");
        let (new_program, new_schedule) =
            scheduled_program("voice a on default = \"60\"\nvoice b on default = \"64\"\n");
        let old_session = session_from_program(old_program.as_ref(), "same").unwrap();
        let new_session = session_from_program(new_program.as_ref(), "same").unwrap();

        let plan = plan_reparse_runtime_update(
            Some(&old_schedule),
            Some(&new_schedule),
            Some(&old_session),
            &new_session,
            &new_program,
            "same",
            neume_live::SwapPolicy::Boundary(new_session.launch_quantize),
        );
        let Some(ReparseRuntimeUpdate::Delta { delta, policy }) = plan else {
            panic!("body-only edit should take sparse delta path");
        };
        assert_eq!(delta.changed_voices().collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(
            policy,
            neume_live::SwapPolicy::Boundary(new_session.launch_quantize)
        );
    }

    #[test]
    fn reparse_plan_uses_full_reload_for_structural_edit() {
        let (old_program, old_schedule) = scheduled_program("voice a on default = \"60\"\n");
        let (new_program, new_schedule) =
            scheduled_program("voice a on default = \"60\"\nvoice b on default = \"62\"\n");
        let old_session = session_from_program(old_program.as_ref(), "same").unwrap();
        let new_session = session_from_program(new_program.as_ref(), "same").unwrap();

        assert!(matches!(
            plan_reparse_runtime_update(
                Some(&old_schedule),
                Some(&new_schedule),
                Some(&old_session),
                &new_session,
                &new_program,
                "same",
                neume_live::SwapPolicy::Boundary(new_session.launch_quantize),
            ),
            Some(ReparseRuntimeUpdate::Full { .. })
        ));
    }

    fn named_session(name: &str, tracks: &[&str], scenes: &[&str]) -> neume_live::Session {
        let mut session = neume_live::Session::new(name);
        for scene in scenes {
            session.add_scene(scene);
        }
        for track in tracks {
            session.add_track(neume_live::Track::midi(track, scenes.len()));
        }
        session
    }

    fn install_pending_for_test(
        app: &mut App,
        status: neume_live::SessionLoadStatus,
        candidate: neume_live::Session,
        loaded: Option<LoadedProgram>,
    ) -> Arc<neume_live::Session> {
        let staged = app.stage_session_ui(candidate, loaded, "committed candidate", None, None);
        let candidate = Arc::clone(&staged.session);
        app.pending_session_load = Some(PendingSessionLoad {
            receipt: SessionLoadReceiptHandle::Fixed(status),
            staged,
        });
        candidate
    }

    fn lifecycle_messages(app: &App) -> Vec<&str> {
        app.snapshot
            .messages
            .iter()
            .filter_map(|message| {
                (!message.error && message.text.starts_with("@on_"))
                    .then_some(message.text.as_str())
            })
            .collect()
    }

    const HOOK_SOURCE: &str = "\
@on_compile
    let notice = perform report('compiled')

@on_load
    let notice = perform report('loaded')

@on_export
    let notice = perform report('exported')

@on_save
    let notice = perform report('saved')

voice bass on synth = \"60\"
";

    #[test]
    fn explicit_load_and_successful_reparse_have_different_hooks() {
        let mut app = App::new();
        app.load_buffer("scratch", HOOK_SOURCE).unwrap();
        assert_eq!(
            lifecycle_messages(&app),
            ["@on_compile: compiled", "@on_load: loaded"]
        );

        let start = Instant::now();
        replace_editor_source_at(
            &mut app,
            &HOOK_SOURCE.replace("report('compiled')", "require(false, 'blocked edit')"),
            start,
        );
        assert!(app.reparse().is_err());
        assert_eq!(lifecycle_messages(&app).len(), 2);
        assert_eq!(app.loaded.as_ref().unwrap().source, HOOK_SOURCE);

        replace_editor_source_at(&mut app, &HOOK_SOURCE.replace("\"60\"", "\"62\""), start);
        app.reparse().unwrap();
        assert_eq!(
            lifecycle_messages(&app),
            [
                "@on_compile: compiled",
                "@on_load: loaded",
                "@on_compile: compiled"
            ]
        );
    }

    #[test]
    fn full_load_reports_only_after_a_committed_receipt() {
        let mut app = App::new();
        let candidate = load_source("next.neu", HOOK_SOURCE).unwrap();
        let session = session_from_program(&candidate.program, "next").unwrap();
        for outcome in [
            neume_live::SessionLoadStatus::Stale,
            neume_live::SessionLoadStatus::Committed,
        ] {
            let hooks = App::stage_loaded_hooks(&candidate, &[HookPhase::Compile, HookPhase::Load])
                .unwrap();
            install_pending_for_test(
                &mut app,
                neume_live::SessionLoadStatus::Pending,
                session.clone(),
                Some(candidate.clone()),
            );
            let pending = app.pending_session_load.as_mut().unwrap();
            pending.staged.hooks = hooks;
            app.poll_session_load();
            assert!(lifecycle_messages(&app).is_empty());
            app.resolve_session_load(outcome);
            app.poll_session_load();
        }
        assert_eq!(
            lifecycle_messages(&app),
            ["@on_compile: compiled", "@on_load: loaded"]
        );
    }

    #[test]
    fn rejected_save_and_export_hooks_leave_previous_files() {
        let mut app = App::new();
        let directory = tempfile::tempdir().unwrap();
        let composition = directory.path().join("song.neu");
        let midi = directory.path().join("out.mid");
        std::fs::write(&composition, b"previous composition").unwrap();
        std::fs::write(&midi, b"previous export").unwrap();
        let source = HOOK_SOURCE
            .replace("report('exported')", "require(false, 'blocked export')")
            .replace("report('saved')", "require(false, 'blocked save')");
        app.load_buffer("scratch", &source).unwrap();
        assert!(app.save(Some(&composition)).is_err());
        app.run_command_line(&format!("export midi {}", midi.display()));
        assert!(
            app.snapshot
                .messages
                .iter()
                .any(|message| message.error && message.text.contains("blocked export"))
        );
        assert_eq!(std::fs::read(composition).unwrap(), b"previous composition");
        assert_eq!(std::fs::read(midi).unwrap(), b"previous export");
        assert_eq!(
            lifecycle_messages(&app),
            ["@on_compile: compiled", "@on_load: loaded"]
        );
    }

    #[test]
    fn pending_receipt_gates_ui_publication_and_commit_clears_undo_projection() {
        let mut app = App::new();
        let previous_loaded = load_source("previous.neu", "voice bass on keys = \"48\"").unwrap();
        let previous_program = Arc::clone(&previous_loaded.program);
        app.loaded = Some(previous_loaded.clone());
        app.snapshot.loaded = Some(previous_loaded.clone());
        app.snapshot.program = Some(Arc::clone(&previous_loaded.program));
        app.snapshot.schedule = previous_loaded.schedule;
        let previous = Arc::new(named_session("previous", &["bass"], &["a"]));
        app.snapshot.session = Some(Arc::clone(&previous));
        app.snapshot.track_states = track_states_from_session(&previous);
        app.undo_list = Some(crate::widgets::undo_list::UndoListState::new(Vec::new()));
        let candidate_loaded = load_source("candidate.neu", "voice lead on keys = \"72\"").unwrap();
        let candidate_program = Arc::clone(&candidate_loaded.program);
        let candidate = install_pending_for_test(
            &mut app,
            neume_live::SessionLoadStatus::Pending,
            named_session("candidate", &["lead"], &["b"]),
            Some(candidate_loaded),
        );

        app.poll_session_load();
        assert!(Arc::ptr_eq(
            app.snapshot.session.as_ref().expect("previous session"),
            &previous
        ));
        assert!(Arc::ptr_eq(
            app.snapshot.program.as_ref().expect("previous program"),
            &previous_program
        ));
        assert!(app.undo_list.is_some());

        app.pending_session_load
            .as_mut()
            .expect("pending candidate")
            .receipt = SessionLoadReceiptHandle::Fixed(neume_live::SessionLoadStatus::Committed);
        app.poll_session_load();

        assert!(Arc::ptr_eq(
            app.snapshot.session.as_ref().expect("candidate session"),
            &candidate
        ));
        assert!(Arc::ptr_eq(
            app.snapshot.program.as_ref().expect("candidate program"),
            &candidate_program
        ));
        assert!(app.pending_session_load.is_none());
        assert!(app.undo_list.is_none());
    }

    #[test]
    fn terminal_reload_failures_retain_last_known_good_ui() {
        let failures = [
            neume_live::SessionLoadStatus::Stale,
            neume_live::SessionLoadStatus::ScheduleGenerationExhausted,
            neume_live::SessionLoadStatus::AdmissionChannelFull,
            neume_live::SessionLoadStatus::AdmissionStreamDead,
            neume_live::SessionLoadStatus::Cancelled,
        ];
        for failure in failures {
            let mut app = App::new();
            let previous = Arc::new(named_session("previous", &["bass"], &["a"]));
            app.snapshot.session = Some(Arc::clone(&previous));
            app.snapshot.track_states = track_states_from_session(&previous);
            install_pending_for_test(
                &mut app,
                failure,
                named_session("candidate", &["lead"], &["b"]),
                None,
            );

            app.poll_session_load();

            assert!(Arc::ptr_eq(
                app.snapshot.session.as_ref().expect("previous session"),
                &previous
            ));
            assert!(app.pending_session_load.is_none());
            assert!(
                app.snapshot
                    .last_message()
                    .is_some_and(|message| message.error)
            );
        }
    }

    #[test]
    fn project_load_never_attaches_to_an_unrelated_pending_session() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("project-source.neu");
        std::fs::write(&source_path, "voice lead on keys = \"72\"\n").unwrap();
        let session = named_session("project", &["lead"], &["a"]);
        let plugins = neume_live::LivePlugins::empty_for(session.tracks.len());
        let mut project = neume_live::Project::from_session(
            &session,
            &plugins,
            source_path.to_str().unwrap(),
            "source-sha",
        );
        let project_path = directory.path().join("piece.neume-project");
        project.save(&project_path).unwrap();

        let mut app = App::new();
        install_pending_for_test(
            &mut app,
            neume_live::SessionLoadStatus::Pending,
            named_session("unrelated", &["bass"], &["b"]),
            None,
        );

        let error = app.load_project(&project_path).unwrap_err().to_string();

        assert!(error.contains("another full session load is pending"));
        assert!(
            app.pending_session_load
                .as_ref()
                .is_some_and(|pending| pending.staged.follow_up.is_none())
        );
    }

    #[test]
    fn track_ui_state_follows_stable_names_across_equal_length_reorder() {
        let previous = named_session("previous", &["bass", "lead"], &["a", "b"]);
        let candidate = named_session("candidate", &["lead", "bass"], &["b", "a"]);
        let states = vec![
            TrackPlayState {
                playing: Some(0),
                pending: Some(1),
                volume_db: -9.0,
                pan: -0.75,
                mute: true,
                solo: false,
                armed: true,
            },
            TrackPlayState {
                playing: Some(1),
                pending: Some(0),
                volume_db: -3.0,
                pan: 0.5,
                mute: false,
                solo: true,
                armed: false,
            },
        ];

        let mapped = remap_track_states(Some(&previous), &states, &candidate);

        assert!((mapped[0].volume_db + 3.0).abs() < f32::EPSILON);
        assert!((mapped[0].pan - 0.5).abs() < f32::EPSILON);
        assert!(mapped[0].solo);
        assert_eq!(mapped[0].playing, Some(0));
        assert_eq!(mapped[0].pending, Some(1));
        assert!((mapped[1].volume_db + 9.0).abs() < f32::EPSILON);
        assert!((mapped[1].pan + 0.75).abs() < f32::EPSILON);
        assert!(mapped[1].mute);
        assert!(mapped[1].armed);
        assert_eq!(mapped[1].playing, Some(1));
        assert_eq!(mapped[1].pending, Some(0));
    }

    fn replace_editor_source_at(app: &mut App, source: &str, now: Instant) {
        app.source = TextArea::from(source.lines().map(str::to_owned).collect::<Vec<_>>());
        app.note_source_edit_at(now);
    }

    #[test]
    fn explicit_swap_policy_reaches_the_existing_sparse_plan() {
        let (old_program, old_schedule) = scheduled_program("voice a on default = \"60\"\n");
        let (new_program, new_schedule) = scheduled_program("voice a on default = \"62\"\n");
        let old_session = session_from_program(old_program.as_ref(), "same").unwrap();
        let new_session = session_from_program(new_program.as_ref(), "same").unwrap();
        let requested = neume_live::SwapPolicy::Crossfade { over: 480 };

        let Some(ReparseRuntimeUpdate::Delta { policy, .. }) = plan_reparse_runtime_update(
            Some(&old_schedule),
            Some(&new_schedule),
            Some(&old_session),
            &new_session,
            &new_program,
            "same",
            requested,
        ) else {
            panic!("body-only edit should take sparse delta path");
        };

        assert_eq!(policy, requested);
    }

    #[test]
    fn rapid_buffer_edits_coalesce_before_the_existing_reparse_pipeline() {
        const ORIGINAL: &str = "voice a on default = \"60\"";
        const SUPERSEDED: &str = "voice a on default = \"62\"";
        const NEWEST: &str = "voice a on default = \"64\"";
        let mut app = App::new();
        app.load_buffer("scratch", ORIGINAL).unwrap();
        app.auto_reparse_delay = Some(Duration::from_millis(100));
        let start = Instant::now();

        replace_editor_source_at(&mut app, SUPERSEDED, start);
        let superseded_generation = app.source_generation();
        replace_editor_source_at(&mut app, NEWEST, start + Duration::from_millis(10));
        let newest_generation = app.source_generation();

        assert!(newest_generation > superseded_generation);
        assert_eq!(
            app.pending_source_reparse.map(|pending| pending.generation),
            Some(newest_generation)
        );
        app.pump_source_automation_at(start + Duration::from_millis(105));
        assert_eq!(app.loaded.as_ref().unwrap().source, ORIGINAL);

        app.pump_source_automation_at(start + Duration::from_millis(111));
        assert_eq!(app.loaded.as_ref().unwrap().source, NEWEST);
        assert_eq!(app.last_reparse_generation, Some(newest_generation));
        assert!(app.pending_source_reparse.is_none());
    }

    #[test]
    fn editor_key_and_paste_events_replace_the_pending_generation() {
        let mut app = App::new();
        app.auto_reparse_delay = Some(Duration::from_millis(100));

        app.handle_event(&key(KeyCode::Char('a')));
        let key_generation = app.source_generation();
        app.handle_event(&InputEvent::Paste("bc".to_owned()));

        assert_eq!(app.current_source(), "abc");
        assert!(app.source_generation() > key_generation);
        assert_eq!(
            app.pending_source_reparse.map(|pending| pending.generation),
            Some(app.source_generation())
        );
    }

    #[test]
    fn invalid_debounced_buffer_keeps_last_known_good_and_reports_diagnostic() {
        const ORIGINAL: &str = "voice a on default = \"60\"";
        const INVALID: &str = "voice a on default = \"60\" |>";
        let mut app = App::new();
        app.load_buffer("scratch", ORIGINAL).unwrap();
        let last_known_good = Arc::clone(&app.loaded.as_ref().unwrap().program);
        let compiled = app.document().compiled_revision().unwrap();
        app.auto_reparse_delay = Some(Duration::from_millis(20));
        let start = Instant::now();

        replace_editor_source_at(&mut app, INVALID, start);
        app.pump_source_automation_at(start + Duration::from_millis(21));

        assert!(Arc::ptr_eq(
            &last_known_good,
            &app.loaded.as_ref().unwrap().program
        ));
        assert!(app.document().diagnostic().is_some());
        assert_eq!(app.document().source(), INVALID);
        assert_eq!(app.document().compiled_revision(), Some(compiled));
        assert_ne!(app.document().revision(), compiled.document());
        let evidence = app
            .last_live_revision_timing
            .as_ref()
            .and_then(neume_live::LiveRevisionTiming::snapshot)
            .expect("automatic parse rejection is classified");
        assert_eq!(
            evidence.classification,
            neume_live::LiveRevisionClassification::RejectedLastKnownGood
        );
        assert!(evidence.boundary_committed.is_none());
    }

    #[test]
    fn watched_file_updates_coalesce_before_reparse() {
        const ORIGINAL: &str = "voice a on default = \"60\"";
        const SUPERSEDED: &str = "voice a on default = \"62\"";
        const NEWEST: &str = "voice a on default = \"64\"";
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("watched.neu");
        std::fs::write(&path, ORIGINAL).unwrap();
        let mut app = App::new();
        app.open(&path).unwrap();
        let start = Instant::now();
        app.set_source_watch_enabled_at(true, start).unwrap();

        std::fs::write(&path, SUPERSEDED).unwrap();
        app.pump_source_automation_at(start + SOURCE_WATCH_POLL_INTERVAL);
        let superseded_generation = app.source_generation();
        app.pump_source_automation_at(start + SOURCE_WATCH_POLL_INTERVAL * 2);
        std::fs::write(&path, NEWEST).unwrap();
        app.pump_source_automation_at(start + Duration::from_millis(250));
        let newest_generation = app.source_generation();

        assert!(newest_generation > superseded_generation);
        assert_eq!(app.current_source(), NEWEST);
        assert_eq!(
            app.pending_source_reparse.map(|pending| pending.generation),
            Some(newest_generation)
        );
        app.pump_source_automation_at(start + Duration::from_millis(399));
        assert_eq!(app.loaded.as_ref().unwrap().source, ORIGINAL);
        app.pump_source_automation_at(start + Duration::from_millis(401));
        assert_eq!(app.loaded.as_ref().unwrap().source, NEWEST);
        assert_eq!(app.last_reparse_generation, Some(newest_generation));
    }

    #[test]
    fn watched_file_conflict_retains_editor_and_sounding_revision() {
        const ORIGINAL: &str = "voice a on default = \"60\"";
        const LOCAL: &str = "voice a on default = \"62\"";
        const LOCAL_AFTER_CONFLICT: &str = "voice a on default = \"63\"";
        const EXTERNAL: &str = "voice a on default = \"64\"";
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("conflict.neu");
        std::fs::write(&path, ORIGINAL).unwrap();
        let mut app = App::new();
        app.open(&path).unwrap();
        let last_known_good = Arc::clone(&app.loaded.as_ref().unwrap().program);
        let start = Instant::now();
        app.set_source_watch_enabled_at(true, start).unwrap();
        app.auto_reparse_delay = Some(Duration::from_millis(150));
        replace_editor_source_at(&mut app, LOCAL, start + Duration::from_millis(1));
        assert!(app.pending_source_reparse.is_some());

        std::fs::write(&path, EXTERNAL).unwrap();
        app.pump_source_automation_at(start + SOURCE_WATCH_POLL_INTERVAL);

        assert_eq!(app.current_source(), LOCAL);
        assert!(Arc::ptr_eq(
            &last_known_good,
            &app.loaded.as_ref().unwrap().program
        ));
        assert_eq!(app.source_watch_conflict(), Some(path.as_path()));
        assert!(app.pending_source_reparse.is_none());
        replace_editor_source_at(
            &mut app,
            LOCAL_AFTER_CONFLICT,
            start + Duration::from_millis(101),
        );
        assert!(app.pending_source_reparse.is_none());
        let message = app.snapshot.last_message().unwrap();
        assert!(message.error);
        assert!(message.text.contains("external change conflict"));
    }

    #[test]
    fn invalid_watched_source_keeps_last_known_good_and_reports_diagnostic() {
        const ORIGINAL: &str = "voice a on default = \"60\"";
        const INVALID: &str = "voice a on default = \"60\" |>";
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("invalid.neu");
        std::fs::write(&path, ORIGINAL).unwrap();
        let mut app = App::new();
        app.open(&path).unwrap();
        let last_known_good = Arc::clone(&app.loaded.as_ref().unwrap().program);
        let start = Instant::now();
        app.set_source_watch_enabled_at(true, start).unwrap();

        std::fs::write(&path, INVALID).unwrap();
        app.pump_source_automation_at(start + SOURCE_WATCH_POLL_INTERVAL);
        app.pump_source_automation_at(
            start + SOURCE_WATCH_POLL_INTERVAL + DEFAULT_SOURCE_REPARSE_DEBOUNCE,
        );

        assert_eq!(app.current_source(), INVALID);
        assert!(Arc::ptr_eq(
            &last_known_good,
            &app.loaded.as_ref().unwrap().program
        ));
        assert!(app.document().diagnostic().is_some());
        assert!(
            app.snapshot
                .messages
                .iter()
                .any(|message| message.error && message.text.contains("automatic reparse"))
        );
    }

    #[test]
    fn manual_parse_alt_r_and_save_cancel_pending_automatic_reparse() {
        const ORIGINAL: &str = "voice a on default = \"60\"";
        const PARSED: &str = "voice a on default = \"62\"";
        const ALT_REPARSED: &str = "voice a on default = \"64\"";
        const SAVED: &str = "voice a on default = \"65\"";
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("manual.neu");
        let mut app = App::new();
        app.load_buffer("scratch", ORIGINAL).unwrap();
        app.auto_reparse_delay = Some(Duration::from_secs(30));
        let start = Instant::now();

        replace_editor_source_at(&mut app, PARSED, start);
        assert!(app.pending_source_reparse.is_some());
        app.run_command_line("parse");
        assert_eq!(app.loaded.as_ref().unwrap().source, PARSED);
        assert!(app.pending_source_reparse.is_none());

        replace_editor_source_at(&mut app, ALT_REPARSED, start + Duration::from_millis(1));
        assert!(app.pending_source_reparse.is_some());
        app.handle_event(&key_mod(KeyCode::Char('r'), KeyModifiers::ALT));
        assert_eq!(app.loaded.as_ref().unwrap().source, ALT_REPARSED);
        assert!(app.pending_source_reparse.is_none());

        replace_editor_source_at(&mut app, SAVED, start + Duration::from_millis(2));
        assert!(app.pending_source_reparse.is_some());
        app.save(Some(&path)).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SAVED);
        assert_eq!(app.loaded.as_ref().unwrap().source, SAVED);
        assert!(app.pending_source_reparse.is_none());
    }

    #[test]
    fn normal_command_workflow_exposes_all_sparse_swap_policies() {
        let mut app = App::new();

        app.run_command_line("swap-policy cut");
        assert_eq!(app.live_swap_policy, Some(neume_live::SwapPolicy::Cut));
        app.run_command_line("swap-policy boundary 1/16");
        assert_eq!(
            app.live_swap_policy,
            Some(neume_live::SwapPolicy::Boundary(
                neume_live::LaunchQuantize::Sixteenth
            ))
        );
        app.run_command_line("swap-policy crossfade 480ticks");
        assert_eq!(
            app.live_swap_policy,
            Some(neume_live::SwapPolicy::Crossfade { over: 480 })
        );
        app.run_command_line("swap-policy session");
        assert_eq!(app.live_swap_policy, None);
        assert_eq!(
            app.live_swap_policy_description(),
            "boundary session (default)"
        );
    }

    #[test]
    fn normal_command_workflow_configures_source_automation() {
        const ORIGINAL: &str = "voice a on default = \"60\"";
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("commands.neu");
        std::fs::write(&path, ORIGINAL).unwrap();
        let mut app = App::new();
        app.open(&path).unwrap();

        assert_eq!(app.auto_reparse_delay, None);
        assert!(!app.watch_source_file);
        app.run_command_line("autoreparse on 25");
        assert_eq!(app.auto_reparse_delay, Some(Duration::from_millis(25)));
        app.run_command_line("watch on");
        assert!(app.watch_source_file);
        app.run_command_line("watch off");
        assert!(!app.watch_source_file);
        app.run_command_line("autoreparse off");
        assert_eq!(app.auto_reparse_delay, None);
    }

    #[test]
    fn reparse_rejects_parse_failure_without_boundary_commit() {
        let mut app = App::new();
        app.load_buffer("scratch", "voice a on default = \"60\"\n")
            .unwrap();
        let last_known_good = Arc::clone(&app.loaded.as_ref().unwrap().program);
        app.install_source_buffer(None, "voice a on default = \"60\" |>\n")
            .unwrap();

        assert!(app.reparse().is_err());
        assert!(Arc::ptr_eq(
            &last_known_good,
            &app.loaded.as_ref().unwrap().program
        ));
        let evidence = app
            .last_live_revision_timing
            .as_ref()
            .and_then(neume_live::LiveRevisionTiming::snapshot)
            .expect("parse rejection is classified");
        assert_eq!(
            evidence.classification,
            neume_live::LiveRevisionClassification::RejectedLastKnownGood
        );
        assert!(evidence.parse_complete.is_some());
        assert!(evidence.schedule_complete.is_none());
        assert!(evidence.boundary_committed.is_none());
        let expected_revision = format!("source-generation-{:016x}", app.source_generation());
        assert_eq!(
            app.last_live_revision_id.as_ref().map(|id| id.0.as_str()),
            Some(expected_revision.as_str())
        );
    }

    #[test]
    fn reparse_generation_uses_one_recorded_identity_on_every_runtime_path() {
        let source = include_str!("app.rs");
        let body = source
            .split_once("fn reparse_generation(")
            .and_then(|(_, tail)| tail.split_once("    /// Reload from disk"))
            .map(|(body, _)| body)
            .expect("reparse generation body exists");
        for required in [
            "source-generation-{generation:016x}",
            "record_revision_accepted",
            "sha256_hex(source.as_bytes())",
            "record_revision_rejected",
            "apply_delta_recorded",
            "Some(revision_id)",
        ] {
            assert!(
                body.contains(required),
                "missing recorded reparse path `{required}`"
            );
        }
        assert!(!body.contains("apply_delta_with_timing"));
    }

    #[test]
    fn reparse_rejects_schedule_failure_without_boundary_commit() {
        let mut app = App::new();
        app.load_buffer("scratch", "voice a on default = \"60\"\n")
            .unwrap();
        app.install_source_buffer(None, "voice a on default = a |> humanize\n")
            .unwrap();

        app.reparse().expect("schedule diagnostics are retained");
        let evidence = app
            .last_live_revision_timing
            .as_ref()
            .and_then(neume_live::LiveRevisionTiming::snapshot)
            .expect("schedule rejection is classified");
        assert_eq!(
            evidence.classification,
            neume_live::LiveRevisionClassification::RejectedLastKnownGood
        );
        assert!(evidence.parse_complete.is_some());
        assert!(evidence.schedule_complete.is_some());
        assert!(evidence.boundary_committed.is_none());
    }

    #[test]
    fn foreign_editor_retains_local_projection_state_between_keystrokes() {
        let source = "p \"kick\" $ s \"bd sd bd sd\"\np \"hat\" $ s \"hh ~ hh ~\"";
        let edited = source.replacen("sd", "clap", 1);
        let mut app = App::new();
        app.active_language_view = crate::language_view::LanguageView::Tidal;
        app.install_source_buffer(None, source).unwrap();

        app.update_foreign_edit_projection(&edited);

        let state = app
            .foreign_edit_state
            .as_ref()
            .expect("foreign editor retains grammar state");
        assert_eq!(state.source(), edited);
        assert_eq!(state.stats().local_projection_updates, 1);
        assert_eq!(state.stats().full_projection_rebuilds, 0);
        assert_eq!(
            app.voice_spans,
            neume_foreign::views::voice_spans::extract_voice_spans_for_language(
                crate::language_view::LanguageView::Tidal,
                &edited,
            )
        );
    }

    #[test]
    fn open_command_bar_changes_focus() {
        let mut app = App::new();
        app.handle_event(&key(KeyCode::Char(':')));
        assert!(app.command_bar_open());
        app.handle_event(&key(KeyCode::Esc));
        assert!(!app.command_bar_open());
    }

    #[test]
    fn space_toggles_play_from_improv_mode() {
        let mut app = App::new();
        app.handle_event(&key(KeyCode::F(2)));
        assert_eq!(app.snapshot.mode, Mode::Improv);
        assert!(!app.snapshot.effective_playing());
        app.handle_event(&key(KeyCode::Char(' ')));
        assert!(
            app.snapshot.effective_playing(),
            "Space did not start playback"
        );
        app.handle_event(&key(KeyCode::Char(' ')));
        assert!(
            !app.snapshot.effective_playing(),
            "Space did not stop playback"
        );
    }

    #[test]
    fn space_toggles_play_in_composition_mode_when_not_on_source() {
        let mut app = App::new();
        // BackTab leaves Source so Space is not treated as text input.
        app.handle_event(&key(KeyCode::BackTab));
        assert_ne!(app.focus, Focus::Source);
        app.handle_event(&key(KeyCode::Char(' ')));
        assert!(
            app.snapshot.effective_playing(),
            "Space should toggle play even from composition mode when focus is not on the source editor"
        );
    }

    #[test]
    fn f5_toggles_play_from_source_focus_in_composition_mode() {
        let mut app = App::new();
        // Default state: composition mode, Source focus.
        assert_eq!(app.snapshot.mode, Mode::Composition);
        assert_eq!(app.focus, Focus::Source);
        app.handle_event(&key(KeyCode::F(5)));
        assert!(
            app.snapshot.effective_playing(),
            "F5 should start playback from composition mode with Source focus"
        );
        app.handle_event(&key(KeyCode::F(5)));
        assert!(
            !app.snapshot.effective_playing(),
            "F5 should stop playback on the second press"
        );
    }

    #[test]
    fn ctrl_space_toggles_play_even_on_source_editor() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let mut app = App::new();
        assert_eq!(app.focus, Focus::Source);
        let ev = InputEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL));
        app.handle_event(&ev);
        assert!(
            app.snapshot.effective_playing(),
            "Ctrl-Space should start playback from the source editor"
        );
    }

    #[test]
    fn space_auto_launches_scene_zero_on_session_view() {
        let mut app = App::new();
        // Load a session-view (looping) file with one scene.
        app.load_buffer(
            "scratch",
            "voice kick on drums = \"60\"\nloop 'jam' voices [kick]\n",
        )
        .unwrap();
        app.handle_event(&key(KeyCode::F(2)));
        assert_eq!(app.snapshot.mode, Mode::Improv);
        let pending_before: Vec<_> = app
            .snapshot
            .track_states
            .iter()
            .map(|s| s.pending)
            .collect();
        app.handle_event(&key(KeyCode::Char(' ')));
        assert!(app.snapshot.effective_playing());
        // Auto-launch should mark scene 0 as pending.
        let pending_after: Vec<_> = app
            .snapshot
            .track_states
            .iter()
            .map(|s| s.pending)
            .collect();
        assert!(
            pending_after.contains(&Some(0)),
            "expected an auto-launch of scene 0; pending was {pending_before:?} -> {pending_after:?}"
        );
    }

    #[test]
    fn space_in_source_editor_inserts_a_space() {
        let mut app = App::new();
        // Default focus is Source.
        assert_eq!(app.focus, Focus::Source);
        app.handle_event(&key(KeyCode::Char(' ')));
        assert!(
            !app.snapshot.effective_playing(),
            "Space on the source editor must not start the transport"
        );
    }

    #[test]
    fn f2_toggles_mode() {
        let mut app = App::new();
        assert_eq!(app.snapshot.mode, Mode::Composition);
        app.handle_event(&key(KeyCode::F(2)));
        assert_eq!(app.snapshot.mode, Mode::Improv);
        app.handle_event(&key(KeyCode::F(2)));
        assert_eq!(app.snapshot.mode, Mode::Composition);
    }

    #[test]
    fn ast_focus_navigation_updates_scroll_offset() {
        let mut app = App::new();
        app.focus = Focus::Ast;

        app.handle_event(&key(KeyCode::Char('j')));
        app.handle_event(&key(KeyCode::Down));
        assert_eq!(app.ast_scroll, 2);

        app.handle_event(&key(KeyCode::PageDown));
        assert_eq!(app.ast_scroll, 10);
        app.handle_event(&key(KeyCode::PageUp));
        app.handle_event(&key(KeyCode::Char('k')));
        assert_eq!(app.ast_scroll, 1);
    }

    #[test]
    fn popup_captures_scroll_navigation_and_resets_on_dismissal() {
        let mut app = App::new();
        app.snapshot.popup = Some("popup".to_owned());

        app.handle_event(&key(KeyCode::Char('j')));
        app.handle_event(&key(KeyCode::Down));
        assert_eq!(app.popup_scroll, 2);

        app.handle_event(&key(KeyCode::Esc));
        assert!(app.snapshot.popup.is_none());
        assert_eq!(app.popup_scroll, 0);
    }

    #[test]
    fn popup_captures_unhandled_workspace_and_global_keys() {
        let mut app = App::new();
        app.snapshot.popup = Some("popup".to_owned());
        let source_before = app.current_source();
        let focus_before = app.focus;

        app.handle_event(&key(KeyCode::Char('x')));
        app.handle_event(&key(KeyCode::Tab));
        app.handle_event(&key(KeyCode::F(1)));
        app.handle_event(&key(KeyCode::F(4)));

        assert_eq!(app.current_source(), source_before);
        assert_eq!(app.focus, focus_before);
        assert!(!app.show_help);
        assert!(!app.instrument_picker.open);
        assert!(app.snapshot.popup.is_some());
    }

    #[test]
    fn popup_precedes_overlays_rendered_beneath_it() {
        let mut app = App::new();
        app.snapshot.popup = Some("popup".to_owned());
        app.popup_scroll = 3;
        app.show_help = true;
        app.help_scroll = 4;
        app.show_language_view = true;
        let language_selection = app.language_view_menu.selected;
        app.instrument_picker.open = true;
        app.preset_picker = Some(PresetPicker::new(
            "bus".to_owned(),
            0,
            None,
            String::new(),
            Vec::new(),
        ));
        let focus_before = app.focus;
        let source_before = app.current_source();

        app.handle_event(&key(KeyCode::Up));
        app.handle_event(&key(KeyCode::Char('x')));
        app.handle_event(&key(KeyCode::Tab));

        assert_eq!(app.popup_scroll, 2);
        assert_eq!(app.help_scroll, 4);
        assert_eq!(app.language_view_menu.selected, language_selection);
        assert!(app.instrument_picker.open);
        assert!(app.preset_picker.is_some());
        assert_eq!(app.focus, focus_before);
        assert_eq!(app.current_source(), source_before);
    }

    #[test]
    fn undo_and_effect_modals_precede_popup_when_rendered_above_it() {
        let mut app = App::new();
        app.snapshot.popup = Some("popup".to_owned());
        app.effect_picker.open = true;

        app.handle_event(&key(KeyCode::Esc));
        assert!(!app.effect_picker.open);
        assert!(app.snapshot.popup.is_some());

        app.undo_list = Some(crate::widgets::undo_list::UndoListState::new(Vec::new()));
        app.handle_event(&key(KeyCode::Esc));
        assert!(app.undo_list.is_none());
        assert!(app.snapshot.popup.is_some());
    }

    #[test]
    fn load_buffer_populates_snapshot() {
        let mut app = App::new();
        app.load_buffer("scratch", "voice kick on drums = \"bd ~ bd ~\"\n")
            .unwrap();
        assert!(app.snapshot.program.is_some());
        assert!(app.snapshot.schedule.is_some());
        assert!(app.snapshot.session.is_some());
    }

    #[test]
    fn reparse_refreshes_a_higher_order_midi_mapping_and_keeps_the_last_valid_edit() {
        let source = include_str!("../../../examples/small/effects/override_delay.neu");
        let mut app = App::new();
        app.load_buffer("override_delay.neu", source).unwrap();
        let schedule = app.snapshot.schedule.clone().unwrap();
        assert_eq!(schedule.midi_cc_maps["feedback_cc"][40], 48);

        let edited = source.replace("audition(8, 95)", "audition(4, 95)");
        app.install_source_buffer(None, &edited).unwrap();
        app.reparse().unwrap();
        let prepared = app.snapshot.schedule.clone().unwrap();
        let session = app.snapshot.session.clone().unwrap();
        assert_eq!(prepared.voices, schedule.voices);
        assert_eq!(prepared.midi_cc_maps["feedback_cc"][40], 44);
        assert_eq!(session.routes[0].cc_map.as_deref().unwrap()[40], 44);

        let invalid = edited.replace("using shifted", "using missing");
        app.install_source_buffer(None, &invalid).unwrap();
        app.reparse().unwrap();
        assert!(Arc::ptr_eq(
            &prepared,
            app.snapshot.schedule.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            &session,
            app.snapshot.session.as_ref().unwrap()
        ));
        assert!(
            app.document
                .diagnostic()
                .unwrap()
                .message
                .contains("missing")
        );
    }

    #[test]
    fn a_missing_foreign_attachment_keeps_the_last_valid_midi_route_after_an_edit() {
        let source = include_str!("../../../examples/small/effects/foreign_delay.neu");
        let mut app = App::new();
        app.load_buffer("foreign_delay.neu", source).unwrap();
        let session = app.snapshot.session.clone().unwrap();
        assert_eq!(session.routes[0].cc_map.as_deref().unwrap()[40], 30);
        let invalid = source.replace("'range.v1'", "'missing.v1'");
        app.install_source_buffer(None, &invalid).unwrap();
        app.reparse().unwrap();
        assert!(Arc::ptr_eq(
            &session,
            app.snapshot.session.as_ref().unwrap()
        ));
        assert!(
            app.document
                .diagnostic()
                .unwrap()
                .message
                .contains("missing.v1")
        );
    }

    #[test]
    fn a_failed_law_keeps_both_destinations_of_the_last_valid_midi_patch() {
        let source = include_str!("../../../examples/small/effects/law_checked_delay.neu");
        let mut app = App::new();
        app.load_buffer("delay_depth.neu", source).unwrap();
        let session = app.snapshot.session.clone().unwrap();
        assert_eq!(session.routes.len(), 2);
        let invalid = source.replace(
            "never_decreases(cc: Integer) = true",
            "never_decreases(cc: Integer) = false",
        );
        app.install_source_buffer(None, &invalid).unwrap();
        app.reparse().unwrap();
        assert!(Arc::ptr_eq(
            &session,
            app.snapshot.session.as_ref().unwrap()
        ));
        let message = &app.document.diagnostic().unwrap().message;
        assert!(message.contains("calibration.monotone"), "{message}");
        assert!(message.contains("for (0)"), "{message}");
    }

    #[test]
    fn invalid_performance_macro_edit_keeps_the_last_valid_assembly() {
        let source = include_str!("../../../examples/small/performance/call_and_weave.neu");
        let mut app = App::new();
        app.load_buffer("call_and_weave.neu", source).unwrap();
        let session = app.snapshot.session.clone().unwrap();
        assert_eq!(session.performance_routes[0].outputs.len(), 4);
        app.run_command_line("macros");
        assert!(app.snapshot.last_message().unwrap().text.contains("weave"));
        let invalid = source.replace("cc 22 -> :reply", "cc 21 -> :reply");
        app.install_source_buffer(None, &invalid).unwrap();
        app.reparse().unwrap();
        assert!(Arc::ptr_eq(
            &session,
            app.snapshot.session.as_ref().unwrap()
        ));
        assert!(
            app.document
                .diagnostic()
                .unwrap()
                .message
                .contains("matches more than one gesture")
        );
    }

    #[test]
    fn a_failed_lens_check_keeps_the_prepared_gestures_and_scenes() {
        let source = include_str!("../../../examples/small/performance/lens_call_and_weave.neu");
        let mut app = App::new();
        app.load_buffer("lens_call_and_weave.neu", source).unwrap();
        let session = app.snapshot.session.clone().unwrap();
        assert_eq!(session.performance_routes[0].outputs.len(), 4);
        let invalid = source.replace(
            "register = compose_lenses(field_lens(open, :reply), field_lens(open.reply, :degree_lift))",
            concat!(
                "read_register(state: {reply: {degree_lift: Integer}, rhythm: {dense: Bool}}) = state.reply.degree_lift\n",
                "ignore_register(state: {reply: {degree_lift: Integer}, rhythm: {dense: Bool}}, steps: Integer) = state\n",
                "register = lens(read_register, ignore_register)"
            ),
        );
        app.install_source_buffer(None, &invalid).unwrap();
        app.reparse().unwrap();
        assert!(Arc::ptr_eq(
            &session,
            app.snapshot.session.as_ref().unwrap()
        ));
        let message = &app.document.diagnostic().unwrap().message;
        assert!(
            message.contains("register") && message.contains("PutGet"),
            "{message}"
        );
    }

    #[test]
    fn unknown_command_pushes_error_message() {
        let mut app = App::new();
        app.run_command_line("nope");
        assert!(app.snapshot.last_message().unwrap().error);
    }

    #[test]
    fn f7_opens_effect_picker_without_scanning_when_cache_preloaded() {
        use crate::widgets::effect_picker::{EffectPickerState, InsertOutcome, insert_into_source};
        use crossterm::event::{KeyEvent, KeyModifiers};
        use neume_rt::discovery::{PluginCategory, PluginDescriptor, PluginFormat};
        use std::path::PathBuf;

        let mut app = App::new();
        // Pre-seed the cache so `ensure_plugin_cache` is a no-op.
        app.plugin_cache_loaded = true;
        let desc = PluginDescriptor {
            path: PathBuf::from("/plugins/Reverb"),
            format: PluginFormat::Vst3,
            class_id: "R1".to_owned(),
            name: "Reverb".to_owned(),
            vendor: "Acme".to_owned(),
            version: String::new(),
            category: PluginCategory::Effect,
            subcategories: vec!["Reverb".to_owned()],
        };
        app.plugin_cache = vec![desc.clone()];
        // F7 (the cross-terminal primary binding) opens the picker;
        // M-e is the emacs-aligned secondary.
        let ev = InputEvent::Key(KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE));
        app.handle_event(&ev);
        assert!(app.effect_picker.open, "F7 did not open effect picker");
        // The picker should default with cursor at row 0 and no filter
        // text.
        assert_eq!(app.effect_picker.cursor, 0);
        assert!(app.effect_picker.filter.is_empty());
        // Esc closes it again.
        app.handle_event(&key(KeyCode::Esc));
        assert!(!app.effect_picker.open);

        // Direct insertion-helper smoke: insert without an existing send,
        // then again with a cursor on the new send row should replace it.
        let mut src = String::new();
        let first = insert_into_source(&mut src, 0, &desc);
        assert!(matches!(first, InsertOutcome::Inserted { .. }));
        assert!(src.contains("send reverb : vst3"));
        let second = insert_into_source(&mut src, 0, &desc);
        assert!(matches!(second, InsertOutcome::Replaced { name, .. } if name == "reverb"));

        // Reset is idempotent.
        let mut state = EffectPickerState {
            open: true,
            filter: "foo".to_owned(),
            ..EffectPickerState::default()
        };
        state.reset();
        assert!(!state.open);
        assert!(state.filter.is_empty());
    }

    #[test]
    fn f8_opens_preset_picker_when_bus_at_cursor() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let mut app = App::new();
        // Synth bus: picker should refuse since it is VST3-only.
        app.load_buffer(
            "scratch",
            "bus drums : synth\nvoice kick on drums = \"bd ~\"\n",
        )
        .unwrap();
        // Cursor is at row 0 (bus declaration).
        let ev = InputEvent::Key(KeyEvent::new(KeyCode::F(8), KeyModifiers::NONE));
        app.handle_event(&ev);
        assert!(
            app.preset_picker.is_none(),
            "synth bus should not open the picker (VST3-only)"
        );
        // The status message records why.
        let last = app.snapshot.last_message().expect("status message");
        assert!(last.error, "expected the refusal to be flagged as an error");
    }

    #[test]
    fn f8_without_bus_pushes_error_status() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let mut app = App::new();
        app.load_buffer("scratch", "voice kick on drums = \"bd ~\"\n")
            .unwrap();
        let ev = InputEvent::Key(KeyEvent::new(KeyCode::F(8), KeyModifiers::NONE));
        app.handle_event(&ev);
        assert!(app.preset_picker.is_none());
        assert!(
            app.snapshot
                .last_message()
                .is_some_and(|m| m.error && m.text.contains("no bus")),
            "expected `no bus at cursor` error"
        );
    }

    #[test]
    fn transport_snapshot_default_matches_runtime() {
        let s = crate::bridge::snapshot::TransportGrid::default();
        assert_eq!(s.beats_per_bar, 4);
        assert_eq!(s.ppq, neume_engine::DEFAULT_PPQ);
    }
}
