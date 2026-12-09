//! Convert a parsed `neume_dsl::Program` into a Session.
//!
//! The lifting picks an audition mode per source file:
//!
//! - **Arrangement** files use `section 'name' bars N..M voices [..]`.
//!   Each section becomes a scene with `loop_ticks = None` clips and
//!   an entry in `Session::arrangement` carrying `start_bar` /
//!   `end_bar`. The runtime auto-fires arrangement sections in source
//!   order; each plays once and ends.
//!
//! - **Session** files use `loop 'name' voices [..]`. Each loop
//!   becomes a scene with `loop_ticks = Some(period)` clips so the
//!   launcher self-requeues when the user fires the scene.
//!
//! - **Audition** files declare neither sections nor loops, just
//!   voices. `from_program` synthesises one scene named `'default'`
//!   holding every voice and marks it `looping`; the runtime fires
//!   that scene on start and loops it forever.
//!
//! Mixed files (sections + loops in the same source) are supported:
//! the arrangement plays through automatically, and the loops remain
//! reachable from the session-view side of the runtime.

use std::collections::{BTreeMap, HashMap, HashSet};

use neume_bus::{PortKind, TypedBus};
use neume_core::ticks::Ticks;
use neume_dsl::ast::{
    BusBody, MidiClockBody, MidiClockRole, SectionUnit, SectionVoices, SendRouteMode,
};
use neume_dsl::bus_projection::{ResolvedBus, effect_parameter_value};
use neume_dsl::schedule::{CueBody, SolverCueCommand};
use neume_dsl::{Program, Schedule, ScheduleError, Stmt};
use neume_engine::mix_topology::GroupError;

use crate::anytime_runtime::AnytimeVoice;
use crate::clip::Clip;
use crate::kernel_runtime::RuntimeKernel;
use crate::session::{
    ArrangementSection, DeviceBinding, Group, InputRoute, InputSource, MidiClockSessionConfig,
    SendRoute, Session, SessionTempoMap, SessionTempoPoint, SessionTempoRamp,
};
use crate::track::{DrumMods, SendMode, SendSlot, Track};
use neume_dsp::insert::{EffectBuildError, EffectKind, effect_kind_from_dsl};
use neume_engine::effect::EffectSlot;
use neume_synth::DRUM_CHANNEL;

/// Failure modes for [`from_program`].
#[derive(Debug, thiserror::Error)]
pub enum FromProgramError {
    /// A supplied schedule omitted a checked mapping needed by the source.
    #[error("schedule has no prepared MIDI mapping `{0}`")]
    MissingMidiMap(String),
    /// A named scene bank cannot be resolved against the prepared session.
    #[error("route from `{0}` needs distinct session scene names and valid mapping outputs")]
    InvalidSceneBank(String),
    /// A prepared macro or one of its route bindings is missing or invalid.
    #[error("could not prepare performance macro `{0}` against the session's inputs and scenes")]
    InvalidPerformanceMacro(String),
    /// The underlying `neume_dsl::schedule` call failed.
    #[error(transparent)]
    Schedule(#[from] ScheduleError),
    /// A `group` declaration's membership graph contains a cycle.
    /// Reported via [`GroupError::CircularGroup`].
    #[error("circular group membership starting at `{0}`")]
    CircularGroup(String),
    /// A `group` declaration named a member that is neither a
    /// declared track / voice nor another declared group.
    #[error("group `{group}` references unknown member `{member}`")]
    UnknownGroupMember {
        /// Group that referenced the missing member.
        group: String,
        /// Missing member name.
        member: String,
    },
    /// A `bus X : synth 'NAME'` declaration named a preset that is
    /// not in the built-in registry. The available preset names come
    /// from [`neume_synth::presets::names`].
    #[error("bus `{bus}` references unknown synth preset `{preset}`; available: {available}")]
    UnknownPreset {
        /// Bus that referenced the missing preset.
        bus: String,
        /// Missing preset name.
        preset: String,
        /// Comma-separated list of registered preset names.
        available: String,
    },
    /// A `bus X : cv ...` declaration names a target family the live
    /// runtime does not route. Device profiles resolve to MIDI at
    /// runtime, but there is no control-voltage sink.
    #[error(
        "bus `{bus}` targets `{family}`, which the runtime does not route; \
         use a `midi`, `device`, `synth`, or `osc` bus"
    )]
    UnroutableTarget {
        /// Bus that named the unroutable target.
        bus: String,
        /// Target family (`cv`).
        family: String,
    },
    /// A raw input cannot use pattern transforms that require a finite schedule.
    #[error("input '{input}' cannot feed pattern transforms on bus '{bus}'")]
    LiveBusTransform {
        /// Input route source.
        input: String,
        /// Projection receiving the raw MIDI stream.
        bus: String,
    },
    /// A MIDI-producing voice or input route targets an incompatible
    /// typed bus.
    #[error("route `{input}` -> `{target}` is not type-correct: {cause}")]
    BusType {
        /// Voice or input source name.
        input: String,
        /// Target bus or voice name.
        target: String,
        /// Typed wiring-diagram error.
        #[source]
        cause: neume_bus::TypeError,
    },
    /// An `fx <track> : ...` declaration named a track that is not a
    /// declared voice / track, so its insert chain has nowhere to land.
    #[error("`fx` declaration references unknown track `{track}`")]
    UnknownFxTrack {
        /// Track name the `fx` declaration named.
        track: String,
    },
    /// An `fx <track> : <kind> ...` declaration named an effect kind that
    /// is not one of the six insert-effect kinds, or passed a parameter
    /// the effect does not have.
    #[error("`fx {track}`: {source}")]
    FxEffect {
        /// Track that declared the offending insert chain.
        track: String,
        /// Underlying build error (unknown kind or unknown parameter).
        source: EffectBuildError,
    },
    /// An `fx <track> : <kind> key=<expr>` declaration passed a
    /// non-numeric value for a parameter. Insert-effect parameters are
    /// plain scalars (seconds, dB, Hz); LFO / envelope expressions are
    /// not accepted on the insert surface.
    #[error("`fx {track}`: parameter `{param}` on `{kind}` must be a numeric value")]
    NonNumericFxParam {
        /// Track that declared the offending insert chain.
        track: String,
        /// Effect kind tag.
        kind: String,
        /// Parameter name.
        param: String,
    },
    /// A live solve descriptor could not reconstruct or expose a safe
    /// audible stream.
    #[error("live solver for voice `{voice}` could not start: {detail}")]
    LiveSolver {
        /// Source voice.
        voice: String,
        /// Construction or commit-horizon diagnostic.
        detail: String,
    },
}

impl From<GroupError> for FromProgramError {
    fn from(err: GroupError) -> Self {
        match err {
            GroupError::CircularGroup { start } => FromProgramError::CircularGroup(start),
            GroupError::UnknownMember { group, member } => {
                FromProgramError::UnknownGroupMember { group, member }
            }
        }
    }
}

/// Resolved bus destination + channel.
#[derive(Clone, Debug)]
struct BusRoute {
    /// Checked wiring diagram whose terminal sink becomes
    /// `Track.output`.
    wiring: TypedBus,
    /// MIDI channel (`0..=15`).
    midi_channel: u8,
    has_pattern_transforms: bool,
    inserts: Vec<EffectKind>,
    drum_kit: BTreeMap<u8, neume_synth::DrumKind>,
}

impl BusRoute {
    fn sink(name: String, kind: PortKind) -> Self {
        Self {
            wiring: TypedBus::Sink { name, kind },
            midi_channel: 0,
            has_pattern_transforms: false,
            inserts: Vec::new(),
            drum_kit: BTreeMap::new(),
        }
    }

    fn into_track(self, name: &str, scenes: usize) -> Track {
        let mut track = Track::midi(name, scenes);
        track.output = self.output().into();
        track.midi_channel = self.midi_channel;
        track.drum_kit = self.drum_kit;
        track.effects = self.inserts.into_iter().map(EffectSlot::new).collect();
        track
    }

    fn output(&self) -> &str {
        self.wiring
            .terminal_sink()
            .map(|(name, _)| name)
            .expect("runtime bus routes have exactly one terminal sink")
    }
}

/// Build a `Session` from a parsed `Program`.
pub fn from_program(prog: &Program, name: &str) -> Result<Session, FromProgramError> {
    from_program_with_scheduler(prog, name, neume_dsl::schedule)
}

/// Build a `Session` with scheduling supplied by the application composition
/// root.
///
/// The live layer still owns DSL desugaring and session lowering, while the
/// caller chooses which package registry and structural realization
/// boundaries produce the schedule. This keeps package selection out of the
/// runtime.
///
/// # Errors
///
/// Returns [`FromProgramError`] when validation, injected scheduling, routing,
/// or session construction fails.
pub fn from_program_with_scheduler<F>(
    prog: &Program,
    name: &str,
    scheduler: F,
) -> Result<Session, FromProgramError>
where
    F: FnOnce(&Program) -> Result<Schedule, ScheduleError>,
{
    let expanded = neume_dsl::desugar_program(prog);
    let prog = &expanded;
    validate_synth_presets(prog)?;
    let sched = scheduler(prog)?;
    let mut session = Session::new(name);
    for (name, cue) in &sched.cues {
        lower_cue_body(name, cue, &mut session.cues, &mut session.solver_cues);
    }
    session.cue_triggers = sched.cue_triggers.clone();
    session.modulations = sched.modulations.clone();
    session.ornament_bends = sched.pitch_bends.clone();
    session.tempo_map = collect_tempo_map(&sched);
    session.midi_clocks = collect_midi_clocks(prog);
    // Carry the program's `@meter` onto the session so the launch grid
    // and arrangement scheduler quantize and fire on the real bar grid.
    // Absent `@meter`, `schedule_meter` yields 4/4, leaving 4/4 sessions
    // unchanged.
    session.meter = neume_dsl::schedule::schedule_meter(sched.meter);
    session.cycle = sched.cycle.clone();
    session.cycle_ppq = sched.ppq;
    session.default_loop_ticks = sched.cycle.cycle_ticks();
    session.tuning.clone_from(&sched.tuning);

    let buses = collect_buses(&sched.buses)?;
    let voice_buses = collect_voice_buses(prog);
    validate_bus_wiring(prog, &buses, &voice_buses)?;

    // 1. Add a track per scheduled voice, in source order.
    let mut track_index_by_voice: HashMap<String, usize> = HashMap::new();
    for voice_name in sched.voices.keys() {
        let bus_name = voice_buses.get(voice_name);
        let route = bus_name.map_or_else(default_synth_route, |bn| resolve_route(bn, &buses));
        let idx = session.add_track(route.into_track(voice_name, 0));
        track_index_by_voice.insert(voice_name.clone(), idx);
    }
    for (voice_name, descriptor) in &sched.live_solvers {
        let (handle, commit_horizon) =
            descriptor
                .spawn()
                .map_err(|error| FromProgramError::LiveSolver {
                    voice: voice_name.clone(),
                    detail: error.to_string(),
                })?;
        let destination = track_index_by_voice
            .get(voice_name)
            .and_then(|index| session.tracks.get(*index))
            .map_or("synth:default", |track| track.output.as_str());
        let voice = AnytimeVoice::new(voice_name.clone(), handle, commit_horizon, destination)
            .map_err(|error| FromProgramError::LiveSolver {
                voice: voice_name.clone(),
                detail: error.to_string(),
            })?;
        session.register_anytime_solver(voice);
    }

    // 2. Walk statements in source order. Sections produce
    //    arrangement scenes (one-shot, with a timeline entry); loops
    //    produce session scenes (looping).
    let mut scene_for_section: HashMap<String, usize> = HashMap::new();
    let mut loop_count: usize = 0;
    let mut section_count: usize = 0;
    for stmt in &prog.statements {
        match stmt {
            Stmt::ClickDecl { enabled, .. } => {
                session.click_default_enabled = *enabled;
            }
            Stmt::CountInDecl { bars, .. } => {
                session.count_in_bars = *bars;
            }
            Stmt::SectionDecl {
                name: section_name,
                unit,
                range,
                voices,
                strategy,
                scene: scene_tag,
                click,
                ..
            } => {
                let (start_bar, end_bar) = match (unit, range.as_ref()) {
                    (SectionUnit::Bars | SectionUnit::Cycles | SectionUnit::Gongans, Some(r)) => {
                        (r.start.max(0) as u32, r.end.max(0) as u32)
                    }
                    _ => (0, 0),
                };
                let scene_idx = if let Some(&existing) = scene_for_section.get(section_name) {
                    existing
                } else {
                    let idx = session.add_scene(section_name);
                    scene_for_section.insert(section_name.clone(), idx);
                    idx
                };
                let intensity = sched
                    .sections
                    .iter()
                    .find(|p| p.name == *section_name)
                    .and_then(|p| p.intensity);
                session.arrangement.push(ArrangementSection {
                    name: section_name.clone(),
                    start_bar,
                    end_bar,
                    scene_index: scene_idx,
                    strategy: strategy.clone(),
                    scene_tag: scene_tag.clone(),
                    intensity,
                    click: *click,
                });
                place_voice_clips(
                    &sched,
                    voices,
                    scene_idx,
                    None, // one-shot for arrangement sections
                    &track_index_by_voice,
                    &mut session,
                );
                section_count += 1;
            }
            Stmt::LoopDecl {
                name: loop_name,
                voices,
                ..
            } => {
                let scene_idx = session.add_scene(loop_name);
                place_voice_clips(
                    &sched,
                    voices,
                    scene_idx,
                    Some(()), // looping
                    &track_index_by_voice,
                    &mut session,
                );
                loop_count += 1;
            }
            Stmt::ImprovDecl {
                kind,
                voices,
                state,
                handler,
                ..
            } => {
                session.kernels.push(RuntimeKernel::new(
                    kind.clone(),
                    voices.clone(),
                    state,
                    handler,
                ));
            }
            _ => {}
        }
    }

    // 3. Audition mode. No sections and no loops, but there are
    //    voices: synthesise a single looping scene called 'default'
    //    holding every voice.
    if section_count == 0 && loop_count == 0 && session.track_count() > 0 {
        let scene_idx = session.add_scene("default");
        place_voice_clips(
            &sched,
            &SectionVoices::All,
            scene_idx,
            Some(()),
            &track_index_by_voice,
            &mut session,
        );
    }

    // 3a. Walk `param <voice>.<field> = <constant>` declarations whose
    //     host resolves to a drum-channel track and seed the matching
    //     [`DrumMods`] field with the constant value. This guarantees
    //     the per-voice modifiers have the right initial state before
    //     the first audio block fires; LFO / ramp expressions are
    //     compiled into runtime evaluators by the plugin-param path
    //     and overwrite the field every block.
    apply_drum_param_overrides(prog, &track_index_by_voice, &mut session);

    // 3b. Materialize every `send NAME : <chain>` as a return track.
    //     Each return is appended after the voice tracks so its
    //     absolute index in `Session.tracks` is stable for the
    //     lifetime of the session. Per-track SendSlots and per-group
    //     SendRoutes use these indices to deliver their signal.
    let mut return_index_by_name: HashMap<String, usize> = HashMap::new();
    for stmt in &prog.statements {
        if let Stmt::SendDecl { name, .. } = stmt {
            if return_index_by_name.contains_key(name) {
                continue;
            }
            let idx = session.add_track(Track::send_return(name));
            return_index_by_name.insert(name.clone(), idx);
        }
    }

    // 3c. Group declarations -> Session.groups.
    for stmt in &prog.statements {
        if let Stmt::GroupDecl {
            name,
            submix,
            members,
            volume_db,
            pan,
            mute,
            solo,
            ..
        } = stmt
        {
            let mut g = if *submix {
                Group::submix(name.clone(), members.clone())
            } else {
                Group::vca(name.clone(), members.clone())
            };
            if let Some(v) = volume_db {
                g.volume_db = *v;
            }
            if let Some(p) = pan {
                g.pan = *p;
            }
            g.mute = *mute;
            g.solo = *solo;
            session.groups.push(g);
        }
    }

    // 3d. SendRoute declarations -> per-track SendSlots (when the
    //     source is a track / voice) or per-group SendRoutes (when
    //     the source is a submix group name).
    for stmt in &prog.statements {
        if let Stmt::SendRoute {
            source,
            return_name,
            amount_db,
            mode,
            ..
        } = stmt
        {
            let mode_rt = match mode {
                SendRouteMode::Pre => SendMode::Pre,
                SendRouteMode::Post => SendMode::Post,
            };
            let Some(&target_idx) = return_index_by_name.get(return_name) else {
                continue;
            };
            if let Some(&src_track) = track_index_by_voice.get(source) {
                session.tracks[src_track]
                    .sends
                    .push(SendSlot::new(target_idx, *amount_db, mode_rt));
            } else if let Some(group_index) = session.group_index_by_name(source) {
                // Only submix groups can route to a send. A non-
                // submix group has no bus to tap; we silently skip
                // (the parser already accepted the syntax).
                if session.groups[group_index].submix {
                    session.groups[group_index].sends.push(SendRoute {
                        return_name: return_name.clone(),
                        amount_db: *amount_db,
                        mode: mode_rt,
                    });
                }
            }
        }
    }

    // 3e. Detect cycles / dangling references in the group graph.
    //     Reported as `FromProgramError::CircularGroup` /
    //     `UnknownGroupMember`; the rest of the session is already
    //     built so the caller still has the diagnostic context.
    session.resolve_group_state()?;

    // 3.5. Retain device bindings, then collect MIDI input sources and
    //      routes in source order so
    //      the runtime can open ports and dispatch events. A source
    //      may be either an ad-hoc `input <name> : midi '<port>'`
    //      declaration or a named device profile. Explicit `midi` and
    //      `channel` attributes override the profile at runtime.
    let routed_sources: HashSet<&str> = prog
        .statements
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::RouteDecl { source, .. } => Some(source.as_str()),
            Stmt::PerformanceRouteDecl {
                source, controls, ..
            } if controls.iter().all(|control| control.cv.is_none()) => Some(source.as_str()),
            _ => None,
        })
        .collect();
    for stmt in &prog.statements {
        match stmt {
            Stmt::InputDecl {
                name,
                port,
                channel,
                ..
            } => {
                session.inputs.push(InputSource {
                    name: name.clone(),
                    port: port.clone(),
                    channel: *channel,
                    profile: None,
                });
            }
            Stmt::DeviceDecl {
                name,
                profile,
                attrs,
                ..
            } => {
                let profile = normalize_device_profile(&profile.join("/"));
                let port = device_attr_string(attrs, "midi");
                let channel = device_attr_u8(attrs, "channel");
                session.devices.push(DeviceBinding {
                    name: name.clone(),
                    profile: profile.clone(),
                    port: port.clone(),
                    channel,
                });
                if port.is_some() || routed_sources.contains(name.as_str()) {
                    session.inputs.push(InputSource {
                        name: name.clone(),
                        port: port.unwrap_or_default(),
                        channel,
                        profile: Some(profile),
                    });
                }
            }
            Stmt::RouteDecl {
                source,
                filter,
                target,
                mapping,
                ..
            } => {
                let cc_map = mapping
                    .as_ref()
                    .map(|name| {
                        sched
                            .midi_cc_maps
                            .get(name)
                            .map(AsRef::<[u8]>::as_ref)
                            .or_else(|| sched.midi_cc_transitions.get(name).map(AsRef::as_ref))
                            .map(Box::from)
                            .ok_or_else(|| FromProgramError::MissingMidiMap(name.clone()))
                    })
                    .transpose()?;
                session.routes.push(InputRoute {
                    source: source.clone(),
                    filter: filter.clone(),
                    target: target.clone(),
                    cc_map,
                    cc_state: 0,
                    cc_selection: None,
                });
            }
            Stmt::PerformanceRouteDecl {
                name,
                source,
                controls,
                outputs,
                ..
            } => {
                let invalid = || FromProgramError::InvalidPerformanceMacro(name.clone());
                let table = sched.performance_macros.get(name).ok_or_else(invalid)?;
                let targets = table
                    .lanes
                    .iter()
                    .map(|lane| {
                        outputs
                            .iter()
                            .find(|output| &output.lane == lane)
                            .map(|output| output.target.clone())
                            .ok_or_else(invalid)
                    })
                    .collect::<Result<_, _>>()?;
                session
                    .performance_routes
                    .push(crate::session::PerformanceRoute {
                        name: name.clone(),
                        source: source.clone(),
                        controls: controls.clone(),
                        outputs: targets,
                        table: table.clone(),
                        state: 0,
                        selections: [None; neume_dsl::MAX_PERFORMANCE_LANES],
                        inputs: Default::default(),
                    });
            }
            _ => {}
        }
    }

    // 4. Surface every declared voice that didn't reach the schedule
    //    so the UI can show it.
    for stmt in &prog.statements {
        if let Stmt::VoiceDecl { name, bus, .. } = stmt
            && !track_index_by_voice.contains_key(name)
        {
            let route = resolve_route(bus, &buses);
            let scenes = session.scene_count();
            let idx = session.add_track(route.into_track(name, scenes));
            track_index_by_voice.insert(name.clone(), idx);
        }
    }

    // 5. Lift every `fx <track> : <kind> kw=v ...` declaration into an
    //    [`EffectSlot`] pushed onto the named track's insert chain.
    //    Multiple `fx` statements on one track append in source order.
    //    Unknown tracks, non-insert effect kinds, unknown parameters,
    //    and non-numeric parameter values are all rejected here so the
    //    insert surface never silently drops a declaration.
    for stmt in &prog.statements {
        let Stmt::FxDecl { track, chain, .. } = stmt else {
            continue;
        };
        let Some(&track_idx) = track_index_by_voice.get(track) else {
            return Err(FromProgramError::UnknownFxTrack {
                track: track.clone(),
            });
        };
        let mut kwargs: Vec<(&str, f32)> = Vec::with_capacity(chain.kwargs.len());
        for kw in &chain.kwargs {
            let Some(value) = effect_parameter_value(&kw.value) else {
                return Err(FromProgramError::NonNumericFxParam {
                    track: track.clone(),
                    kind: chain.kind.clone(),
                    param: kw.key.clone(),
                });
            };
            kwargs.push((kw.key.as_str(), value));
        }
        let kind = effect_kind_from_dsl(&chain.kind, &kwargs).map_err(|source| {
            FromProgramError::FxEffect {
                track: track.clone(),
                source,
            }
        })?;
        session.tracks[track_idx]
            .effects
            .push(EffectSlot::new(kind));
    }

    if let Some(route) = session
        .routes
        .iter()
        .find(|route| !route.scene_bank_is_valid(&session))
    {
        return Err(FromProgramError::InvalidSceneBank(route.source.clone()));
    }
    if let Some(route) = session
        .performance_routes
        .iter()
        .find(|route| !route.valid(&session))
    {
        return Err(FromProgramError::InvalidPerformanceMacro(
            route.name.clone(),
        ));
    }
    Ok(session)
}

/// Apply numeric `param <voice>.<field>` declarations directly to a
/// voice's per-track [`DrumMods`] when the voice plays on the drum
/// channel. Recognised field names (case-insensitive):
///   `tune` / `tune_semis`    semitone offset
///   `bright` / `brightness`  filter-cutoff scale
///   `q` / `resonance`        filter-Q scale
///   `decay`                  decay-time scale
///   `click`                  click-layer level scale
///   `noise`                  noise-layer level scale
///   `drive`                  saturator drive scale
///   `gain`                   per-trigger output gain scale
///
/// Non-numeric expressions (lfo / ramp) on these fields are deferred
/// to the live runtime's modulation pass; this function only baked
/// constants into the session model.
fn apply_drum_param_overrides(
    prog: &Program,
    track_index_by_voice: &HashMap<String, usize>,
    session: &mut crate::session::Session,
) {
    for stmt in &prog.statements {
        let Stmt::ParamMapping {
            host, param, expr, ..
        } = stmt
        else {
            continue;
        };
        let Some(&idx) = track_index_by_voice.get(host) else {
            continue;
        };
        let Some(track) = session.tracks.get(idx) else {
            continue;
        };
        if track.midi_channel != DRUM_CHANNEL {
            continue;
        }
        let Some(value) = expr_as_constant(expr) else {
            continue;
        };
        let track = &mut session.tracks[idx];
        apply_drum_mod_field(&mut track.drum_modifiers, param, value);
    }
}

fn expr_as_constant(expr: &neume_dsl::ast::Expr) -> Option<f32> {
    use neume_dsl::ast::Expr;
    match expr {
        Expr::Number { value, .. } => Some(*value as f32),
        Expr::Unary { op, operand } if op == "-" => expr_as_constant(operand).map(|v| -v),
        _ => None,
    }
}

fn apply_drum_mod_field(mods: &mut DrumMods, field: &str, value: f32) {
    match field.to_ascii_lowercase().as_str() {
        "tune" | "tune_semis" | "pitch" => mods.tune_semis = value,
        "bright" | "brightness" | "cutoff" => mods.brightness = value,
        "q" | "resonance" | "reso" => mods.resonance = value,
        "decay" | "release" => mods.decay_scale = value,
        "click" | "click_level" | "attack" => mods.click_level = value,
        "noise" | "noise_level" | "snappy" => mods.noise_level = value,
        "drive" | "saturation" | "sat" => mods.drive_scale = value,
        "gain" | "level" | "volume" => mods.gain_scale = value,
        "pan" | "pan_offset" | "position" => mods.pan_offset = value,
        _ => {}
    }
}

/// Place each named voice's pattern as a clip in `scene_idx`.
/// `looping = Some(())` marks the clip looping; `None` marks it
/// one-shot (arrangement section).
fn place_voice_clips(
    sched: &Schedule,
    voices: &SectionVoices,
    scene_idx: usize,
    looping: Option<()>,
    track_index_by_voice: &HashMap<String, usize>,
    session: &mut Session,
) {
    for (voice_name, pattern) in &sched.voices {
        // Live solve voices are pulled continuously through their
        // StreamSource. Scheduling the finite schedule-time incumbent as a
        // clip as well would double every note.
        if sched.live_solvers.contains_key(voice_name) {
            continue;
        }
        let included = match voices {
            SectionVoices::All => true,
            SectionVoices::Named { names } => names.iter().any(|n| n == voice_name),
            SectionVoices::Unspecified => false,
        };
        if !included {
            continue;
        }
        let Some(track_idx) = track_index_by_voice.get(voice_name).copied() else {
            continue;
        };
        // If this voice has an associated automation plan, build a
        // Clip::Automation that fires the CC stream when launched.
        // The voice's MIDI pattern (currently empty in that case)
        // is still placed in the slot - actually, we *replace* it
        // with the automation clip so the launcher fires only the
        // CC events. Voices that mix notes and automation should
        // use two separate voices in source.
        if let Some(plan) = sched.automations.get(voice_name) {
            let channel = session.tracks[track_idx].midi_channel;
            let clip = Clip::Automation {
                name: voice_name.clone(),
                channel,
                cc: plan.cc,
                points: plan.points.clone(),
                span_ticks: plan.span_ticks,
                loop_ticks: looping.map(|()| {
                    ceil_cycle(
                        plan.span_ticks.max(session.default_loop_ticks),
                        session.default_loop_ticks,
                    )
                }),
            };
            session.set_clip(track_idx, scene_idx, clip);
            continue;
        }
        let period = ceil_cycle(
            pattern.duration_ticks().max(session.default_loop_ticks),
            session.default_loop_ticks,
        );
        let loop_ticks = looping.map(|()| period);
        let clip = Clip::Midi {
            name: voice_name.clone(),
            pattern: pattern.clone(),
            loop_ticks,
        };
        session.set_clip(track_idx, scene_idx, clip);
    }
}

fn lower_cue_body(
    name: &str,
    body: &CueBody,
    patterns: &mut std::collections::BTreeMap<String, neume_core::Pattern<neume_core::MidiEvent>>,
    solver_commands: &mut std::collections::BTreeMap<String, Vec<SolverCueCommand>>,
) {
    match body {
        CueBody::Pattern(pattern) => {
            patterns
                .entry(name.to_owned())
                .and_modify(|existing| *existing = existing.merge(pattern))
                .or_insert_with(|| pattern.clone());
        }
        CueBody::Solver(command) => {
            solver_commands
                .entry(name.to_owned())
                .or_default()
                .push(command.clone());
        }
        CueBody::Composite(bodies) => {
            for body in bodies {
                lower_cue_body(name, body, patterns, solver_commands);
            }
        }
    }
}

/// Build a [`SessionTempoMap`] from the schedule's tempo timeline. The
/// schedule already materialised every `@tempo` / `tempo at bar ...`
/// statement into a chronological [`neume_dsl::TempoPoint`] list
/// (seeded with the starting BPM at tick 0), so the live and offline
/// tempo maps share one derivation and never drift.
fn collect_tempo_map(sched: &Schedule) -> SessionTempoMap {
    let points = sched
        .tempo
        .iter()
        .map(|p| SessionTempoPoint {
            tick: p.at_tick,
            bpm: p.bpm,
            ramp: p.ramp.as_ref().map(|r| SessionTempoRamp {
                target_tick: r.target_tick,
                target_bpm: r.target_bpm,
                curve: r.curve.clone(),
            }),
        })
        .collect();
    SessionTempoMap {
        ppq: sched.ppq,
        points,
    }
}

fn collect_buses(
    buses: &BTreeMap<String, ResolvedBus>,
) -> Result<HashMap<String, BusRoute>, FromProgramError> {
    buses
        .iter()
        .map(|(name, bus)| {
            let target = &bus.target;
            let output = match &target.kind {
                PortKind::Synth => synth_output_for(&bus.owner, &target.value),
                PortKind::Midi => format!("midi:{}", target.value),
                PortKind::Osc => {
                    let (host, port) = osc_endpoint(&bus.target_attrs);
                    let addr = normalize_osc_addr(&target.value);
                    format!("osc:{host}:{port}{addr}")
                }
                PortKind::Device => format!("device:{}", normalize_device_profile(&target.value)),
                PortKind::Cv => {
                    return Err(FromProgramError::UnroutableTarget {
                        bus: name.clone(),
                        family: "cv".to_owned(),
                    });
                }
                PortKind::Vst3 | PortKind::Clap => plugin_route_output(bus),
                PortKind::Audio => format!("audio:{}", target.value),
                PortKind::Custom(tag) => format!("{tag}:{}", target.value),
            };
            let mut route = BusRoute::sink(output, target.kind.clone());
            route
                .wiring
                .type_check()
                .map_err(|cause| FromProgramError::BusType {
                    input: name.clone(),
                    target: name.clone(),
                    cause,
                })?;
            route.midi_channel = bus.channel.unwrap_or(0);
            route.has_pattern_transforms = !bus.transforms.is_empty();
            route.inserts.clone_from(&bus.inserts);
            route.drum_kit.clone_from(&bus.drum_kit);
            Ok((name.clone(), route))
        })
        .collect()
}

fn plugin_route_output(bus: &ResolvedBus) -> String {
    let format = if bus.target.kind == PortKind::Vst3 {
        "vst3"
    } else {
        "clap"
    };
    let path = &bus.target.value;
    let selector = bus.target.plugin.as_deref().unwrap_or("");
    if bus.owner == bus.source {
        format!("{format}:{path}|{selector}")
    } else {
        format!("{format}:{path}|{selector}#{}", bus.owner)
    }
}

/// Resolve an osc bus's remote `host` / `port` from its declaration
/// attributes, defaulting to loopback `127.0.0.1:57110` when a field is
/// absent. `host` accepts a quoted string or a bare identifier; `port`
/// accepts an integer in `1..=65535`.
fn osc_endpoint(attrs: &[neume_dsl::ast::AttrEntry]) -> (String, u16) {
    use neume_dsl::ast::AttrValue;
    let mut host = "127.0.0.1".to_owned();
    let mut port: u16 = 57110;
    for entry in attrs {
        match (entry.key.as_str(), &entry.value) {
            ("host", AttrValue::String(s) | AttrValue::Bare(s)) => host.clone_from(s),
            ("port", AttrValue::Integer(n)) if (1..=65535).contains(n) => port = *n as u16,
            _ => {}
        }
    }
    (host, port)
}

/// Normalize an OSC address so it always begins with `/`, matching the
/// OSC address-pattern grammar. `synth/cutoff` becomes `/synth/cutoff`;
/// `/note` is unchanged.
fn normalize_osc_addr(addr: &str) -> String {
    if addr.starts_with('/') {
        addr.to_owned()
    } else {
        format!("/{addr}")
    }
}

/// Collapse every `@midi-clock ...` declaration into a list of
/// [`MidiClockSessionConfig`]. Setting-form decls (`send-transport`,
/// `pll-bandwidth`, `offset-ms`) attach to the most-recently declared
/// role in source order; later role declarations of the same role
/// replace earlier ones. The resulting vector holds at most two
/// entries (one master, one slave).
fn collect_midi_clocks(prog: &Program) -> Vec<MidiClockSessionConfig> {
    let mut master: Option<MidiClockSessionConfig> = None;
    let mut slave: Option<MidiClockSessionConfig> = None;
    let mut last_role: Option<MidiClockRole> = None;
    for stmt in &prog.statements {
        let Stmt::MidiClockDecl { body, .. } = stmt else {
            continue;
        };
        match body {
            MidiClockBody::Role { role, port } => {
                let cfg = MidiClockSessionConfig {
                    role: match role {
                        MidiClockRole::Master => "master".into(),
                        MidiClockRole::Slave => "slave".into(),
                    },
                    port: port.clone(),
                    send_transport: true,
                    pll_bandwidth: 0.1,
                    offset_ms: 0.0,
                };
                match role {
                    MidiClockRole::Master => master = Some(cfg),
                    MidiClockRole::Slave => slave = Some(cfg),
                }
                last_role = Some(*role);
            }
            MidiClockBody::SendTransport { enabled } => {
                if let Some(target) = pick_target(&mut master, &mut slave, last_role) {
                    target.send_transport = *enabled;
                }
            }
            MidiClockBody::PllBandwidth { value } => {
                if let Some(target) = pick_target(&mut master, &mut slave, last_role) {
                    target.pll_bandwidth = (*value as f32).clamp(0.01, 1.0);
                }
            }
            MidiClockBody::OffsetMs { value } => {
                if let Some(target) = pick_target(&mut master, &mut slave, last_role) {
                    target.offset_ms = *value as f32;
                }
            }
        }
    }
    let mut out = Vec::new();
    if let Some(m) = master {
        out.push(m);
    }
    if let Some(s) = slave {
        out.push(s);
    }
    out
}

fn pick_target<'a>(
    master: &'a mut Option<MidiClockSessionConfig>,
    slave: &'a mut Option<MidiClockSessionConfig>,
    last_role: Option<MidiClockRole>,
) -> Option<&'a mut MidiClockSessionConfig> {
    match last_role {
        Some(MidiClockRole::Master) => master.as_mut(),
        Some(MidiClockRole::Slave) => slave.as_mut(),
        None => master.as_mut().or(slave.as_mut()),
    }
}

fn collect_voice_buses(prog: &Program) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for stmt in &prog.statements {
        if let Stmt::VoiceDecl { name, bus, .. } = stmt {
            map.insert(name.clone(), bus.clone());
        }
    }
    map
}

fn validate_midi_flow(input: &str, target: &str, route: &BusRoute) -> Result<(), FromProgramError> {
    let wiring = TypedBus::Series {
        left: Box::new(TypedBus::Sink {
            name: format!("input:{input}"),
            kind: PortKind::Midi,
        }),
        right: Box::new(route.wiring.clone()),
    };
    wiring
        .type_check()
        .map_err(|cause| FromProgramError::BusType {
            input: input.to_owned(),
            target: target.to_owned(),
            cause,
        })
}

fn validate_bus_wiring(
    prog: &Program,
    buses: &HashMap<String, BusRoute>,
    voice_buses: &HashMap<String, String>,
) -> Result<(), FromProgramError> {
    for stmt in &prog.statements {
        match stmt {
            Stmt::VoiceDecl { name, bus, .. } => {
                if let Some(route) = buses.get(bus) {
                    validate_midi_flow(name, bus, route)?;
                }
            }
            Stmt::RouteDecl {
                source,
                target: neume_dsl::ast::RouteTarget::Bus { name },
                ..
            } => {
                let bus = voice_buses.get(name).map_or(name.as_str(), String::as_str);
                if let Some(route) = buses.get(bus) {
                    if route.has_pattern_transforms {
                        return Err(FromProgramError::LiveBusTransform {
                            input: source.clone(),
                            bus: bus.to_owned(),
                        });
                    }
                    validate_midi_flow(source, name, route)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn resolve_route(bus_name: &str, registry: &HashMap<String, BusRoute>) -> BusRoute {
    if let Some(route) = registry.get(bus_name) {
        return route.clone();
    }
    // Auto-created buses (a voice references an undeclared bus name)
    // route to `synth:default#<bus>` on channel 0. The bus-name
    // suffix keeps two undeclared buses with the same default
    // preset on distinct tracks. To opt in to GM drum dispatch,
    // declare the bus explicitly: `bus drums : synth 'default' @
    // ch=10`.
    BusRoute::sink(synth_output_for(bus_name, "default"), PortKind::Synth)
}

fn default_synth_route() -> BusRoute {
    BusRoute::sink("synth:default".to_owned(), PortKind::Synth)
}

/// Normalize DSL-qualified device profile names to registry keys.
///
/// Declarations use `vendor.model` identifiers while the directory
/// loader derives `vendor/model` keys from paths. Quoted bus targets
/// accept either spelling.
fn normalize_device_profile(name: &str) -> String {
    name.replace('.', "/")
}

/// Return the string value of attribute `key` on a device declaration.
/// `String` and `Bare` shapes both reduce to a string; `Integer` /
/// `Float` are ignored (the device's `midi` attribute is always a port
/// name).
fn device_attr_string(attrs: &[neume_dsl::ast::AttrEntry], key: &str) -> Option<String> {
    attrs.iter().find_map(|a| {
        if a.key != key {
            return None;
        }
        match &a.value {
            neume_dsl::ast::AttrValue::String(s) | neume_dsl::ast::AttrValue::Bare(s) => {
                Some(s.clone())
            }
            _ => None,
        }
    })
}

/// Return a `1..=16` channel filter from a device declaration's
/// `channel` attribute. Returns `None` when the attribute is absent or
/// out of range.
fn device_attr_u8(attrs: &[neume_dsl::ast::AttrEntry], key: &str) -> Option<u8> {
    attrs.iter().find_map(|a| {
        if a.key != key {
            return None;
        }
        match &a.value {
            neume_dsl::ast::AttrValue::Integer(n) if (1..=16).contains(n) => Some(*n as u8),
            _ => None,
        }
    })
}

/// Walk every `bus X : synth 'NAME'` declaration and reject at load
/// time if `NAME` is not in [`neume_synth::presets::names`]. Empty
/// preset (`bus X : synth`) is allowed and resolves to `default`.
fn validate_synth_presets(prog: &Program) -> Result<(), FromProgramError> {
    for stmt in &prog.statements {
        let Stmt::BusDecl { name, body, .. } = stmt else {
            continue;
        };
        let BusBody::Target(t) = body else { continue };
        if !matches!(t.kind, PortKind::Synth) {
            continue;
        }
        if t.value.is_empty() {
            continue;
        }
        if neume_synth::presets::lookup(&t.value).is_none() {
            let mut available = neume_synth::presets::names().to_vec();
            available.sort_unstable();
            return Err(FromProgramError::UnknownPreset {
                bus: name.clone(),
                preset: t.value.clone(),
                available: available.join(", "),
            });
        }
    }
    Ok(())
}

/// Build the `synth:<preset>#<bus>` output string for a tonal bus.
///
/// Empty preset selects `default`. The bus name is included as a
/// `#<bus>` suffix so two buses that share a preset (`bus pad : synth
/// 'pluck'` and `bus stab : synth 'pluck'`) still route to distinct
/// tracks. Without the suffix `find_track_for_output` would funnel
/// every `synth:pluck` event onto the first matching track and the
/// other buses would lose their notes while the winning host
/// processed two voicings into one synth instance.
fn synth_output_for(bus_name: &str, preset: &str) -> String {
    let resolved = if preset.is_empty() { "default" } else { preset };
    format!("synth:{resolved}#{bus_name}")
}

fn ceil_cycle(ticks: Ticks, cycle_ticks: Ticks) -> Ticks {
    let cycle_ticks = cycle_ticks.max(1);
    let cycles = (ticks + cycle_ticks - 1) / cycle_ticks;
    cycles * cycle_ticks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_drum_kit_selects_a_different_sound_in_the_live_renderer() {
        use crate::runtime::{RuntimeOptions, render_offline};

        fn render(kit: &str) -> Vec<f32> {
            let score = format!(
                "percussion hybrid = {kit}\nvoice groove on hybrid = \"bd ~ bd ~\"\nsection 'A' bars 0..1 voices [groove]\n"
            );
            let program = neume_dsl::parse(&score).unwrap();
            let mut session = from_program(&program, "kit").unwrap();
            assert_eq!(session.tracks.len(), 1);
            assert_eq!(session.tracks[0].midi_channel, DRUM_CHANNEL);
            let plugins = crate::live_plugins::from_program(&program, &mut session);
            assert!(plugins.instruments[0].is_some());
            assert!(plugins.diagnostics.is_empty(), "{:?}", plugins.diagnostics);
            render_offline(
                session,
                plugins,
                &RuntimeOptions::default(),
                16_000,
                128,
                8_192,
            )
            .unwrap()
        }

        let default = render("kit :default");
        let custom = render("kit { bd: :kick808_bus }");
        assert!(custom.iter().any(|sample| sample.abs() > 0.001));
        assert!(
            default != custom,
            "the mapped kick changes the rendered audio"
        );
    }

    #[test]
    fn application_can_inject_its_package_aware_scheduler() {
        let program =
            neume_dsl::parse("bus synth : synth 'default'\nvoice lead on synth = \"60\"\n")
                .expect("fixture parses");
        let called = std::cell::Cell::new(false);
        let session = from_program_with_scheduler(&program, "injected", |program| {
            called.set(true);
            neume_dsl::schedule(program)
        })
        .expect("injected scheduler builds a session");

        assert!(called.get());
        assert_eq!(session.name, "injected");
        assert_eq!(session.tracks.len(), 1);
    }

    #[test]
    fn osc_bus_honors_host_and_port_attributes() {
        let src = concat!(
            "@bpm 120\n",
            "bus osc_out @ host='10.0.0.5', port=9001 : osc '/note'\n",
            "voice ctrl on osc_out = \"60\"\n",
            "section 'A' bars 0..4 voices [ctrl]\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        let track = sess
            .tracks
            .iter()
            .find(|t| t.name == "ctrl")
            .expect("ctrl track");
        assert_eq!(track.output, "osc:10.0.0.5:9001/note");
    }

    #[test]
    fn section_produces_arrangement_entry_with_one_shot_clip() {
        let src = concat!(
            "@bpm 124\n",
            "voice kick on drums = \"bd ~ bd ~\"\n",
            "section 'A' bars 0..16 voices [kick]\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.arrangement.len(), 1);
        assert_eq!(s.arrangement[0].name, "A");
        assert_eq!(s.arrangement[0].start_bar, 0);
        assert_eq!(s.arrangement[0].end_bar, 16);
        let clip = s.clip(0, s.arrangement[0].scene_index).unwrap();
        match clip {
            Clip::Midi { loop_ticks, .. } => assert_eq!(*loop_ticks, None),
            Clip::Audio { .. } => panic!("expected MIDI clip, got Audio"),
            Clip::Automation { .. } => panic!("expected MIDI clip, got Automation"),
        }
    }

    #[test]
    fn meter_declaration_reaches_the_session() {
        // `@meter` must land on `Session::meter` so the launch grid and
        // arrangement scheduler quantize on the real bar. A 3/4 bar is
        // three quarter-beats: 1440 ticks at PPQ 480.
        let src = concat!(
            "@meter 3/4\n",
            "voice kick on drums = \"bd ~ bd\"\n",
            "section 'A' bars 0..4 voices [kick]\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.meter, neume_core::ticks::Meter::new(3, 4));
        assert_eq!(s.bar_ticks(480), 1440);
    }

    #[test]
    fn additive_cycle_reaches_session_and_default_loop_length() {
        use neume_core::ticks::EIGHTH;

        let prog = neume_dsl::parse("@meter 2+2+3/8\nvoice k on drums = \"bd\"\n").unwrap();
        let session = from_program(&prog, "additive").unwrap();
        assert_eq!(session.cycle.groups(), &[2, 2, 3]);
        assert_eq!(session.bar_ticks(480), 7 * EIGHTH);
        assert_eq!(session.default_loop_ticks, 7 * EIGHTH);
    }

    #[test]
    fn rhythm_recipe_cycle_reaches_live_session() {
        use neume_core::StrokeClass;

        let prog =
            neume_dsl::parse("@cycle hindustani_teental\nvoice tabla on drums = \"bd\"\n").unwrap();
        let session = from_program(&prog, "teental").unwrap();
        assert_eq!(session.cycle.groups(), &[4, 4, 4, 4]);
        assert_eq!(session.cycle.group_labels()[2], StrokeClass::Khali);
    }

    #[test]
    fn absent_meter_defaults_to_four_four() {
        let src = concat!(
            "voice kick on drums = \"bd ~ bd ~\"\n",
            "loop 'jam' voices [kick]\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.meter, neume_core::ticks::Meter::standard());
        assert_eq!(s.bar_ticks(480), neume_core::ticks::BAR);
    }

    #[test]
    fn tuning_declaration_reaches_the_session() {
        let prog = neume_dsl::parse(concat!(
            "@tuning '24edo'\n",
            "voice lead on keys = \"60 62 64 65\"\n",
        ))
        .unwrap();
        let session = from_program(&prog, "test").unwrap();
        assert_eq!(session.tuning.as_deref(), Some("24edo"));
    }

    #[test]
    fn loop_produces_scene_with_looping_clip() {
        let src = concat!(
            "voice kick on drums = \"bd ~ bd ~\"\n",
            "loop 'jam' voices [kick]\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert!(s.arrangement.is_empty(), "no sections, no arrangement");
        assert_eq!(s.scene_count(), 1);
        assert_eq!(s.scenes[0].name, "jam");
        let clip = s.clip(0, 0).unwrap();
        match clip {
            Clip::Midi { loop_ticks, .. } => assert!(loop_ticks.is_some()),
            Clip::Audio { .. } => panic!("expected MIDI clip, got Audio"),
            Clip::Automation { .. } => panic!("expected MIDI clip, got Automation"),
        }
    }

    #[test]
    fn audition_mode_synthesises_default_loop_when_no_sections_or_loops() {
        let src = "voice kick on drums = \"bd ~ bd ~\"\n";
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert!(s.arrangement.is_empty());
        assert_eq!(s.scene_count(), 1);
        assert_eq!(s.scenes[0].name, "default");
        let clip = s.clip(0, 0).unwrap();
        match clip {
            Clip::Midi { loop_ticks, .. } => assert!(loop_ticks.is_some()),
            Clip::Audio { .. } => panic!("expected MIDI clip, got Audio"),
            Clip::Automation { .. } => panic!("expected MIDI clip, got Automation"),
        }
    }

    #[test]
    fn voices_all_places_clip_in_every_named_voice() {
        let src = concat!(
            "voice kick on drums = \"bd ~ bd ~\"\n",
            "voice hat  on drums = \"hh*8\"\n",
            "section 'main' bars 0..16 voices all\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.arrangement.len(), 1);
        assert_eq!(s.arrangement[0].name, "main");
        assert!(s.clip(0, s.arrangement[0].scene_index).is_some());
        assert!(s.clip(1, s.arrangement[0].scene_index).is_some());
    }

    #[test]
    fn multiple_sections_produce_one_arrangement_entry_each() {
        let src = concat!(
            "voice kick on drums = \"bd ~ bd ~\"\n",
            "section 'A' bars 0..16  voices [kick]\n",
            "section 'B' bars 16..32 voices [kick]\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.arrangement.len(), 2);
        assert_eq!(s.arrangement[0].name, "A");
        assert_eq!(s.arrangement[0].start_bar, 0);
        assert_eq!(s.arrangement[0].end_bar, 16);
        assert_eq!(s.arrangement[1].name, "B");
        assert_eq!(s.arrangement[1].start_bar, 16);
        assert_eq!(s.arrangement[1].end_bar, 32);
    }

    #[test]
    fn mixed_sections_and_loops_keep_both() {
        let src = concat!(
            "voice kick on drums = \"bd ~ bd ~\"\n",
            "section 'A' bars 0..16 voices [kick]\n",
            "loop 'jam' voices [kick]\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.arrangement.len(), 1);
        // 2 scenes: 'A' (arrangement) and 'jam' (loop).
        assert_eq!(s.scene_count(), 2);
        let jam_idx = s.scenes.iter().position(|sc| sc.name == "jam").unwrap();
        match s.clip(0, jam_idx).unwrap() {
            Clip::Midi { loop_ticks, .. } => assert!(loop_ticks.is_some()),
            Clip::Audio { .. } => panic!("expected MIDI clip, got Audio"),
            Clip::Automation { .. } => panic!("expected MIDI clip, got Automation"),
        }
    }

    #[test]
    fn auto_created_bus_routes_to_synth_default_on_channel_zero() {
        // The percussion-name magic is gone: any auto-created bus
        // (a voice references an undeclared bus name) routes to
        // `synth:default#drums` on channel 0; the bus-name suffix
        // keeps every auto-created bus on a distinct route. Drum
        // dispatch is opted in by declaring `bus drums : synth
        // 'default' @ ch=10`.
        let src = "voice kick on drums = \"bd ~ bd ~\"\n";
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.output, "synth:default#drums");
        assert_eq!(t.midi_channel, 0);
    }

    #[test]
    fn melodic_bus_without_decl_routes_to_synth_channel_1() {
        let src = "voice lead on keys = \"60 62 64 65\"\n";
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.output, "synth:default#keys");
        assert_eq!(t.midi_channel, 0);
    }

    #[test]
    fn midi_bus_decl_routes_to_external_port() {
        // No more name-based channel inference: midi buses default
        // to channel 0; the user opts in to GM drum dispatch via
        // `@ ch=10`.
        let src = concat!(
            "bus drums @ ch=10 : midi 'IAC'\n",
            "voice kick on drums = \"bd ~\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.output, "midi:IAC");
        assert_eq!(t.midi_channel, 9);
    }

    #[test]
    fn unknown_synth_preset_is_rejected_at_load_time() {
        let src = concat!(
            "bus pad : synth 'nonexistent_preset'\n",
            "voice lead on pad = \"60\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let err = from_program(&prog, "test").unwrap_err();
        match err {
            FromProgramError::UnknownPreset {
                bus,
                preset,
                available,
            } => {
                assert_eq!(bus, "pad");
                assert_eq!(preset, "nonexistent_preset");
                assert!(available.contains("default"));
                assert!(available.contains("piano"));
            }
            other => panic!("expected UnknownPreset, got {other:?}"),
        }
    }

    #[test]
    fn drums_preset_name_is_rejected_at_load_time() {
        // Issue 9: there is no `'drums'` preset. Users must declare
        // `bus drums : synth 'default' @ ch=10` instead.
        let src = "bus drums : synth 'drums'\n";
        let prog = neume_dsl::parse(src).unwrap();
        let err = from_program(&prog, "test").unwrap_err();
        assert!(matches!(err, FromProgramError::UnknownPreset { .. }));
    }

    #[test]
    fn explicit_drum_bus_declaration_routes_to_channel_nine() {
        // The blessed shape for GM drum dispatch: explicit `@ ch=10`.
        let src = concat!(
            "bus drums @ ch=10 : synth 'default'\n",
            "voice kick on drums = \"bd ~\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.output, "synth:default#drums");
        assert_eq!(t.midi_channel, 9);
    }

    #[test]
    fn ch_attribute_overrides_inferred_channel() {
        let src = concat!(
            "bus piano @ ch=3 : midi 'IAC'\n",
            "voice lead on piano = \"60 62 64 65\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.midi_channel, 2);
    }

    #[test]
    fn bus_target_synth_preset_routes_to_synth_preset() {
        let src = concat!(
            "bus piano : synth 'epiano'\n",
            "voice lead on piano = \"60 62\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.tracks[0].output, "synth:epiano#piano");
    }

    #[test]
    fn bus_target_midi_routes_to_midi_port() {
        let src = concat!("bus out : midi 'IAC'\n", "voice lead on out = \"60 62\"\n",);
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.tracks[0].output, "midi:IAC");
    }

    #[test]
    fn bus_target_osc_routes_to_osc_address() {
        // The osc route carries the remote endpoint (the loopback
        // default here) plus the normalized address so the runtime can
        // open one sink per remote and the engine forward notes to the
        // right OSC address.
        let src = concat!("bus sc : osc '/synth'\n", "voice lead on sc = \"60 62\"\n",);
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.tracks[0].output, "osc:127.0.0.1:57110/synth");
    }

    #[test]
    fn bus_target_device_is_retained_for_runtime_resolution() {
        let src = concat!(
            "bus dt : device 'elektron.digitakt_ii'\n",
            "voice lead on dt = \"60 62\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let session = from_program(&prog, "test").expect("device route");
        assert_eq!(session.tracks[0].output, "device:elektron/digitakt_ii");
    }

    #[test]
    fn bus_target_cv_is_rejected() {
        // A `cv` bus has no runtime sink, so lifting it is a typed error
        // rather than a silent dead-drop.
        let src = concat!(
            "bus modular : cv pin1\n",
            "voice lead on modular = \"60 62\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let err = from_program(&prog, "test").expect_err("cv bus must be rejected");
        assert!(matches!(
            err,
            FromProgramError::UnroutableTarget { family, .. } if family == "cv"
        ));
    }

    #[test]
    fn bus_projection_inherits_target_route() {
        let src = concat!(
            "bus a : synth 'piano'\n",
            "bus b = a\n",
            "voice v on b = \"60\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.tracks[0].output, "synth:piano#a");
    }

    #[test]
    fn bus_projection_humanizes_the_real_example_with_schedule_and_session_parity() {
        let source = include_str!("../../../examples/small/bus/bus_projection.neu");
        let explicit = r#"@bpm 120
bus drums @ ch=10 : synth 'default'
voice kick on drums = "bd ~ bd ~" |> humanize(4, 3)
section 'A' bars 0..4 voices [kick]
"#;
        let program = neume_dsl::parse(source).unwrap();
        let expected = neume_dsl::schedule(&neume_dsl::parse(explicit).unwrap()).unwrap();
        let scheduled = neume_dsl::schedule_traced(&program).unwrap();
        assert_eq!(scheduled.schedule.voices["kick"], expected.voices["kick"]);
        assert_eq!(
            scheduled.trace.transform_applications[0].transform,
            "humanize"
        );
        assert!(
            scheduled.schedule.voices["kick"]
                .events()
                .iter()
                .all(|event| event.channel() == 9)
        );
        let session = from_program(&program, "projection").unwrap();
        assert_eq!(session.tracks[0].output, "synth:default#drums");
        assert_eq!(session.tracks[0].midi_channel, 9);
        assert_eq!(
            session,
            from_program(&neume_dsl::parse(explicit).unwrap(), "projection").unwrap()
        );
    }

    #[test]
    fn audio_projection_matches_an_explicit_insert_chain_in_the_offline_mixer() {
        use crate::runtime::{RuntimeOptions, render_offline};

        let base = "@bpm 120\nbus keys : synth 'piano'\n";
        let projection = format!(
            "{base}bus timing_bus = keys |> humanize(4, 3)\nbus effects_bus = timing_bus |> compressor(ratio=4) |> limiter\nbus wet_bus = effects_bus\nvoice lead on wet_bus = \"60 64 67 72\"\nsection 'A' bars 0..1 voices [lead]\n"
        );
        let explicit = format!(
            "{base}voice lead on keys = \"60 64 67 72\" |> humanize(4, 3)\nsection 'A' bars 0..1 voices [lead]\nfx lead : compressor ratio=4\nfx lead : limiter\n"
        );
        let dry = format!(
            "{base}voice lead on keys = \"60 64 67 72\" |> humanize(4, 3)\nsection 'A' bars 0..1 voices [lead]\n"
        );
        let prepare = |source: &str| {
            let program = neume_dsl::parse(source).unwrap();
            let mut session = from_program(&program, "projection").unwrap();
            let plugins = crate::live_plugins::from_program(&program, &mut session);
            assert!(plugins.diagnostics.is_empty(), "{:?}", plugins.diagnostics);
            (session, plugins)
        };
        let (projected, projected_plugins) = prepare(&projection);
        let (expected, expected_plugins) = prepare(&explicit);
        let (dry, dry_plugins) = prepare(&dry);
        assert_eq!(projected.tracks[0].output, "synth:piano#effects_bus");
        assert_eq!(
            projected_plugins.plugin_instances[0].bus_name,
            "effects_bus"
        );
        assert_eq!(projected.tracks[0].effects, expected.tracks[0].effects);
        assert_eq!(projected.tracks[0].effects.len(), 2);
        let options = RuntimeOptions {
            auto_start_arrangement: true,
            ..RuntimeOptions::default()
        };
        let render = |session, plugins| {
            render_offline(session, plugins, &options, 16_000, 128, 8_192).unwrap()
        };
        let actual_samples = render(projected, projected_plugins);
        assert!(actual_samples.iter().any(|sample| sample.abs() > 1e-4));
        assert_eq!(actual_samples, render(expected, expected_plugins));
        assert_ne!(actual_samples, render(dry, dry_plugins));
    }

    #[test]
    fn computed_bus_errors_are_reported_before_any_voice_uses_the_route() {
        for (expression, detail) in [
            ("unknown |> humanize(4, 3)", "must be declared before"),
            ("keys |> nonsuch()", "unknown pattern transform"),
            ("keys |> limiter(unknown=1)", "has no parameter"),
            (
                "keys |> limiter |> humanize(4, 3)",
                "must precede audio inserts",
            ),
            (
                "midi_out |> compressor(ratio=4)",
                "needs a synth or plugin bus",
            ),
        ] {
            let program = neume_dsl::parse(&format!(
                "bus keys : synth 'piano'\nbus midi_out : midi 'Keys'\nbus test = {expression}\n"
            ))
            .unwrap();
            let error = from_program(&program, "bad route").unwrap_err();
            assert!(
                matches!(error, FromProgramError::Schedule(ScheduleError::BusProjection(ref failure)) if failure.detail.contains(detail)),
                "{error}"
            );
        }
    }

    #[test]
    fn raw_input_cannot_bypass_scheduled_pattern_transforms() {
        let program = neume_dsl::parse(concat!(
            "bus keys : synth 'piano'\n",
            "bus timing_bus = keys |> humanize(4, 3)\n",
            "voice lead on timing_bus = \"60\"\n",
            "input keyboard : midi 'Keyboard'\n",
            "route keyboard -> lead\n",
        ))
        .unwrap();
        let error = from_program(&program, "raw input").unwrap_err();
        assert!(
            matches!(error, FromProgramError::LiveBusTransform { input, bus } if input == "keyboard" && bus == "timing_bus")
        );
    }

    #[test]
    fn unknown_bus_falls_back_to_default_synth() {
        let src = "voice v on missing = \"60\"\n";
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.tracks[0].output, "synth:default#missing");
    }

    #[test]
    fn two_buses_sharing_a_preset_get_distinct_outputs() {
        // Two buses on the same `synth 'pluck'` preset must produce
        // distinct route strings so the audio thread's
        // find_track_for_output returns each bus's own host.
        // Without the `#<bus>` suffix every event funnelled onto
        // the first matching track and the other host went silent.
        let src = concat!(
            "bus pad  : synth 'pluck'\n",
            "bus stab : synth 'pluck'\n",
            "voice p on pad  = \"60\"\n",
            "voice s on stab = \"72\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let session = from_program(&prog, "test").unwrap();
        let pad = session.tracks.iter().find(|t| t.name == "p").unwrap();
        let stab = session.tracks.iter().find(|t| t.name == "s").unwrap();
        assert_eq!(pad.output, "synth:pluck#pad");
        assert_eq!(stab.output, "synth:pluck#stab");
        assert_ne!(pad.output, stab.output);
    }

    #[test]
    fn modulations_propagate_to_session() {
        let src = concat!(
            "voice lead on keys = \"60\"\n",
            "mod lfo1 = lfo freq=2.0 shape=sine depth=0.5\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let s = from_program(&prog, "test").unwrap();
        assert_eq!(s.modulations.len(), 1);
        assert!(s.modulations.contains_key("lfo1"));
    }

    #[test]
    fn automation_voice_produces_automation_clip() {
        let src = concat!(
            "bus s : synth 'lead'\n",
            "voice v on s = automate :linear from 0 to 127 over 4 bars\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        // audition mode creates a single 'default' scene at index 0.
        let clip = sess.clip(0, 0).expect("automation clip in default scene");
        assert!(
            matches!(clip, Clip::Automation { .. }),
            "expected Automation clip, got {clip:?}"
        );
    }

    #[test]
    fn midi_input_into_audio_is_type_error() {
        let src = concat!(
            "bus monitor : synth 'default'\n",
            "bus speakers : audio 'main'\n",
            "voice lead on monitor = \"60\"\n",
            "input keys : midi 'Controller'\n",
            "route keys -> speakers\n",
        );
        let prog = neume_dsl::parse(src).expect("parse");
        let err = from_program(&prog, "test").expect_err("MIDI cannot feed raw audio");
        assert!(matches!(
            err,
            FromProgramError::BusType {
                input,
                target,
                cause: neume_bus::TypeError::SeriesMismatch {
                    upstream: PortKind::Midi,
                    downstream: PortKind::Audio,
                },
            } if input == "keys" && target == "speakers"
        ));
    }

    #[test]
    fn cue_triggers_propagate_to_session() {
        let src = concat!(
            "voice v on s = \"60\"\n",
            "cue 'verse' = \"60\"\n",
            "on cue 'verse' : \"60\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        assert!(sess.cue_triggers.contains_key("verse"));
        assert!(sess.cues.contains_key("verse"));
    }

    #[test]
    fn section_intensity_propagates() {
        let src = concat!(
            "voice v on s = \"60\"\n",
            "section 'A' bars 0..16 voices [v] intensity 0.5\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        let sect = &sess.arrangement[0];
        assert_eq!(sect.intensity, Some(0.5));
    }

    #[test]
    fn improv_kernel_lifts_into_session_kernels() {
        let src = concat!(
            "voice lead on keys = \"60\"\n",
            "improv kernel motivic on lead seed 7 where\n",
            "    handler\n",
            "        tick() -> 60\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        assert_eq!(sess.kernels.len(), 1, "one improv decl -> one kernel");
        let k = &sess.kernels[0];
        assert_eq!(k.kind, "motivic");
        assert_eq!(k.voices, vec!["lead".to_string()]);
    }

    #[test]
    fn improv_kernel_with_no_handlers_still_lifts() {
        let src = concat!(
            "voice lead on keys = \"60\"\n",
            "improv kernel motivic on lead seed 7 where\n",
            "    state phase = 0\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        assert_eq!(sess.kernels.len(), 1);
    }

    #[test]
    fn live_solve_voice_registers_stream_and_solver_cue() {
        let src = concat!(
            "voice alto on strings = solve { ",
            "slots 4 of '?'; where [all_different]; plan lex; seed 7 ",
            "} live horizon 1 bar\n",
            "on cue 'darker' : steer alto post(max_pitch(64))\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();

        assert_eq!(sess.anytime_solvers.len(), 1);
        assert_eq!(sess.anytime_solvers[0].voice(), "alto");
        assert_eq!(
            sess.anytime_solvers[0].destination(),
            "synth:default#strings"
        );
        assert_eq!(sess.solver_cues["darker"].len(), 1);
        assert_eq!(sess.solver_cues["darker"][0].voice(), "alto");
        // The live stream is the sole source for this voice; a finite
        // schedule-time incumbent must not be duplicated into its slot.
        assert!(sess.clip(0, 0).is_none());
    }

    #[test]
    fn group_decl_materialises_in_session() {
        let src = concat!(
            "voice kick on drums = \"bd ~\"\n",
            "voice snare on drums = \"~ sn\"\n",
            "group drums { kick snare } volume -3\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        assert_eq!(sess.groups.len(), 1);
        let g = &sess.groups[0];
        assert_eq!(g.name, "drums");
        assert_eq!(g.members, vec!["kick".to_owned(), "snare".to_owned()]);
        assert!(!g.submix);
        assert!((g.volume_db - -3.0).abs() < 1e-6);
    }

    #[test]
    fn submix_group_keyword_round_trips() {
        let src = concat!(
            "voice a on s = \"60\"\n",
            "voice b on s = \"62\"\n",
            "group bus submix { a b } pan 0.5\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        assert!(sess.groups[0].submix);
        assert!((sess.groups[0].pan - 0.5).abs() < 1e-6);
    }

    #[test]
    fn circular_group_reports_from_program_error() {
        // `a` lists `b`, `b` lists `a`: the resolver must reject
        // this with `FromProgramError::CircularGroup`. Both groups
        // are declared at the top level so the rest of the program
        // still loads.
        let src = concat!(
            "voice v on s = \"60\"\n",
            "group a { b }\n",
            "group b { a }\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let err = from_program(&prog, "test").expect_err("cycle must error");
        assert!(
            matches!(err, FromProgramError::CircularGroup(_)),
            "wrong error: {err:?}"
        );
    }

    #[test]
    fn send_route_from_track_becomes_send_slot() {
        let src = concat!(
            "voice v on s = \"60\"\n",
            "send room : reverb decay=1.8\n",
            "send v -> room amount=-12\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        // Track `v` should now carry one send slot pointing at the
        // `room` return.
        let v = sess.tracks.iter().find(|t| t.name == "v").unwrap();
        assert_eq!(v.sends.len(), 1, "send slot missing");
        let room_idx = sess
            .tracks
            .iter()
            .position(|t| t.name == "room")
            .expect("room return materialised");
        assert_eq!(v.sends[0].target, room_idx);
        assert!((v.sends[0].amount_db - -12.0).abs() < 1e-3);
    }

    #[test]
    fn fx_decl_lifts_into_track_effects() {
        let src = concat!("voice v on s = \"60\"\n", "fx v : saturator drive=12\n",);
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        let v = sess.tracks.iter().find(|t| t.name == "v").unwrap();
        assert_eq!(v.effects.len(), 1, "insert slot missing");
        match &v.effects[0].kind {
            EffectKind::Saturator(p) => {
                assert!((p.drive_db - 12.0).abs() < 1e-6);
            }
            other => panic!("expected saturator, got {other:?}"),
        }
    }

    #[test]
    fn two_fx_decls_append_in_source_order() {
        let src = concat!(
            "voice v on s = \"60\"\n",
            "fx v : eq band3_gain_db=-6\n",
            "fx v : saturator drive=9\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        let v = sess.tracks.iter().find(|t| t.name == "v").unwrap();
        assert_eq!(v.effects.len(), 2);
        assert!(matches!(v.effects[0].kind, EffectKind::Eq(_)));
        assert!(matches!(v.effects[1].kind, EffectKind::Saturator(_)));
    }

    #[test]
    fn fx_decl_unknown_kind_is_rejected() {
        let src = concat!("voice v on s = \"60\"\n", "fx v : wobblizer amount=3\n",);
        let prog = neume_dsl::parse(src).unwrap();
        let err = from_program(&prog, "test").expect_err("unknown fx kind must error");
        assert!(
            matches!(err, FromProgramError::FxEffect { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn fx_decl_unknown_track_is_rejected() {
        let src = concat!("voice v on s = \"60\"\n", "fx ghost : reverb decay=2\n",);
        let prog = neume_dsl::parse(src).unwrap();
        let err = from_program(&prog, "test").expect_err("unknown fx track must error");
        assert!(
            matches!(&err, FromProgramError::UnknownFxTrack { track } if track == "ghost"),
            "got {err:?}"
        );
    }

    #[test]
    fn send_route_from_submix_group_becomes_group_send() {
        let src = concat!(
            "voice a on s = \"60\"\n",
            "voice b on s = \"62\"\n",
            "group bus submix { a b }\n",
            "send room : reverb decay=1.0\n",
            "send bus -> room amount=-6\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        let g = &sess.groups[0];
        assert_eq!(g.sends.len(), 1);
        assert_eq!(g.sends[0].return_name, "room");
        assert!((g.sends[0].amount_db - -6.0).abs() < 1e-3);
    }

    #[test]
    fn input_and_route_decls_propagate_to_session() {
        let src = concat!(
            "voice lead on keys = \"60\"\n",
            "input keys : midi 'IAC' channel 1\n",
            "input pads : midi 'Push'\n",
            "route keys -> lead\n",
            "route keys cc 1 -> lead.'Filter'\n",
            "route pads cc 113 -> command 'play'\n",
            "route pads note 36 channel 16 -> scene 0\n",
            "route pads note 36..48 -> launch track 'kick' scene 0\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sess = from_program(&prog, "test").unwrap();
        assert_eq!(sess.inputs.len(), 2);
        assert_eq!(sess.inputs[0].name, "keys");
        assert_eq!(sess.inputs[0].port, "IAC");
        assert_eq!(sess.inputs[0].channel, Some(1));
        assert_eq!(sess.inputs[0].profile, None);
        assert_eq!(sess.inputs[1].channel, None);
        assert_eq!(sess.routes.len(), 5);
        assert!(matches!(
            sess.routes[0].target,
            neume_dsl::ast::RouteTarget::Bus { .. }
        ));
        assert!(matches!(
            sess.routes[2].target,
            neume_dsl::ast::RouteTarget::Command { .. }
        ));
    }

    #[test]
    fn device_decl_with_midi_attr_becomes_an_input_source() {
        // A `device <name> = profile { midi: '...', channel: N }`
        // declaration is lifted as an `InputSource` so routes can
        // name the device on their source side. The route's source
        // resolves to the same port + channel the device profile
        // already carries; the parallel `input` keyword is reserved
        // for ad-hoc ports that lack a device profile.
        let src = concat!(
            "voice lead on keys = \"60\"\n",
            "device octatrack = elektron.octatrack { midi='IAC Driver Bus 1', channel=5 }\n",
            "route octatrack -> lead\n",
        );
        let prog = neume_dsl::parse(src).expect("parse");
        let sess = from_program(&prog, "test").expect("from_program");
        assert_eq!(sess.inputs.len(), 1);
        assert_eq!(sess.inputs[0].name, "octatrack");
        assert_eq!(sess.inputs[0].port, "IAC Driver Bus 1");
        assert_eq!(sess.inputs[0].channel, Some(5));
        assert_eq!(
            sess.inputs[0].profile.as_deref(),
            Some("elektron/octatrack")
        );
        assert_eq!(sess.devices[0].name, "octatrack");
        assert_eq!(sess.devices[0].profile, "elektron/octatrack");
        assert_eq!(sess.routes.len(), 1);
        assert_eq!(sess.routes[0].source, "octatrack");
        assert!(matches!(
            sess.routes[0].target,
            neume_dsl::ast::RouteTarget::Bus { .. }
        ));
    }

    #[test]
    fn device_without_midi_attr_does_not_become_input_source() {
        // Devices that don't carry a `midi` attribute (e.g. a CV /
        // OSC bus) are not turned into MIDI input sources. The route
        // still parses, but the runtime will simply have no events
        // routed to it.
        let src = concat!(
            "voice v on s = \"60\"\n",
            "device cv1 = generic.cv { cv='usb-cv0' }\n",
        );
        let prog = neume_dsl::parse(src).expect("parse");
        let sess = from_program(&prog, "test").expect("from_program");
        assert!(sess.inputs.is_empty());
        assert_eq!(sess.devices.len(), 1);
        assert_eq!(sess.devices[0].profile, "generic/cv");
    }

    #[test]
    fn routed_device_without_overrides_becomes_profile_input() {
        let src = concat!(
            "voice lead on keys = \"60\"\n",
            "device keys = novation.launchpad_pro_mk3 {}\n",
            "route keys -> lead\n",
        );
        let prog = neume_dsl::parse(src).expect("parse");
        let session = from_program(&prog, "test").expect("from_program");
        assert_eq!(session.inputs.len(), 1);
        assert_eq!(session.inputs[0].port, "");
        assert_eq!(
            session.inputs[0].profile.as_deref(),
            Some("novation/launchpad_pro_mk3")
        );
    }

    #[test]
    fn section_theory_override_round_trips_through_schedule() {
        // Use a bareword recipe so the AST stores it as an identifier
        // (the scheduler unparses identifier/string/qualified-ident
        // recipes; numeric-prefixed bareword recipes like `12tet` parse
        // as a separate token and surface as an empty recipe name).
        let src = concat!(
            "voice v on s = \"60\"\n",
            "section 'B' bars 0..8 voices [v] theory pitch : edo12\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let sched = neume_dsl::schedule(&prog).unwrap();
        let plan = sched
            .sections
            .iter()
            .find(|p| p.name == "B")
            .expect("section B in schedule");
        let theory = plan.theory_override.as_ref().expect("theory override");
        assert_eq!(theory.0, "pitch");
        assert_eq!(theory.1, "edo12");
        // The Session arrangement entry still records the section.
        let sess = from_program(&prog, "test").unwrap();
        assert!(sess.arrangement.iter().any(|a| a.name == "B"));
    }
}
