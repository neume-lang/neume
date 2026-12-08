//! Session model: tracks + scenes + clip-slot matrix.

use std::sync::Arc;

use neume_core::ticks::{BAR, Meter, Ticks};
use neume_core::{CycleForm, MidiEvent, Pattern, PitchBendEvent};
use neume_engine::mix_topology::{
    GroupControls, GroupError, GroupMembership, PreparedGroupTopology, TrackGroupState,
};
use serde::{Deserialize, Serialize};

use crate::anytime_runtime::{AnytimeRuntimeError, AnytimeVoice};
use crate::clip::Clip;
use crate::kernel_runtime::RuntimeKernel;
use crate::track::{SendMode, Track};

/// One `input <name> : midi '<port>' [channel N]` declaration lifted
/// into the session. The runtime opens the port at start and feeds the
/// resulting [`InputRoute`]s with channel-voice events from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputSource {
    /// Local input name (matches `route <name> ...`).
    pub name: String,
    /// MIDI port substring; the runtime opens every port whose name
    /// contains this substring (case-insensitive).
    pub port: String,
    /// Optional source-level channel filter (`1..=16`). When set,
    /// channel-voice messages on other channels are dropped at the
    /// input boundary.
    pub channel: Option<u8>,
    /// Device-profile key for sources declared with `device`. `None`
    /// identifies an ad-hoc `input` declaration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// One named `device` declaration retained until runtime startup,
/// when its profile resolves to concrete MIDI port and channel data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceBinding {
    /// Local name used by routes and `device` bus targets.
    pub name: String,
    /// Slash-separated key in the device registry.
    pub profile: String,
    /// Optional explicit MIDI port override from the declaration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    /// Optional explicit source-level channel override (`1..=16`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
}

/// One `route <source> [filter] -> <target>` declaration lifted into
/// the session. The runtime evaluates routes once per audio block
/// against the inbound input events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputRoute {
    /// Source name (matches an `InputSource::name`).
    pub source: String,
    /// Filter shape carried over from the AST.
    pub filter: neume_dsl::ast::RouteFilter,
    /// Destination shape carried over from the AST.
    pub target: neume_dsl::ast::RouteTarget,
    /// Precomputed outputs or (output, next state) pairs for seven-bit values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc_map: Option<Box<[u8]>>,
    /// State of this route's running mapping, initially zero on each load.
    #[serde(skip)]
    pub cc_state: u8,
    /// Last selected scene-bank slot, cleared when the route loads.
    #[serde(skip)]
    pub cc_selection: Option<u8>,
}

impl InputRoute {
    pub(crate) fn scene_bank_is_valid(&self, session: &Session) -> bool {
        use neume_dsl::schedule::{MIDI_CC_TRANSITION_BYTES, MIDI_CC_VALUES};
        let neume_dsl::ast::RouteTarget::SceneBank { scenes } = &self.target else {
            return true;
        };
        let Some(table) = self.cc_map.as_deref() else {
            return false;
        };
        let stride = match table.len() {
            MIDI_CC_VALUES => 1,
            MIDI_CC_TRANSITION_BYTES => 2,
            _ => return false,
        };
        session.valid_scene_bank(scenes)
            && table
                .iter()
                .step_by(stride)
                .all(|&slot| usize::from(slot) < scenes.len())
    }
}

/// One installed performance macro. Its gesture inputs share a state,
/// and other installations of the same table start with their own state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceRoute {
    /// Name of the authored macro.
    pub name: String,
    /// MIDI source name, or `audio` for CV controls.
    pub source: String,
    /// Physical inputs and the corresponding gesture names.
    pub controls: Vec<neume_dsl::ast::PerformanceControl>,
    /// Destinations in table lane order.
    pub outputs: Vec<neume_dsl::ast::RouteTarget>,
    /// Prepared, shareable step table.
    pub table: Arc<neume_dsl::PerformanceMacroTable>,
    /// State selected by this instance's last gesture.
    #[serde(skip)]
    pub(crate) state: u8,
    /// Last scene slot per output lane.
    #[serde(skip)]
    pub(crate) selections: [Option<u8>; neume_dsl::MAX_PERFORMANCE_LANES],
    #[serde(skip)]
    pub(crate) inputs: [GestureInput; neume_dsl::MAX_PERFORMANCE_GESTURES],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GestureInput {
    pub(crate) midi: Option<u8>,
    pub(crate) capture_revision: u32,
}

impl PerformanceRoute {
    pub(crate) fn uses_cv(&self) -> bool {
        self.controls.iter().any(|control| control.cv.is_some())
    }

    pub(crate) fn valid(&self, session: &Session) -> bool {
        use neume_dsl::ast::{RouteFilter, RouteTarget};
        if !self.table.is_valid()
            || usize::from(self.state) >= self.table.state_count
            || self.outputs.len() != self.table.lanes.len()
            || self.controls.len() != self.table.gestures.len()
        {
            return false;
        }
        let uses_cv = self.uses_cv();
        if uses_cv && self.source != "audio" {
            return false;
        }
        if !self.controls.iter().enumerate().all(|(index, control)| {
            if !self.table.gestures.contains_key(&control.gesture)
                || self.controls[..index].iter().any(|other| other.gesture == control.gesture)
            {
                return false;
            }
            if uses_cv {
                return control.filter == RouteFilter::Any && control.cv.is_some_and(|cv| {
                    cv.is_valid() && self.controls[..index].iter().all(|other| {
                        other.cv.is_none_or(|other| other.channel != cv.channel)
                    })
                });
            }
            let RouteFilter::Cc { number: number @ 0..=127, channel } = control.filter else { return false; };
            channel.is_none_or(|channel| (1..=16).contains(&channel))
                && self.controls[..index].iter().all(|other| {
                    !matches!(
                        other.filter, RouteFilter::Cc { number: cc, channel: other_channel }
                        if number == cc && (channel.is_none() || other_channel.is_none() || channel == other_channel)
                    )
                })
        }) {
            return false;
        }
        self.outputs
            .iter()
            .enumerate()
            .all(|(lane, target)| match target {
                RouteTarget::Param { .. } => true,
                RouteTarget::SceneBank { scenes } => {
                    session.valid_scene_bank(scenes)
                        && self
                            .table
                            .maximum(lane)
                            .is_some_and(|slot| slot < scenes.len())
                }
                _ => false,
            })
    }
}

/// One row in the session matrix maps to one Scene name. Scenes are
/// columns of clips; launching a scene fires every non-empty clip in
/// that column simultaneously (subject to quantization).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Display name.
    pub name: String,
}

/// Quantization grid for clip launches: a clip-launch request waits
/// until the next grid boundary before actually firing.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchQuantize {
    /// Fire immediately.
    None,
    /// Fire on the next bar boundary.
    Bar,
    /// Fire on the next half-bar.
    HalfBar,
    /// Fire on the next beat.
    Beat,
    /// Fire on the next sixteenth.
    Sixteenth,
}

impl LaunchQuantize {
    /// Number of ticks per grid step under the project PPQ and the
    /// session `meter`. `Bar` is a full session bar
    /// (`ppq * 4 * beats_per_bar / beat_unit`), `HalfBar` half of it,
    /// `Beat` one beat unit (`ppq * 4 / beat_unit`), and `Sixteenth` a
    /// quarter of a beat. At the default 4/4 meter these reduce to the
    /// familiar `ppq * 4`, `ppq * 2`, `ppq`, and `ppq / 4`.
    #[must_use]
    pub fn step_ticks(self, ppq: u32, meter: Meter) -> Ticks {
        let beat = Ticks::from(ppq) * 4 / Ticks::from(meter.beat_unit);
        let bar = beat * Ticks::from(meter.beats_per_bar);
        match self {
            LaunchQuantize::None => 1,
            LaunchQuantize::Bar => bar,
            LaunchQuantize::HalfBar => bar / 2,
            LaunchQuantize::Beat => beat,
            LaunchQuantize::Sixteenth => beat / 4,
        }
    }

    /// Smallest `target_tick` not less than `now` that lies on the
    /// grid under `meter`. With `None`, returns `now` unchanged.
    #[must_use]
    pub fn next_boundary(self, now: Ticks, ppq: u32, meter: Meter) -> Ticks {
        let step = self.step_ticks(ppq, meter).max(1);
        if matches!(self, LaunchQuantize::None) {
            return now;
        }
        let remainder = now.rem_euclid(step);
        if remainder == 0 {
            now
        } else {
            now + (step - remainder)
        }
    }
}

/// One section of the arrangement timeline. Sections fire once when
/// the transport reaches `start_bar`; their clips have
/// `loop_ticks = None` (one-shot). A session's `arrangement` is a
/// sequence of these in source order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArrangementSection {
    /// Display name (matches the `section 'NAME'` literal).
    pub name: String,
    /// Section start, in bars.
    pub start_bar: u32,
    /// Section end (exclusive), in bars.
    pub end_bar: u32,
    /// Index into `Session::scenes`: the column the section's clips
    /// live in. The launcher fires every non-empty cell of that
    /// column at `start_bar * BAR`.
    pub scene_index: usize,
    /// `section ... strategy <id>` value. Empty when omitted.
    /// Strategy registries (e.g. drone, fill, ostinato) are honored
    /// by the launcher when known; unknown strategies pass through
    /// verbatim for downstream interpretation.
    #[serde(default)]
    pub strategy: String,
    /// `section ... scene <id>` value. Empty when omitted. Downstream
    /// tooling can use this semantic tag to select the section.
    #[serde(default)]
    pub scene_tag: String,
    /// `section ... intensity <expr>` evaluated at schedule time.
    /// The launcher multiplies fired events' velocities by this
    /// value (clamped to `[0.0, 2.0]`) so a `intensity 0.6` section
    /// plays softer. `None` leaves the velocities untouched.
    #[serde(default)]
    pub intensity: Option<f64>,
    /// Per-section click override. `Some(true)` forces the click on
    /// for this section, `Some(false)` forces it off, `None` follows
    /// the global default set by `@click`.
    #[serde(default)]
    pub click: Option<bool>,
}

/// One track / submix group: a VCA (default) or submix bus aggregating
/// any number of member tracks or sub-groups.
///
/// - **VCA semantics** (default, `submix == false`): the group's
///   fader / pan multiply through every member's signal on its way
///   to the master bus. Mute / solo propagate to every member.
///   The group does not occupy a routable bus.
/// - **Submix semantics** (`submix == true`): the group's members'
///   post-fader signals are summed into a private group bus; the
///   group's fader / pan apply to that sum, and the result both
///   replaces the members' direct-to-master contribution AND becomes
///   a routable source for [`SendRoute`] entries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// Group identifier (unique within the session).
    pub name: String,
    /// Member names: either a track's `name` or another group's `name`.
    pub members: Vec<String>,
    /// `true` for submix semantics; `false` for pure VCA.
    pub submix: bool,
    /// Group fader in dB. Multiplied through every member (VCA) or
    /// applied to the summed bus (submix).
    pub volume_db: f32,
    /// Group pan in `[-1, 1]`. Multiplied through every member (VCA)
    /// or applied to the summed bus (submix).
    pub pan: f32,
    /// Group mute. Mutes every member transitively.
    pub mute: bool,
    /// Group solo. Solos every member transitively.
    pub solo: bool,
    /// Submix-only: sends from the group bus to return tracks. The
    /// names in each `SendRoute` are resolved to track indices when
    /// the mix-down engine rebuilds.
    #[serde(default)]
    pub sends: Vec<SendRoute>,
}

/// One submix-group → return-bus route. Mirrors a per-track
/// [`SendSlot`] but the source is a submix group rather than a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendRoute {
    /// Name of the target return track (a `TrackKind::Send`).
    pub return_name: String,
    /// Send level in dB.
    pub amount_db: f32,
    /// Tap point in the group's signal chain.
    pub mode: SendMode,
}

impl Group {
    /// Construct a VCA group with default fader / pan / mute / solo.
    #[must_use]
    pub fn vca(name: impl Into<String>, members: Vec<String>) -> Self {
        Self {
            name: name.into(),
            members,
            submix: false,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            sends: Vec::new(),
        }
    }

    /// Construct a submix group with default fader / pan / mute / solo.
    #[must_use]
    pub fn submix(name: impl Into<String>, members: Vec<String>) -> Self {
        let mut g = Self::vca(name, members);
        g.submix = true;
        g
    }

    pub(crate) fn controls(&self) -> GroupControls {
        GroupControls {
            volume_db: self.volume_db,
            pan: self.pan,
            mute: self.mute,
            solo: self.solo,
        }
    }
}

/// Stable assignment from a profile-owned named input bus to an audio track.
///
/// The profile decides which physical channels form `input/NAME`. The session
/// decides which existing recording path consumes `NAME`. Keeping those
/// authorities separate lets one hardware profile serve many sessions without
/// putting device channel numbers into musical state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioCaptureRoute {
    /// Name after the profile binding's `input/` prefix.
    pub input_bus: String,
    /// Stable name of an existing [`TrackKind::Audio`] track.
    pub track: String,
}

impl AudioCaptureRoute {
    /// Assign a named profile input bus to a named audio track.
    #[must_use]
    pub fn new(input_bus: impl Into<String>, track: impl Into<String>) -> Self {
        Self {
            input_bus: input_bus.into(),
            track: track.into(),
        }
    }
}

/// The full session model. One `Session` corresponds to one Ableton
/// `.als` project (without the audio engine state).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Display name.
    pub name: String,
    /// Tracks, in display order.
    pub tracks: Vec<Track>,
    /// Scenes (one per clip-slot column). Each scene is launchable
    /// independently from the session-view side of the runtime.
    pub scenes: Vec<Scene>,
    /// Arrangement timeline. When non-empty, the runtime auto-fires
    /// these sections in source order at their declared `start_bar`.
    /// When empty, the session is session-view only and the launcher
    /// fires nothing automatically.
    #[serde(default)]
    pub arrangement: Vec<ArrangementSection>,
    /// `true` if the launched session-view scenes should self-requeue
    /// every `Clip.loop_ticks`. `false` means scenes play once and
    /// stop. Arrangement sections always play once regardless.
    #[serde(default = "default_scene_loop")]
    pub scenes_loop: bool,
    /// `on cue 'name': body` handlers, pre-evaluated. Firing a cue
    /// schedules the bound pattern at the current transport tick.
    #[serde(default)]
    pub cues: std::collections::BTreeMap<String, neume_core::Pattern<MidiEvent>>,
    /// Solver edits attached to named cue handlers.
    ///
    /// Commands remain as comparable descriptors until a cue fires, at
    /// which point the launcher lowers them to `neume_solve::Edit`s and
    /// stamps the session's next launch boundary.
    #[serde(default, skip)]
    pub solver_cues: std::collections::BTreeMap<String, Vec<neume_dsl::schedule::SolverCueCommand>>,
    /// `cue 'name' = trigger_expr` declarations, pre-evaluated. The
    /// runtime watches these for events on every block; when an
    /// event fires, the matching `on cue 'name'` handler is
    /// auto-scheduled. Sessions without auto-fire can leave the map
    /// empty and use `LiveRuntime::fire_cue` for explicit
    /// triggering.
    #[serde(default)]
    pub cue_triggers: std::collections::BTreeMap<String, neume_core::Pattern<MidiEvent>>,
    /// `mod name = lfo ...` modulation plans. The live runtime
    /// samples each LFO once per audio block and emits CC events at
    /// the configured channel/CC.
    #[serde(default)]
    pub modulations: std::collections::BTreeMap<String, neume_dsl::ModulationPlan>,
    /// Tuning-aware ornament bend streams keyed by voice/track name.
    ///
    /// The launcher submits the matching stream beside each MIDI clip so
    /// built-in synths, plugins, and external MIDI share the ordinary
    /// scheduler pitch-bend path.
    #[serde(default)]
    pub ornament_bends: std::collections::BTreeMap<String, Pattern<PitchBendEvent>>,
    /// Audible anytime solvers keyed by source voice.
    ///
    /// Each entry owns both the background solver handle and its
    /// coalgebraic runtime cursor. Like improv kernels these are derived
    /// from source and intentionally omitted from serialized projects.
    #[serde(default, skip)]
    pub anytime_solvers: Vec<AnytimeVoice>,
    /// Live improv kernels, one per `improv kernel ...` declaration
    /// in the source program. The audio thread steps each kernel
    /// once per block and merges the emitted events into the
    /// dispatched batch. Not serialized: kernels are derived from
    /// the parsed program at session-load time.
    #[serde(default, skip)]
    pub kernels: Vec<RuntimeKernel>,
    /// VCA and submix groups, in declaration order.
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Tempo automation map collected from `@bpm`, `@tempo`, and
    /// `tempo at bar ...` statements in the source program. The live
    /// runtime seeds the transport with this map at start; a live
    /// `:bpm N` command collapses it to a constant.
    #[serde(default)]
    pub tempo_map: SessionTempoMap,
    /// Global launch quantization.
    pub launch_quantize: LaunchQuantize,
    /// Session time signature from the program's `@meter`. Every
    /// bar-to-tick conversion in the launch grid and arrangement
    /// scheduler routes through [`Session::bar_ticks`] so a non-4/4
    /// piece quantizes launches and fires sections on its real bar
    /// grid. Defaults to 4/4 when the program declares no `@meter`.
    #[serde(default)]
    pub meter: Meter,
    /// Pointed, grouped cycle from the active meter or rhythm recipe.
    pub cycle: CycleForm,
    /// PPQ at which the cycle's tick values were materialised.
    pub cycle_ppq: u32,
    /// Global built-in-synth tuning table name from `@tuning`.
    #[serde(default)]
    pub tuning: Option<String>,
    /// Default loop length (ticks) used when creating new MIDI clips.
    pub default_loop_ticks: Ticks,
    /// Global click-track default from `@click on / off`. The
    /// effective per-block enabled state combines this with the
    /// active `ArrangementSection::click` override.
    #[serde(default)]
    pub click_default_enabled: bool,
    /// Count-in length in bars, from `@count-in N bars`. Zero when
    /// unset. The live runtime arms the transport's count-in on
    /// [`LiveRuntime::play`].
    #[serde(default)]
    pub count_in_bars: u32,
    /// `input ...` and `device ...` declarations that produce
    /// external MIDI input sources. The live runtime opens these at
    /// session start. A single source can represent either an ad-hoc
    /// port (`input <name> : midi '<port>'`) or a port + channel pair
    /// resolved from a device profile (`device <name> = ...`).
    #[serde(default)]
    pub inputs: Vec<InputSource>,
    /// Named device instances awaiting profile resolution at runtime
    /// startup. The registry itself stays runtime-owned and is not
    /// serialized into project/session data.
    #[serde(default)]
    pub devices: Vec<DeviceBinding>,
    /// `route ...` declarations: how to dispatch events from each
    /// input to bus / parameter / command / launch destinations.
    #[serde(default)]
    pub routes: Vec<InputRoute>,
    /// Installed typed performance macros.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub performance_routes: Vec<PerformanceRoute>,
    /// `@midi-clock` declarations collapsed from the program. At most
    /// one Master and one Slave can be active at a time; later
    /// declarations of the same role replace earlier ones in
    /// `LiveRuntime::start`. Empty when the program is MIDI-clock-
    /// agnostic.
    #[serde(default)]
    pub midi_clocks: Vec<MidiClockSessionConfig>,
    /// Stable assignments from named profile input buses to audio tracks.
    /// Physical channels and polarity remain profile-owned.
    #[serde(default)]
    pub audio_capture_routes: Vec<AudioCaptureRoute>,
}

/// Serializable form of a `MidiClockConfig` for sessions. Mirrors
/// [`neume_rt::MidiClockConfig`] but lives here so the session module
/// owns its serialization story.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiClockSessionConfig {
    /// `"master"` or `"slave"`.
    pub role: String,
    /// Port substring.
    pub port: String,
    /// Send transport messages (master only).
    pub send_transport: bool,
    /// PLL bandwidth (slave only).
    pub pll_bandwidth: f32,
    /// Latency offset in milliseconds.
    pub offset_ms: f32,
}

impl MidiClockSessionConfig {
    /// Build from the runtime config form.
    #[must_use]
    pub fn from_runtime(cfg: &neume_rt::MidiClockConfig) -> Self {
        Self {
            role: match cfg.role {
                neume_rt::ClockRole::Master => "master".into(),
                neume_rt::ClockRole::Slave => "slave".into(),
            },
            port: cfg.port.clone(),
            send_transport: cfg.send_transport,
            pll_bandwidth: cfg.pll_bandwidth,
            offset_ms: cfg.offset_ms,
        }
    }

    /// Convert back into the runtime config form.
    #[must_use]
    pub fn to_runtime(&self) -> neume_rt::MidiClockConfig {
        neume_rt::MidiClockConfig {
            role: if self.role == "slave" {
                neume_rt::ClockRole::Slave
            } else {
                neume_rt::ClockRole::Master
            },
            port: self.port.clone(),
            send_transport: self.send_transport,
            pll_bandwidth: self.pll_bandwidth,
            offset_ms: self.offset_ms,
        }
    }
}

fn default_scene_loop() -> bool {
    true
}

fn default_cycle() -> CycleForm {
    cycle_for_meter(Meter::standard(), default_ppq_field())
}

fn cycle_for_meter(meter: Meter, ppq: u32) -> CycleForm {
    meter.try_to_cycle_at_ppq(ppq.max(1)).unwrap_or_else(|_| {
        Meter::standard()
            .try_to_cycle_at_ppq(ppq.max(1))
            .expect("the standard meter is a valid bounded session cycle")
    })
}

/// Serializable form of a [`neume_engine::TempoMap`] carried on a Session.
///
/// We avoid a direct dependency on `neume_rt` here by mirroring the
/// shape; the live runtime translates this into a real `TempoMap` when
/// it seeds the transport.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionTempoMap {
    /// Pulses-per-quarter the map was built against.
    #[serde(default = "default_ppq_field")]
    pub ppq: u32,
    /// Tempo points in source order; each can carry an optional ramp.
    #[serde(default)]
    pub points: Vec<SessionTempoPoint>,
}

fn default_ppq_field() -> u32 {
    480
}

/// One control point on a [`SessionTempoMap`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionTempoPoint {
    /// Tick at which this BPM applies.
    pub tick: Ticks,
    /// BPM value at `tick`.
    pub bpm: f64,
    /// Outgoing ramp, when this point opens a tempo automation segment.
    #[serde(default)]
    pub ramp: Option<SessionTempoRamp>,
}

/// Outgoing ramp from a [`SessionTempoPoint`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionTempoRamp {
    /// Tick at which the ramp completes.
    pub target_tick: Ticks,
    /// BPM at `target_tick`.
    pub target_bpm: f64,
    /// Curve identifier (`hold`, `linear`, `ease-in`, `ease-out`, `ease-in-out`).
    pub curve: String,
}

impl Session {
    /// Empty session with the given name.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            tracks: Vec::new(),
            scenes: Vec::new(),
            arrangement: Vec::new(),
            scenes_loop: true,
            cues: std::collections::BTreeMap::new(),
            solver_cues: std::collections::BTreeMap::new(),
            cue_triggers: std::collections::BTreeMap::new(),
            modulations: std::collections::BTreeMap::new(),
            ornament_bends: std::collections::BTreeMap::new(),
            anytime_solvers: Vec::new(),
            kernels: Vec::new(),
            groups: Vec::new(),
            tempo_map: SessionTempoMap::default(),
            launch_quantize: LaunchQuantize::Bar,
            meter: Meter::standard(),
            cycle: default_cycle(),
            cycle_ppq: default_ppq_field(),
            tuning: None,
            default_loop_ticks: BAR,
            click_default_enabled: false,
            count_in_bars: 0,
            inputs: Vec::new(),
            devices: Vec::new(),
            routes: Vec::new(),
            performance_routes: Vec::new(),
            midi_clocks: Vec::new(),
            audio_capture_routes: Vec::new(),
        }
    }

    fn valid_scene_bank(&self, names: &[String]) -> bool {
        !names.is_empty()
            && names.len() <= 128
            && names.iter().enumerate().all(|(index, name)| {
                !names[..index].contains(name)
                    && self
                        .scenes
                        .iter()
                        .filter(|scene| &scene.name == name)
                        .count()
                        == 1
            })
    }

    /// Ticks in one bar under the session [`meter`](Self::meter),
    /// scaled to `ppq`. Computes `ppq * beats_per_bar * 4 / beat_unit`,
    /// which equals [`neume_core::ticks::BAR`] at the default 4/4 meter
    /// and PPQ 480. Every arrangement section start / end and every
    /// bar-based transport seek converts bars to ticks through this so
    /// a `@meter 3/4` or `@meter 7/8` session lands on real meter bars.
    #[must_use]
    pub fn bar_ticks(&self, ppq: u32) -> Ticks {
        let scaled = i128::from(self.cycle.cycle_ticks()) * i128::from(ppq)
            / i128::from(self.cycle_ppq.max(1));
        scaled.clamp(1, i128::from(Ticks::MAX)) as Ticks
    }

    /// Replace the session meter and its uniform cycle together.
    pub fn set_meter(&mut self, meter: Meter, ppq: u32) {
        self.meter = Meter::new(meter.beats_per_bar.max(1), meter.beat_unit.max(1));
        self.cycle = cycle_for_meter(self.meter, ppq);
        self.cycle_ppq = ppq.max(1);
    }

    /// Number of tracks.
    #[must_use]
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    /// Number of scenes (i.e. clip-slot columns).
    #[must_use]
    pub fn scene_count(&self) -> usize {
        self.scenes.len()
    }

    /// Register or replace an audible anytime solver for one voice.
    pub fn register_anytime_solver(&mut self, voice: AnytimeVoice) -> Option<AnytimeVoice> {
        crate::anytime_runtime::register(&mut self.anytime_solvers, voice)
    }

    /// Read a registered solver by source voice name.
    #[must_use]
    pub fn anytime_solver(&self, voice: &str) -> Option<&AnytimeVoice> {
        self.anytime_solvers
            .iter()
            .find(|candidate| candidate.voice() == voice)
    }

    /// Schedule a hard-constraint/objective edit at an absolute tick.
    pub fn edit_anytime_solver_at(
        &self,
        voice: &str,
        fire_at: Ticks,
        edit: neume_solve::Edit,
    ) -> Result<(), AnytimeRuntimeError> {
        crate::anytime_runtime::edit_at(&self.anytime_solvers, voice, fire_at, edit)
    }

    /// Advance every registered solver through `until`.
    ///
    /// Returns the number of realized note events submitted to the
    /// engine. Note-on and note-off events are each submitted separately
    /// by `StreamSource`.
    pub fn advance_anytime_solvers(&mut self, engine: &neume_rt::Engine, until: Ticks) -> usize {
        self.anytime_solvers
            .iter_mut()
            .map(|voice| voice.advance(engine, until))
            .sum()
    }

    /// Seek all live solver cursors without crossing an immutable prefix.
    pub fn seek_anytime_solvers(&mut self, to: Ticks) -> Result<(), AnytimeRuntimeError> {
        self.validate_anytime_seek(to)?;
        for voice in &mut self.anytime_solvers {
            // Validation above makes this mutation all-or-nothing across
            // the collection.
            voice
                .seek(to)
                .expect("all anytime seeks were validated before mutation");
        }
        Ok(())
    }

    /// Validate a solver seek without moving any stream cursor.
    pub fn validate_anytime_seek(&self, to: Ticks) -> Result<(), AnytimeRuntimeError> {
        for voice in &self.anytime_solvers {
            let frozen_up_to = voice.handle().frozen_up_to();
            if to < frozen_up_to {
                return Err(AnytimeRuntimeError::BackwardSeek {
                    voice: voice.voice().to_owned(),
                    requested: to,
                    frozen_up_to,
                });
            }
        }
        Ok(())
    }

    /// Add a track and return its index. Every existing scene gets
    /// a new empty clip slot for the track.
    pub fn add_track(&mut self, track: Track) -> usize {
        let mut t = track;
        // Pad clip_slots up to scene_count.
        t.clip_slots.resize(self.scenes.len(), None);
        let idx = self.tracks.len();
        self.tracks.push(t);
        idx
    }

    /// Add a scene and return its index. Every existing track gets
    /// a new empty clip slot in the new scene's column.
    pub fn add_scene(&mut self, name: &str) -> usize {
        let idx = self.scenes.len();
        self.scenes.push(Scene {
            name: name.to_owned(),
        });
        for t in &mut self.tracks {
            t.clip_slots.push(None);
        }
        idx
    }

    /// Place a clip in `tracks[track].clip_slots[scene]`.
    pub fn set_clip(&mut self, track: usize, scene: usize, clip: Clip) {
        if let Some(t) = self.tracks.get_mut(track)
            && scene < t.clip_slots.len()
        {
            t.clip_slots[scene] = Some(clip);
        }
    }

    /// Read a clip slot.
    #[must_use]
    pub fn clip(&self, track: usize, scene: usize) -> Option<&Clip> {
        self.tracks
            .get(track)
            .and_then(|t| t.clip_slots.get(scene))
            .and_then(Option::as_ref)
    }

    /// Append a group, returning its index in [`Self::groups`].
    pub fn add_group(&mut self, group: Group) -> usize {
        let idx = self.groups.len();
        self.groups.push(group);
        idx
    }

    /// Remove the group at `index`. Higher-indexed groups shift down.
    /// No-op when `index` is out of range.
    pub fn remove_group(&mut self, index: usize) {
        if index < self.groups.len() {
            self.groups.remove(index);
        }
    }

    /// Find a group by name.
    #[must_use]
    pub fn group_index_by_name(&self, name: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.name == name)
    }

    /// Resolve group membership into mixer state in session-track order.
    pub fn resolve_group_state(&self) -> Result<Vec<TrackGroupState>, GroupError> {
        let topology = self.prepare_group_topology()?;
        let mut state = vec![TrackGroupState::default(); self.tracks.len()];
        topology.apply_controls(|index| self.groups[index].controls(), &mut state);
        Ok(state)
    }

    pub(crate) fn prepare_group_topology(&self) -> Result<PreparedGroupTopology, GroupError> {
        PreparedGroupTopology::prepare(
            &self.tracks.iter().map(|track| track.name.as_str()),
            &self.groups.iter().map(|group| GroupMembership {
                name: &group.name,
                members: &group.members,
                submix: group.submix,
            }),
        )
    }

    /// Convenience: count non-empty clip slots.
    #[must_use]
    pub fn clip_count(&self) -> usize {
        self.tracks
            .iter()
            .flat_map(|t| t.clip_slots.iter())
            .filter(|c| c.is_some())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_session() {
        let s = Session::new("piece");
        assert_eq!(s.track_count(), 0);
        assert_eq!(s.scene_count(), 0);
        assert_eq!(s.launch_quantize, LaunchQuantize::Bar);
    }

    #[test]
    fn add_track_pads_slots_for_existing_scenes() {
        let mut s = Session::new("p");
        s.add_scene("A");
        s.add_scene("B");
        let idx = s.add_track(Track::midi("kick", 0));
        assert_eq!(s.tracks[idx].clip_slots.len(), 2);
    }

    #[test]
    fn add_scene_pads_slots_for_existing_tracks() {
        let mut s = Session::new("p");
        // Track constructor slot count is informational; session
        // sizes slots to scene_count when the track is added.
        s.add_track(Track::midi("kick", 0));
        s.add_scene("A");
        assert_eq!(s.tracks[0].clip_slots.len(), 1);
        s.add_scene("B");
        assert_eq!(s.tracks[0].clip_slots.len(), 2);
    }

    #[test]
    fn quantize_to_bar() {
        // PPQ 480, 4/4 => bar = 1920 ticks.
        let m = Meter::standard();
        assert_eq!(LaunchQuantize::Bar.next_boundary(0, 480, m), 0);
        assert_eq!(LaunchQuantize::Bar.next_boundary(100, 480, m), 1920);
        assert_eq!(LaunchQuantize::Bar.next_boundary(1920, 480, m), 1920);
        assert_eq!(LaunchQuantize::Bar.next_boundary(1921, 480, m), 3840);
    }

    #[test]
    fn quantize_none_passes_through() {
        assert_eq!(
            LaunchQuantize::None.next_boundary(123, 480, Meter::standard()),
            123
        );
    }

    #[test]
    fn quantize_beat_and_sixteenth() {
        let m = Meter::standard();
        assert_eq!(LaunchQuantize::Beat.next_boundary(100, 480, m), 480);
        assert_eq!(LaunchQuantize::Sixteenth.next_boundary(10, 480, m), 120);
    }

    #[test]
    fn bar_quantize_honors_three_four() {
        // Under 3/4 a bar is three quarter-beats: 3 * 480 = 1440 ticks
        // at PPQ 480. Launch-bar quantization snaps to multiples of
        // that, not the 4/4 1920.
        let m = Meter::new(3, 4);
        assert_eq!(LaunchQuantize::Bar.step_ticks(480, m), 1440);
        assert_eq!(LaunchQuantize::Bar.next_boundary(0, 480, m), 0);
        assert_eq!(LaunchQuantize::Bar.next_boundary(100, 480, m), 1440);
        assert_eq!(LaunchQuantize::Bar.next_boundary(1440, 480, m), 1440);
        assert_eq!(LaunchQuantize::Bar.next_boundary(1441, 480, m), 2880);
        // The beat unit is unchanged (still a quarter) so beat / half /
        // sixteenth grids stay put; only the bar count differs.
        assert_eq!(LaunchQuantize::Beat.step_ticks(480, m), 480);
        assert_eq!(LaunchQuantize::HalfBar.step_ticks(480, m), 720);
    }

    #[test]
    fn bar_ticks_reads_session_meter() {
        let mut s = Session::new("p");
        assert_eq!(s.bar_ticks(480), BAR);
        s.set_meter(Meter::new(3, 4), 480);
        assert_eq!(s.bar_ticks(480), 1440);
        s.set_meter(Meter::new(7, 8), 480);
        assert_eq!(s.bar_ticks(480), 7 * (BAR / 8));
    }

    #[test]
    fn serialized_session_requires_explicit_cycle() {
        let mut original = Session::new("cycle-required");
        original.set_meter(Meter::new(7, 8), 480);
        let mut value = serde_json::to_value(&original).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("cycle");
        let error = serde_json::from_value::<Session>(value).unwrap_err();
        assert!(error.to_string().contains("missing field `cycle`"));
    }

    #[test]
    fn serialized_session_requires_explicit_cycle_ppq() {
        let original = Session::new("cycle-ppq-required");
        let mut value = serde_json::to_value(&original).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("cycle_ppq");
        let error = serde_json::from_value::<Session>(value).unwrap_err();
        assert!(error.to_string().contains("missing field `cycle_ppq`"));
    }

    #[test]
    fn set_clip_then_clear_round_trip() {
        let mut s = Session::new("p");
        s.add_track(Track::midi("kick", 0));
        let scene = s.add_scene("A");
        let clip = Clip::Midi {
            name: "k".into(),
            pattern: neume_core::Pattern::from_events(
                [neume_core::MidiEvent::new(0, 240, 60, 100, 0).unwrap()],
                "k",
            ),
            loop_ticks: Some(1920),
        };
        s.set_clip(0, scene, clip);
        assert!(s.clip(0, scene).is_some());
        s.tracks[0].clear_clip(scene);
        assert!(s.clip(0, scene).is_none());
    }

    #[test]
    fn add_track_returns_incrementing_index() {
        let mut s = Session::new("p");
        let i0 = s.add_track(Track::midi("a", 0));
        let i1 = s.add_track(Track::midi("b", 0));
        let i2 = s.add_track(Track::midi("c", 0));
        assert_eq!((i0, i1, i2), (0, 1, 2));
    }

    #[test]
    fn add_scene_returns_incrementing_index() {
        let mut s = Session::new("p");
        let s0 = s.add_scene("A");
        let s1 = s.add_scene("B");
        let s2 = s.add_scene("C");
        assert_eq!((s0, s1, s2), (0, 1, 2));
    }

    #[test]
    fn scene_count_and_track_count_accessors() {
        let mut s = Session::new("p");
        assert_eq!(s.track_count(), 0);
        assert_eq!(s.scene_count(), 0);
        s.add_scene("A");
        s.add_scene("B");
        s.add_track(Track::midi("kick", 0));
        assert_eq!(s.track_count(), 1);
        assert_eq!(s.scene_count(), 2);
    }

    #[test]
    fn clip_accessor_some_and_none() {
        let mut s = Session::new("p");
        s.add_scene("A");
        s.add_track(Track::midi("kick", 0));
        assert!(s.clip(0, 0).is_none());
        let clip = Clip::Midi {
            name: "k".into(),
            pattern: neume_core::Pattern::from_events(
                [neume_core::MidiEvent::new(0, 240, 60, 100, 0).unwrap()],
                "k",
            ),
            loop_ticks: Some(1920),
        };
        s.set_clip(0, 0, clip);
        assert!(s.clip(0, 0).is_some());
        // Out-of-bounds returns None.
        assert!(s.clip(99, 0).is_none());
        assert!(s.clip(0, 99).is_none());
    }
}
