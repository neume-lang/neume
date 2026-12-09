//! Plugin-instrument host sidecar for the live runtime.
//!
//! The live [`crate::Session`] is a serializable snapshot; instantiated
//! plugin hosts (CLAP / VST3) are not. [`LivePlugins`] is the parallel
//! audio-thread-owned table the runtime threads through alongside the
//! `Session` so each plugin-instrument track has a ready-to-process
//! host, plus a list of compiled `ParamMapping` evaluators that drive
//! the plugin's parameters per block.
//!
//! [`from_program`] builds a [`LivePlugins`] for a parsed program.
//! Bus declarations with `PortKind::Vst3` / `PortKind::Clap`
//! are resolved by enumerating the plugin factory and matching the
//! `target.plugin` selector against a plugin name (VST3) or plugin id
//! (CLAP). Missing plugins emit a [`Diagnostic`] but never abort the
//! load; the matching track is muted at session-build time so the rest
//! of the session still loads.
//!
//! This module is `unsafe_code`-allowed because the underlying CLAP
//! and VST3 factory loaders are `unsafe fn`s (they `dlopen` a foreign
//! plugin dylib through `libloading`). Every other neume-live surface
//! remains `unsafe_code = deny`.

#![allow(unsafe_code)]

use std::collections::{BTreeMap, HashMap};

use neume_dsl::PortKind;
use neume_dsl::ast::Stmt;
use neume_dsl::bus_projection::{effect_parameter_value, resolve_buses};
use neume_rt::{
    ClapHost, PluginFormat, PluginHost, PluginHostError, Vst3Host, clap_load_entry, vst3_load_entry,
};

use crate::param_runtime::{DrumModMapping, ParamMapping, ParamRuntimeError, compile_split};
use crate::session::Session;
use crate::state_transfer::{
    AuthoredPluginFormat, ParameterMappingIdentity, ParameterMappingState,
    PluginInstanceFingerprint, StateTransferError,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParameterMappingSlot {
    Plugin(usize),
    Drum(usize),
}

/// Precomputed runtime-slot pairs for evaluator ownership moves at a full
/// reload boundary.
pub(crate) struct ParameterMappingTransfer {
    pairs: Vec<(ParameterMappingSlot, ParameterMappingSlot)>,
}

impl ParameterMappingTransfer {
    /// Move the latest callback-owned evaluator state into candidate slots.
    /// Numeric ids, ranges, and authored metadata remain candidate-owned.
    pub(crate) fn apply(&self, source: &mut LivePlugins, candidate: &mut LivePlugins) {
        for &(source_slot, candidate_slot) in &self.pairs {
            match (source_slot, candidate_slot) {
                (
                    ParameterMappingSlot::Plugin(source_index),
                    ParameterMappingSlot::Plugin(candidate_index),
                ) => {
                    std::mem::swap(
                        &mut source.param_mappings[source_index].evaluator,
                        &mut candidate.param_mappings[candidate_index].evaluator,
                    );
                }
                (
                    ParameterMappingSlot::Drum(source_index),
                    ParameterMappingSlot::Drum(candidate_index),
                ) => {
                    std::mem::swap(
                        &mut source.drum_mod_mappings[source_index].evaluator,
                        &mut candidate.drum_mod_mappings[candidate_index].evaluator,
                    );
                }
                _ => unreachable!("mapping identity kind changed after preparation"),
            }
        }
    }
}

/// Resource-preparation failure raised before a live session load can be
/// admitted to the audio callback.
#[derive(Debug, thiserror::Error)]
pub enum LivePluginPrepareError {
    /// Negotiated device facts are not usable for deterministic preparation.
    #[error("invalid plugin device configuration: {sample_rate} Hz / {max_frames} frames")]
    InvalidDeviceConfiguration {
        /// Negotiated sample rate.
        sample_rate: f32,
        /// Negotiated maximum callback size.
        max_frames: usize,
    },
    /// The sidecar does not have exactly one slot per candidate track.
    #[error("plugin sidecar has {actual} track slots, expected exactly {expected}")]
    TrackArity {
        /// Required slot count.
        expected: usize,
        /// Actual slot count.
        actual: usize,
    },
    /// A host rejected the exact output-device configuration.
    #[error(
        "plugin on track {track} failed activation at {sample_rate} Hz / {max_frames} frames: {source}"
    )]
    Activation {
        /// Owning candidate track.
        track: usize,
        /// Exact output sample rate.
        sample_rate: f32,
        /// Maximum callback frame count prepared for this device.
        max_frames: usize,
        /// Host failure.
        #[source]
        source: PluginHostError,
    },
}

/// One non-fatal load-time message.
#[derive(Debug, Clone)]
pub enum Diagnostic {
    /// The authored bus graph could not be resolved for this session.
    BusProjectionFailed(String),
    /// A plugin bus failed to instantiate; its track was muted.
    PluginLoadFailed {
        /// Track name (matches `Session.tracks[idx].name`).
        track: String,
        /// Original bus name in the source.
        bus: String,
        /// Plugin format that failed.
        format: PluginFormat,
        /// Filesystem path the load attempted.
        path: String,
        /// Plugin id / name selector.
        selector: String,
        /// Reason, free-form.
        reason: String,
    },
    /// A preset failed to load for an otherwise-active plugin bus. The
    /// bus stays live with default state; the track is not muted.
    PresetLoadFailed {
        /// Bus name in the source.
        bus: String,
        /// Filesystem path the load attempted (after tilde / search
        /// resolution).
        path: String,
        /// Reason, free-form.
        reason: String,
    },
    /// A `param ... = ...` mapping failed to compile or bind.
    ParamMappingFailed(ParamRuntimeError),
}

impl Diagnostic {
    /// Human-readable summary, suitable for stderr / status bars.
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::BusProjectionFailed(reason) => reason.clone(),
            Self::PluginLoadFailed {
                track,
                bus,
                format,
                path,
                selector,
                reason,
            } => {
                format!(
                    "plugin load failed for track `{track}` (bus `{bus}`, {format:?} `{path}` \
                     selector `{selector}`): {reason}; track muted"
                )
            }
            Self::PresetLoadFailed { bus, path, reason } => format!(
                "preset load failed for bus `{bus}` (`{path}`): {reason}; bus stays live with default state"
            ),
            Self::ParamMappingFailed(err) => format!("param mapping: {err}"),
        }
    }
}

/// Audio-thread sidecar of instantiated plugin instruments + compiled
/// parameter mappings.
pub struct LivePlugins {
    /// One slot per track in the matching [`Session`]; `Some` when
    /// that track has a plugin instrument loaded, `None` otherwise.
    ///
    /// Indices align with [`Session::tracks`] and are populated for
    /// every track regardless of kind (non-instrument slots are
    /// `None`).
    pub instruments: Vec<Option<Box<dyn PluginHost>>>,
    /// Compiled parameter-mapping evaluators. Each carries the owning
    /// track index, the plugin parameter id, the plain range, and a
    /// per-tick evaluator.
    pub param_mappings: Vec<ParamMapping>,
    /// Compiled drum-modifier mappings for `param <voice>.<field>`
    /// declarations whose host is a drum-channel track. Audio thread
    /// applies them to [`crate::track::DrumMods`] each block so LFO /
    /// ramp expressions reach the per-trigger drum modifiers.
    pub drum_mod_mappings: Vec<DrumModMapping>,
    /// Exact authored facts for plugin instrument and send-effect host
    /// instances. Track insert chains remain mixer-owned.
    pub plugin_instances: Vec<PluginInstanceFingerprint>,
    /// Non-fatal diagnostics raised during load.
    pub diagnostics: Vec<Diagnostic>,
    /// Exact device facts of the current activated lifecycle. Reusing the
    /// same preparation preserves state restored after activation.
    prepared_device: Option<(u32, usize)>,
}

impl Default for LivePlugins {
    fn default() -> Self {
        Self::empty()
    }
}

impl std::fmt::Debug for LivePlugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LivePlugins")
            .field(
                "instruments",
                &self
                    .instruments
                    .iter()
                    .map(|opt| opt.as_ref().map(|p| p.plugin_name().to_owned()))
                    .collect::<Vec<_>>(),
            )
            .field("param_mappings", &self.param_mappings.len())
            .field("drum_mod_mappings", &self.drum_mod_mappings.len())
            .field("plugin_instances", &self.plugin_instances)
            .field("diagnostics", &self.diagnostics.len())
            .field("prepared_device", &self.prepared_device)
            .finish()
    }
}

impl LivePlugins {
    /// Empty plugin sidecar sized for `track_count` tracks.
    #[must_use]
    pub fn empty_for(track_count: usize) -> Self {
        let mut instruments = Vec::with_capacity(track_count);
        for _ in 0..track_count {
            instruments.push(None);
        }
        Self {
            instruments,
            param_mappings: Vec::new(),
            drum_mod_mappings: Vec::new(),
            plugin_instances: Vec::new(),
            diagnostics: Vec::new(),
            prepared_device: None,
        }
    }

    /// Empty plugin sidecar with no tracks.
    #[must_use]
    pub fn empty() -> Self {
        Self::empty_for(0)
    }

    /// `true` when no instrument slot is filled and no mapping is
    /// bound. Used by the runtime to short-circuit the plugin path.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.instruments.iter().all(Option::is_none) && self.param_mappings.is_empty()
    }

    /// Exact authored external-plugin facts used by full-reload identity
    /// planning.
    #[must_use]
    pub fn plugin_instances(&self) -> &[PluginInstanceFingerprint] {
        &self.plugin_instances
    }

    /// Validate sidecar parity and activate every host against the exact
    /// negotiated device configuration. This is a control-side preparation
    /// operation. The audio callback never activates a host.
    pub fn prepare_for_device(
        &mut self,
        track_count: usize,
        sample_rate: f32,
        max_frames: usize,
    ) -> Result<(), LivePluginPrepareError> {
        if !sample_rate.is_finite() || sample_rate <= 0.0 || max_frames == 0 {
            self.deactivate_all();
            return Err(LivePluginPrepareError::InvalidDeviceConfiguration {
                sample_rate,
                max_frames,
            });
        }
        if self.instruments.len() != track_count {
            self.deactivate_all();
            return Err(LivePluginPrepareError::TrackArity {
                expected: track_count,
                actual: self.instruments.len(),
            });
        }
        let requested = (sample_rate.to_bits(), max_frames);
        if self.prepared_device == Some(requested) {
            return Ok(());
        }
        self.prepared_device = None;
        for track in 0..self.instruments.len() {
            let activation = if let Some(host) = self.instruments[track].as_mut() {
                // `from_program` probe-activates hosts so parameter names can
                // be compiled. End that provisional lifecycle before binding
                // the host to the exact negotiated device facts.
                host.deactivate();
                host.activate(sample_rate, max_frames)
            } else {
                continue;
            };
            if let Err(source) = activation {
                // Activation can fail after partially changing a host. End
                // every probe or exact lifecycle before returning ownership
                // to the caller, including hosts not yet visited by the loop.
                self.deactivate_all();
                return Err(LivePluginPrepareError::Activation {
                    track,
                    sample_rate,
                    max_frames,
                    source,
                });
            }
        }
        self.prepared_device = Some(requested);
        Ok(())
    }

    /// End every instantiated host lifecycle. Resource-owning preparation
    /// guards and the deferred teardown worker use this rather than relying on
    /// trait-object destruction as an implicit substitute for `deactivate`.
    pub(crate) fn deactivate_all(&mut self) {
        self.prepared_device = None;
        for host in self.instruments.iter_mut().flatten() {
            host.deactivate();
        }
    }

    /// Capture compiled mapping evaluators against stable authored identities.
    pub fn parameter_mapping_states(
        &self,
        session: &Session,
    ) -> Result<Vec<ParameterMappingState>, StateTransferError> {
        let mut states = Vec::with_capacity(
            self.param_mappings
                .len()
                .saturating_add(self.drum_mod_mappings.len()),
        );
        for mapping in &self.param_mappings {
            let Some(track) = session.tracks.get(mapping.track_idx) else {
                return Err(StateTransferError::InvalidMappingTrack {
                    track_index: mapping.track_idx,
                });
            };
            let Some(plugin) = self
                .plugin_instances
                .iter()
                .find(|plugin| plugin.track_name == track.name)
            else {
                // A host without authored facts is not safely transferable.
                continue;
            };
            let mut identity_mapping = mapping.clone();
            identity_mapping.host_name.clone_from(&plugin.track_name);
            states.push(ParameterMappingState::from_plugin(
                &identity_mapping,
                plugin,
            )?);
        }
        for mapping in &self.drum_mod_mappings {
            states.push(ParameterMappingState::from_drum(mapping, session)?);
        }
        Ok(states)
    }

    /// Capture stable mapping identities alongside their concrete runtime
    /// slots. This is control-side preparation for callback-time evaluator
    /// ownership moves.
    pub(crate) fn parameter_mapping_slots(
        &self,
        session: &Session,
    ) -> Result<Vec<(ParameterMappingIdentity, ParameterMappingSlot)>, StateTransferError> {
        let mut slots = Vec::with_capacity(
            self.param_mappings
                .len()
                .saturating_add(self.drum_mod_mappings.len()),
        );
        for (index, mapping) in self.param_mappings.iter().enumerate() {
            let Some(track) = session.tracks.get(mapping.track_idx) else {
                return Err(StateTransferError::InvalidMappingTrack {
                    track_index: mapping.track_idx,
                });
            };
            let Some(plugin) = self
                .plugin_instances
                .iter()
                .find(|plugin| plugin.track_name == track.name)
            else {
                continue;
            };
            let mut identity_mapping = mapping.clone();
            identity_mapping.host_name.clone_from(&plugin.track_name);
            let identity = ParameterMappingState::from_plugin(&identity_mapping, plugin)?.identity;
            slots.push((identity, ParameterMappingSlot::Plugin(index)));
        }
        for (index, mapping) in self.drum_mod_mappings.iter().enumerate() {
            let identity = ParameterMappingState::from_drum(mapping, session)?.identity;
            slots.push((identity, ParameterMappingSlot::Drum(index)));
        }
        Ok(slots)
    }

    /// Resolve every planner-selected preserved mapping to exact source and
    /// candidate runtime indices.
    pub(crate) fn prepare_parameter_mapping_transfer(
        &self,
        candidate_session: &Session,
        source_slots: &[(ParameterMappingIdentity, ParameterMappingSlot)],
        preserved: &[ParameterMappingIdentity],
    ) -> Result<ParameterMappingTransfer, StateTransferError> {
        let candidate_slots = self.parameter_mapping_slots(candidate_session)?;
        let mut pairs = Vec::with_capacity(preserved.len());
        for identity in preserved {
            let source = source_slots
                .iter()
                .find_map(|(candidate, slot)| (candidate == identity).then_some(*slot))
                .ok_or_else(|| StateTransferError::MissingMappingTransfer {
                    side: "source",
                    identity: identity.clone(),
                })?;
            let candidate = candidate_slots
                .iter()
                .find_map(|(candidate, slot)| (candidate == identity).then_some(*slot))
                .ok_or_else(|| StateTransferError::MissingMappingTransfer {
                    side: "candidate",
                    identity: identity.clone(),
                })?;
            pairs.push((source, candidate));
        }
        Ok(ParameterMappingTransfer { pairs })
    }

    /// Install the evaluators selected by the pure state-transfer planner into
    /// the already-compiled candidate mappings. Numeric parameter ids and
    /// ranges always remain candidate-owned.
    pub fn apply_parameter_mapping_states(
        &mut self,
        session: &Session,
        states: &[ParameterMappingState],
    ) -> Result<(), StateTransferError> {
        for mapping in &mut self.param_mappings {
            let Some(track) = session.tracks.get(mapping.track_idx) else {
                return Err(StateTransferError::InvalidMappingTrack {
                    track_index: mapping.track_idx,
                });
            };
            let Some(plugin) = self
                .plugin_instances
                .iter()
                .find(|plugin| plugin.track_name == track.name)
            else {
                continue;
            };
            let mut identity_mapping = mapping.clone();
            identity_mapping.host_name.clone_from(&plugin.track_name);
            let identity = ParameterMappingState::from_plugin(&identity_mapping, plugin)?.identity;
            if let Some(state) = states.iter().find(|state| state.identity == identity) {
                mapping.evaluator.clone_from(&state.evaluator);
            }
        }
        for mapping in &mut self.drum_mod_mappings {
            let identity = ParameterMappingState::from_drum(mapping, session)?.identity;
            if let Some(state) = states.iter().find(|state| state.identity == identity) {
                mapping.evaluator.clone_from(&state.evaluator);
            }
        }
        Ok(())
    }
}

/// Default probe sample rate used to pre-activate plugin hosts so their
/// parameter lists are populated before [`param_runtime::compile`] runs.
/// [`LivePlugins::prepare_for_device`] ends this probe lifecycle and binds
/// every host to the exact negotiated device facts on the control side.
const PROBE_SAMPLE_RATE: f32 = 48_000.0;
/// Default probe block size used during pre-activation.
const PROBE_BLOCK_SIZE: usize = 4096;

/// Build a [`LivePlugins`] for `program` against the already-built
/// `session`. Track-output strings of the form `vst3:<path>|<sel>`
/// and `clap:<path>|<sel>` (the `from_program` encoding) tell this
/// helper which tracks need a plugin host.
///
/// Each host is opened and probe-activated at [`PROBE_SAMPLE_RATE`] and
/// [`PROBE_BLOCK_SIZE`] so its parameter list is populated before
/// `param ... = ...` mappings compile. A runtime must subsequently call
/// [`LivePlugins::prepare_for_device`] before admission. Host activation never
/// occurs in the audio callback.
///
/// On per-bus failure the matching track is muted and a
/// [`Diagnostic::PluginLoadFailed`] is appended. On per-host
/// activation failure the host is dropped, the track is muted, and a
/// dedicated diagnostic is emitted.
pub fn from_program(program: &neume_dsl::Program, session: &mut Session) -> LivePlugins {
    let expanded = neume_dsl::desugar_program(program);
    let program = &expanded;
    let mut plugins = LivePlugins::empty_for(session.tracks.len());

    // Track name -> track index (for param-mapping resolution).
    let track_index: HashMap<String, usize> = session
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.name.clone(), i))
        .collect();

    let resolved_buses = match resolve_buses(program) {
        Ok(buses) => buses,
        Err(error) => {
            plugins
                .diagnostics
                .push(Diagnostic::BusProjectionFailed(error.to_string()));
            return plugins;
        }
    };
    let bus_targets: HashMap<_, _> = resolved_buses
        .values()
        .filter(|bus| bus.produces_audio())
        .map(|bus| {
            (
                bus.owner.clone(),
                BusTarget {
                    kind: bus.target.kind.clone(),
                    path: bus.target.value.clone(),
                    selector: bus.target.plugin.clone().unwrap_or_default(),
                    preset: bus.target.preset.clone(),
                    channel: bus.channel,
                },
            )
        })
        .collect();

    // Bare aliases and event-only projections share their source instrument.
    // A projection with a new audio chain has its own host on the same preset.
    let voice_bus: HashMap<_, _> = program
        .statements
        .iter()
        .filter_map(|stmt| {
            let Stmt::VoiceDecl { name, bus, .. } = stmt else {
                return None;
            };
            let owner = resolved_buses.get(bus).map_or(bus, |bus| &bus.owner);
            Some((name.clone(), owner.clone()))
        })
        .collect();

    // Resolve and open one host per *unique* plugin bus referenced by
    // any track. If two voices share the same bus, they share the
    // host through their track-output string (the audio thread routes
    // by output destination).
    let mut bus_hosts: HashMap<String, Box<dyn PluginHost>> = HashMap::new();
    let mut failed_tracks: Vec<usize> = Vec::new();
    let work: Vec<WorkItem> = session
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(idx, track)| {
            let bus_name = voice_bus.get(&track.name)?.clone();
            let target = bus_targets.get(&bus_name)?.clone();
            Some(WorkItem {
                idx,
                track_name: track.name.clone(),
                bus_name,
                kind: target.kind,
                path: target.path,
                selector: target.selector,
                preset: target.preset,
                channel: target.channel,
            })
        })
        .collect();
    for WorkItem {
        idx,
        track_name,
        bus_name,
        kind,
        path,
        selector,
        preset,
        channel,
    } in work
    {
        if bus_hosts.contains_key(&bus_name) {
            continue;
        }
        let resolved_channel = channel.unwrap_or(0);
        match open_host(kind.clone(), &path, &selector, resolved_channel) {
            Ok(mut opened) => {
                if let OpenedHost::Synth(host) = &mut opened {
                    host.set_drum_kit(session.tracks[idx].drum_kit.clone());
                }
                // Pre-activate so `host.params()` reports the real
                // parameter list. See module-level docs on
                // `PROBE_SAMPLE_RATE` for why this is safe to do here.
                if let Err(err) = opened
                    .as_plugin_host()
                    .activate(PROBE_SAMPLE_RATE, PROBE_BLOCK_SIZE)
                {
                    plugins.diagnostics.push(Diagnostic::PluginLoadFailed {
                        track: track_name,
                        bus: bus_name,
                        format: match kind {
                            PortKind::Clap => PluginFormat::Clap,
                            _ => PluginFormat::Vst3,
                        },
                        path,
                        selector,
                        reason: format!("pre-activate at {PROBE_SAMPLE_RATE} Hz: {err}"),
                    });
                    failed_tracks.push(idx);
                    continue;
                }
                // Apply the bus's preset, if any. Preset failures are
                // recoverable: the host stays live with default state
                // and we surface a diagnostic.
                if let Some(preset_str) = preset.as_deref() {
                    match &mut opened {
                        OpenedHost::Vst3(h) => apply_preset_vst3(
                            h.as_mut(),
                            preset_str,
                            &bus_name,
                            &mut plugins.diagnostics,
                        ),
                        OpenedHost::Clap(_) => {
                            plugins.diagnostics.push(Diagnostic::PresetLoadFailed {
                                bus: bus_name.clone(),
                                path: preset_str.to_owned(),
                                reason: "CLAP preset loading is not implemented".to_owned(),
                            });
                        }
                        OpenedHost::Synth(_) => {
                            // The built-in synth preset is the bus's
                            // `path` value already; no per-host preset
                            // file applies.
                        }
                    }
                }
                bus_hosts.insert(bus_name, opened.into_box());
            }
            Err(err) => {
                plugins.diagnostics.push(Diagnostic::PluginLoadFailed {
                    track: track_name,
                    bus: bus_name,
                    format: match kind {
                        PortKind::Clap => PluginFormat::Clap,
                        _ => PluginFormat::Vst3,
                    },
                    path,
                    selector,
                    reason: format!("{err}"),
                });
                failed_tracks.push(idx);
            }
        }
    }
    for idx in failed_tracks {
        if let Some(t) = session.tracks.get_mut(idx) {
            t.mute = true;
        }
    }

    // Bind each plugin host to its owning track index. A bus shared by
    // two voices will only have the host installed on the first
    // referencing track; the second track produces silence (plugin
    // hosts are not multi-instance fan-outs). Document this assumption
    // in the diagnostics surface.
    let mut placed: HashMap<String, usize> = HashMap::new();
    for (idx, track) in session.tracks.iter().enumerate() {
        let Some(bus_name) = voice_bus.get(&track.name) else {
            continue;
        };
        if !bus_hosts.contains_key(bus_name) {
            continue;
        }
        if placed.contains_key(bus_name) {
            continue;
        }
        if let Some(host) = bus_hosts.remove(bus_name) {
            plugins.instruments[idx] = Some(host);
            if let Some(target) = bus_targets.get(bus_name) {
                let format = match target.kind {
                    PortKind::Clap => Some(AuthoredPluginFormat::Clap),
                    PortKind::Vst3 => Some(AuthoredPluginFormat::Vst3),
                    PortKind::Synth => Some(AuthoredPluginFormat::BuiltinSynth),
                    _ => None,
                };
                if let Some(format) = format {
                    let mut configuration = BTreeMap::new();
                    if let Some(channel) = target.channel {
                        configuration.insert("midi_channel".to_owned(), channel.to_string());
                    }
                    for (key, sound) in &track.drum_kit {
                        configuration.insert(format!("drum_{key}"), format!("{sound:?}"));
                    }
                    plugins.plugin_instances.push(PluginInstanceFingerprint {
                        track_name: track.name.clone(),
                        bus_name: bus_name.clone(),
                        format,
                        path: target.path.clone(),
                        selector: target.selector.clone(),
                        preset: target.preset.clone(),
                        configuration,
                    });
                }
            }
            placed.insert(bus_name.clone(), idx);
        }
    }

    // Install a DspEffectHost on every `send X : <kind> kw=v ...`
    // return-bus track. The host wraps the built-in DSP effect
    // (Reverb, Delay, Compressor, ...) and exposes its parameters
    // through the same PluginHost surface VST3 / CLAP / built-in
    // synth use, so `param send.<field> = lfo(...)` mappings reach
    // the audio thread through the standard pipeline.
    for stmt in &program.statements {
        let Stmt::SendDecl { name, chain, .. } = stmt else {
            continue;
        };
        let Some(&idx) = track_index.get(name) else {
            continue;
        };
        if plugins
            .instruments
            .get(idx)
            .and_then(Option::as_ref)
            .is_some()
        {
            continue;
        }
        let kwargs: Vec<neume_dsp::automate::AutomatableKwarg<'_>> = chain
            .kwargs
            .iter()
            .filter_map(|kw| {
                let value = effect_parameter_value(&kw.value)?;
                Some(neume_dsp::automate::AutomatableKwarg {
                    key: kw.key.as_str(),
                    value,
                })
            })
            .collect();
        match crate::dsp_effect_host::DspEffectHost::build(&chain.kind, PROBE_SAMPLE_RATE, &kwargs)
        {
            Ok(mut host) => {
                if let Err(err) = host.activate(PROBE_SAMPLE_RATE, PROBE_BLOCK_SIZE) {
                    plugins.diagnostics.push(Diagnostic::PluginLoadFailed {
                        track: name.clone(),
                        bus: name.clone(),
                        format: PluginFormat::Vst3,
                        path: chain.kind.clone(),
                        selector: String::new(),
                        reason: format!("dsp effect activate: {err}"),
                    });
                    continue;
                }
                plugins.instruments[idx] = Some(Box::new(host));
                let configuration = chain
                    .kwargs
                    .iter()
                    .map(|kw| {
                        let value = serde_json::to_string(&kw.value)
                            .unwrap_or_else(|_| format!("{:?}", kw.value));
                        (kw.key.clone(), value)
                    })
                    .collect();
                plugins.plugin_instances.push(PluginInstanceFingerprint {
                    track_name: name.clone(),
                    bus_name: name.clone(),
                    format: AuthoredPluginFormat::BuiltinEffect,
                    path: chain.kind.clone(),
                    selector: String::new(),
                    preset: None,
                    configuration,
                });
                placed.insert(name.clone(), idx);
            }
            Err(err) => {
                plugins.diagnostics.push(Diagnostic::PluginLoadFailed {
                    track: name.clone(),
                    bus: name.clone(),
                    format: PluginFormat::Vst3,
                    path: chain.kind.clone(),
                    selector: String::new(),
                    reason: format!("dsp effect build: {err}"),
                });
            }
        }
    }

    // Compile parameter mappings.
    let lookup_track = |bus_name: &str| -> Option<usize> {
        // `host` in `param <host>.<param>` is a bus name; resolve it
        // via the placed index map. A direct track-name match also
        // works for tools that emit `param track.foo` literally.
        let owner = resolved_buses
            .get(bus_name)
            .map_or(bus_name, |bus| bus.owner.as_str());
        placed
            .get(owner)
            .copied()
            .or_else(|| track_index.get(bus_name).copied())
    };
    let lookup_plugin = |idx: usize| -> Option<&dyn PluginHost> {
        plugins.instruments.get(idx).and_then(|opt| opt.as_deref())
    };
    let is_drum_track = |idx: usize| -> bool {
        session.tracks.get(idx).is_some_and(|t| {
            t.midi_channel == neume_synth::DRUM_CHANNEL
                && matches!(t.kind, crate::track::TrackKind::Midi)
        })
    };
    let (mappings, drum_mappings, errors) =
        compile_split(program, lookup_track, lookup_plugin, is_drum_track);
    plugins.param_mappings = mappings;
    plugins.drum_mod_mappings = drum_mappings;
    for e in errors {
        plugins.diagnostics.push(Diagnostic::ParamMappingFailed(e));
    }
    plugins
}

/// One unit of host-opening work for [`from_program`]: track index,
/// track name, bus name, bus target kind, bundle path, plugin
/// selector, and an optional preset path (or name) to apply after
/// activation.
struct WorkItem {
    idx: usize,
    track_name: String,
    bus_name: String,
    kind: PortKind,
    path: String,
    selector: String,
    preset: Option<String>,
    channel: Option<u8>,
}

/// Resolved plugin-bus target retained before it is paired with a track.
#[derive(Clone)]
struct BusTarget {
    kind: PortKind,
    path: String,
    selector: String,
    preset: Option<String>,
    channel: Option<u8>,
}

/// Opened plugin host. Carries the concrete `Vst3Host` separately
/// from the boxed `dyn PluginHost` so the caller can drive preset
/// loading (which is VST3-specific) before erasing the type.
enum OpenedHost {
    Vst3(Box<Vst3Host>),
    Clap(Box<ClapHost>),
    Synth(Box<crate::builtin_synth_host::BuiltinSynthHost>),
}

impl OpenedHost {
    fn as_plugin_host(&mut self) -> &mut dyn PluginHost {
        match self {
            Self::Vst3(h) => h.as_mut(),
            Self::Clap(h) => h.as_mut(),
            Self::Synth(h) => h.as_mut(),
        }
    }

    fn into_box(self) -> Box<dyn PluginHost> {
        match self {
            Self::Vst3(h) => h,
            Self::Clap(h) => h,
            Self::Synth(h) => h,
        }
    }
}

fn open_host(
    kind: PortKind,
    path: &str,
    selector: &str,
    channel: u8,
) -> Result<OpenedHost, PluginHostError> {
    match kind {
        PortKind::Vst3 => {
            let class_id = resolve_vst3_class_id(path, selector)?;
            let host = Vst3Host::open(path, class_id)?;
            Ok(OpenedHost::Vst3(Box::new(host)))
        }
        PortKind::Clap => {
            let plugin_id = resolve_clap_plugin_id(path, selector)?;
            let host = ClapHost::open(path, plugin_id)?;
            Ok(OpenedHost::Clap(Box::new(host)))
        }
        PortKind::Synth => {
            let preset_name = if path.is_empty() { "default" } else { path };
            let host = crate::builtin_synth_host::BuiltinSynthHost::new(preset_name, channel)
                .map_err(|unknown| {
                    PluginHostError::InstantiationFailed(format!(
                        "unknown built-in synth preset `{unknown}`"
                    ))
                })?;
            Ok(OpenedHost::Synth(Box::new(host)))
        }
        other => Err(PluginHostError::InstantiationFailed(format!(
            "bus target kind {other:?} is not a plugin instrument"
        ))),
    }
}

/// Resolve a user-typed preset string to an absolute filesystem path.
///
/// Absolute paths (`/foo/bar.vstpreset`) and leading-tilde paths
/// (`~/Library/...`) pass through unchanged after expansion. Relative
/// paths are searched against a list of well-known VST3 preset
/// directories.
fn resolve_preset_path(raw: &str) -> std::path::PathBuf {
    use std::path::PathBuf;
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = home_dir()
    {
        return home.join(rest);
    }
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        return p;
    }
    // Search list: tilde-expanded user preset roots used by Live and
    // by Steinberg's reference host.
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = home_dir() {
        candidates.push(home.join("Music/Ableton/User Library/Presets/Instruments/Arturia"));
        candidates.push(home.join("Library/Audio/Presets"));
    }
    for base in &candidates {
        let candidate = base.join(&p);
        if candidate.exists() {
            return candidate;
        }
    }
    // Last resort: return as-is so the caller surfaces an honest
    // "file not found" diagnostic against the original input.
    p
}

fn home_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(std::path::PathBuf::from)
}

/// Typed entry point for applying a VST3 `.vstpreset` to an already
/// activated [`Vst3Host`]. Failures are pushed to `diagnostics` as
/// recoverable [`Diagnostic::PresetLoadFailed`] entries.
fn apply_preset_vst3(
    host: &mut Vst3Host,
    preset_str: &str,
    bus_name: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let path = resolve_preset_path(preset_str);
    let preset = match neume_rt::load_vst3_preset(&path) {
        Ok(p) => p,
        Err(e) => {
            diagnostics.push(Diagnostic::PresetLoadFailed {
                bus: bus_name.to_owned(),
                path: path.display().to_string(),
                reason: format!("{e}"),
            });
            return;
        }
    };
    if let Err(e) = host.load_preset(&preset) {
        diagnostics.push(Diagnostic::PresetLoadFailed {
            bus: bus_name.to_owned(),
            path: path.display().to_string(),
            reason: format!("{e}"),
        });
    }
}

/// Resolve a VST3 selector to the bundle's class id. The selector may
/// already be a TUID hex string, or it may be a display name; in the
/// latter case we walk the factory's `PClassInfo` list and pick the
/// class whose `name` matches case-insensitively.
fn resolve_vst3_class_id(path: &str, selector: &str) -> Result<String, PluginHostError> {
    // SAFETY: `vst3_load_entry` requires the caller to vouch that the
    // path points at a trusted VST3 bundle. The runtime trusts the
    // user-supplied DSL source the same way it trusts any other file
    // path; surfacing this through an unsafe block would only push the
    // burden onto every caller for no extra safety.
    let descriptors = unsafe { vst3_load_entry(path) }.map_err(|e| {
        PluginHostError::InstantiationFailed(format!("vst3_load_entry({path}): {e}"))
    })?;
    if descriptors.is_empty() {
        return Err(PluginHostError::InstantiationFailed(format!(
            "vst3 bundle `{path}` has no plugin classes"
        )));
    }
    if selector.is_empty() {
        // Default to the first plugin class.
        return Ok(descriptors[0].id.clone());
    }
    // Direct class-id match.
    for d in &descriptors {
        if d.id.eq_ignore_ascii_case(selector) {
            return Ok(d.id.clone());
        }
    }
    // Fall back to a name match.
    for d in &descriptors {
        if d.name.eq_ignore_ascii_case(selector) {
            return Ok(d.id.clone());
        }
    }
    Err(PluginHostError::InstantiationFailed(format!(
        "vst3 bundle `{path}` has no class id or name `{selector}`"
    )))
}

fn resolve_clap_plugin_id(path: &str, selector: &str) -> Result<String, PluginHostError> {
    // SAFETY: see `resolve_vst3_class_id`.
    let descriptors = unsafe { clap_load_entry(path) }.map_err(|e| {
        PluginHostError::InstantiationFailed(format!("clap_load_entry({path}): {e}"))
    })?;
    if descriptors.is_empty() {
        return Err(PluginHostError::InstantiationFailed(format!(
            "clap entry `{path}` has no plugin classes"
        )));
    }
    if selector.is_empty() {
        return Ok(descriptors[0].id.clone());
    }
    for d in &descriptors {
        if d.id == selector {
            return Ok(d.id.clone());
        }
    }
    for d in &descriptors {
        if d.name.eq_ignore_ascii_case(selector) {
            return Ok(d.id.clone());
        }
    }
    Err(PluginHostError::InstantiationFailed(format!(
        "clap entry `{path}` has no plugin id or name `{selector}`"
    )))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use neume_rt::plugin_host::{PluginEvent, PluginParam};

    use super::*;
    use crate::from_program::from_program as session_from_program;
    use crate::param_runtime::Evaluator;

    struct LifecycleHost {
        calls: Arc<Mutex<Vec<String>>>,
        fail_activation: bool,
    }

    impl PluginHost for LifecycleHost {
        fn activate(
            &mut self,
            sample_rate: f32,
            max_block_size: usize,
        ) -> Result<(), PluginHostError> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("activate:{sample_rate}:{max_block_size}"));
            if self.fail_activation {
                Err(PluginHostError::ActivationFailed("expected".to_owned()))
            } else {
                Ok(())
            }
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
            self.calls.lock().unwrap().push("deactivate".to_owned());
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
            "lifecycle"
        }

        fn plugin_vendor(&self) -> &'static str {
            "neume-tests"
        }
    }

    #[test]
    fn no_plugin_buses_yields_empty_sidecar() {
        let src = "voice lead on keys = \"60 62 64 65\"\n";
        let prog = neume_dsl::parse(src).unwrap();
        let mut session = session_from_program(&prog, "test").unwrap();
        let plugins = from_program(&prog, &mut session);
        assert!(plugins.is_empty());
    }

    #[test]
    fn exact_device_preparation_ends_probe_before_reactivation() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut plugins = LivePlugins::empty_for(1);
        plugins.instruments[0] = Some(Box::new(LifecycleHost {
            calls: calls.clone(),
            fail_activation: false,
        }));

        plugins.prepare_for_device(1, 44_100.0, 256).unwrap();

        assert_eq!(*calls.lock().unwrap(), ["deactivate", "activate:44100:256"]);
    }

    #[test]
    fn repeated_exact_device_preparation_preserves_the_live_host() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut plugins = LivePlugins::empty_for(1);
        plugins.instruments[0] = Some(Box::new(LifecycleHost {
            calls: calls.clone(),
            fail_activation: false,
        }));

        plugins.prepare_for_device(1, 48_000.0, 512).unwrap();
        plugins.prepare_for_device(1, 48_000.0, 512).unwrap();

        assert_eq!(*calls.lock().unwrap(), ["deactivate", "activate:48000:512"]);
    }

    #[test]
    fn builtin_effect_identity_carries_live_mapping_evaluator_to_candidate() {
        let src = concat!(
            "send room : reverb decay=1.8 mix=0.5\n",
            "param room.'Dry/Wet' = lfo(rate=0.1, depth=0.2, center=0.4)\n",
        );
        let program = neume_dsl::parse(src).unwrap();
        let mut source_session = session_from_program(&program, "source").unwrap();
        let mut source = from_program(&program, &mut source_session);
        assert_eq!(source.param_mappings.len(), 1, "{:?}", source.diagnostics);
        assert!(source.plugin_instances().iter().any(|instance| {
            instance.format == AuthoredPluginFormat::BuiltinEffect && instance.track_name == "room"
        }));
        let live_evaluator = Evaluator::Ramp {
            from: 0.15,
            to: 0.85,
            over_seconds: 9.0,
            repeat: true,
        };
        source.param_mappings[0].evaluator = live_evaluator.clone();
        let states = source.parameter_mapping_states(&source_session).unwrap();
        let source_slots = source.parameter_mapping_slots(&source_session).unwrap();

        let mut candidate_session = session_from_program(&program, "candidate").unwrap();
        let mut candidate = from_program(&program, &mut candidate_session);
        candidate
            .apply_parameter_mapping_states(&candidate_session, &states)
            .unwrap();
        let preserved = states
            .iter()
            .map(|state| state.identity.clone())
            .collect::<Vec<_>>();
        let transfer = candidate
            .prepare_parameter_mapping_transfer(&candidate_session, &source_slots, &preserved)
            .unwrap();
        let candidate_param_id = candidate.param_mappings[0].param_id;
        let candidate_range = candidate.param_mappings[0].range;
        let latest_evaluator = Evaluator::Ramp {
            from: 0.25,
            to: 0.95,
            over_seconds: 11.0,
            repeat: false,
        };
        source.param_mappings[0].evaluator = latest_evaluator.clone();

        transfer.apply(&mut source, &mut candidate);

        assert_eq!(candidate.param_mappings[0].evaluator, latest_evaluator);
        assert_eq!(candidate.param_mappings[0].param_id, candidate_param_id);
        assert_eq!(candidate.param_mappings[0].range, candidate_range);
    }

    #[test]
    fn ergonomic_instrument_opens_builtin_host_and_binds_bus_param() {
        let src = concat!(
            "instrument lead = synth :soft_lead\n",
            "voice motif on lead = \"c4 e4 g4 c5\"\n",
            "param lead.cutoff = 4200\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let mut session = session_from_program(&prog, "test").unwrap();
        let plugins = from_program(&prog, &mut session);
        let host = plugins.instruments[0]
            .as_deref()
            .expect("typed instrument should open a built-in synth host");
        assert_eq!(host.plugin_name(), "soft_lead");
        assert_eq!(plugins.param_mappings.len(), 1);
        assert!(
            !plugins
                .diagnostics
                .iter()
                .any(|diagnostic| matches!(diagnostic, Diagnostic::ParamMappingFailed(_))),
            "typed instrument parameter should resolve: {:?}",
            plugins.diagnostics
        );
    }

    #[test]
    fn partial_activation_failure_deactivates_every_candidate_host() {
        let first = Arc::new(Mutex::new(Vec::new()));
        let second = Arc::new(Mutex::new(Vec::new()));
        let mut plugins = LivePlugins::empty_for(2);
        plugins.instruments[0] = Some(Box::new(LifecycleHost {
            calls: first.clone(),
            fail_activation: false,
        }));
        plugins.instruments[1] = Some(Box::new(LifecycleHost {
            calls: second.clone(),
            fail_activation: true,
        }));

        assert!(matches!(
            plugins.prepare_for_device(2, 48_000.0, 512),
            Err(LivePluginPrepareError::Activation { track: 1, .. })
        ));
        assert_eq!(
            *first.lock().unwrap(),
            ["deactivate", "activate:48000:512", "deactivate"]
        );
        assert_eq!(
            *second.lock().unwrap(),
            ["deactivate", "activate:48000:512", "deactivate"]
        );
    }

    #[test]
    fn validation_failure_ends_probe_lifecycle_before_returning() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut plugins = LivePlugins::empty_for(1);
        plugins.instruments[0] = Some(Box::new(LifecycleHost {
            calls: calls.clone(),
            fail_activation: false,
        }));

        assert!(matches!(
            plugins.prepare_for_device(2, 48_000.0, 512),
            Err(LivePluginPrepareError::TrackArity { .. })
        ));
        assert_eq!(*calls.lock().unwrap(), ["deactivate"]);
    }

    #[test]
    fn vst3_load_failure_mutes_track_and_emits_diagnostic() {
        let src = concat!(
            "bus p : vst3 '/nonexistent.vst3' plugin 'Whatever'\n",
            "voice lead on p = \"60\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let mut session = session_from_program(&prog, "test").unwrap();
        let plugins = from_program(&prog, &mut session);
        assert!(plugins.instruments[0].is_none());
        assert!(session.tracks[0].mute);
        assert!(
            plugins
                .diagnostics
                .iter()
                .any(|d| matches!(d, Diagnostic::PluginLoadFailed { .. })),
            "expected PluginLoadFailed diagnostic, got {:?}",
            plugins.diagnostics
        );
    }

    #[test]
    fn clap_load_failure_mutes_track_and_emits_diagnostic() {
        let src = concat!(
            "bus p : clap '/nope.clap' plugin 'unknown.plug'\n",
            "voice lead on p = \"60\"\n",
        );
        let prog = neume_dsl::parse(src).unwrap();
        let mut session = session_from_program(&prog, "test").unwrap();
        let plugins = from_program(&prog, &mut session);
        assert!(plugins.instruments[0].is_none());
        assert!(session.tracks[0].mute);
    }
}
