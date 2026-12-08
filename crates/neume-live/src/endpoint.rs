//! Control endpoint projection and write lowering for the live runtime.
//!
//! This module is an adapter over facts owned by the session, bus, device,
//! DSL, audio discovery, synth, and plugin layers. The projected namespace is
//! immutable metadata. It does not retain current values, runtime handles, or
//! a second set of control identities.

use std::collections::BTreeSet;

use neume_bus::{
    EndpointAccess, EndpointDescriptor, EndpointMetadataError, EndpointNamespace,
    EndpointNamespaceError, EndpointPath, EndpointPathError, EndpointRange, EndpointUnit,
    EndpointValue, EndpointValueKind, EndpointWriteError, PortKind, TypeError, TypedBus,
};
use neume_devices::{CapabilitySet, DeviceProfile};
use neume_dsl::ast::{Program, RouteFilter, RouteTarget, Stmt};
use neume_rt::{
    AudioBufferRange, AudioDeviceCatalog, AudioDirection, AudioIdentityStability, ClockAuthority,
    PluginParam,
};
use neume_synth::patch::PatchField;
use thiserror::Error;

use crate::{DeviceBinding, LiveRuntime, Session};

/// One named typed bus supplied by its owning compiler or routing layer.
#[derive(Clone, Copy, Debug)]
pub struct NamedTypedBus<'a> {
    /// Existing bus identity.
    pub name: &'a str,
    /// Existing typed wiring diagram.
    pub bus: &'a TypedBus,
}

/// Plugin parameter metadata associated with an existing session track.
#[derive(Clone, Copy, Debug)]
pub struct PluginParameterOwner<'a> {
    /// Existing track identity that owns the plugin instance.
    pub track_name: &'a str,
    /// Parameter facts reported by the plugin host.
    ///
    /// Projection uses identity, range, and flags. It deliberately ignores
    /// each parameter's current and default values.
    pub parameters: &'a [PluginParam],
}

/// A session device binding resolved to immutable profile facts.
#[derive(Clone, Copy, Debug)]
pub struct ResolvedDeviceOwner<'a> {
    /// Existing binding retained by the session.
    pub binding: &'a DeviceBinding,
    /// Existing resolved device profile.
    pub profile: &'a DeviceProfile,
    /// Firmware-selected capabilities, when resolution produced them.
    pub capabilities: Option<&'a CapabilitySet>,
}

/// Borrowed owner facts used by the pure endpoint projection.
#[derive(Clone, Copy, Debug)]
pub struct EndpointOwnerFacts<'a> {
    /// Session identities, tracks, device bindings, and input routes.
    pub session: &'a Session,
    /// Typed buses produced by the routing layer.
    pub typed_buses: &'a [NamedTypedBus<'a>],
    /// Plugin parameter facts grouped by their owning session track.
    pub plugin_parameters: &'a [PluginParameterOwner<'a>],
    /// Device profiles and capabilities resolved for session bindings.
    pub resolved_devices: &'a [ResolvedDeviceOwner<'a>],
    /// Parsed program that owns mapping declarations.
    pub program: &'a Program,
    /// Factual audio discovery snapshot.
    pub audio_catalog: &'a AudioDeviceCatalog,
}

/// Failure to project immutable endpoint metadata from owner facts.
#[derive(Debug, Error)]
pub enum EndpointProjectionError {
    /// An owner identity could not form a canonical path.
    #[error(transparent)]
    Path(#[from] EndpointPathError),
    /// Owner metadata violated endpoint metadata invariants.
    #[error(transparent)]
    Metadata(#[from] EndpointMetadataError),
    /// Two owner facts produced the same complete endpoint path.
    #[error(transparent)]
    Namespace(#[from] EndpointNamespaceError),
    /// An owner identity was ambiguous before endpoint expansion.
    #[error("duplicate {kind} identity `{identity}`")]
    DuplicateOwnerIdentity {
        /// Kind of owner whose identity collided.
        kind: &'static str,
        /// Existing owner identity that appeared more than once.
        identity: String,
    },
    /// A borrowed plugin or device owner did not resolve to its session owner.
    #[error("{kind} owner `{identity}` does not match a unique session owner")]
    UnknownOwner {
        /// Kind of unresolved owner.
        kind: &'static str,
        /// Existing owner identity.
        identity: String,
    },
    /// A resolved device profile did not match the binding's profile key.
    #[error("device binding `{binding}` names profile `{expected}`, but resolved `{actual}`")]
    DeviceProfileMismatch {
        /// Existing session binding identity.
        binding: String,
        /// Profile key retained by the binding.
        expected: String,
        /// Profile key on the resolved profile.
        actual: String,
    },
    /// A typed bus contained an invalid internal connection.
    #[error("typed bus `{name}` is invalid: {source}")]
    InvalidBus {
        /// Existing bus identity.
        name: String,
        /// Typed wiring failure.
        #[source]
        source: TypeError,
    },
}

/// Failure to validate, resolve, or lower one transient endpoint write.
#[derive(Debug, Error)]
pub enum EndpointAdapterError {
    /// Current owner facts could not be projected.
    #[error(transparent)]
    Projection(#[from] EndpointProjectionError),
    /// The requested path was not present in the projected namespace.
    #[error("unknown endpoint `{0}`")]
    UnknownEndpoint(EndpointPath),
    /// The value or access mode did not satisfy the projected descriptor.
    #[error(transparent)]
    InvalidWrite(#[from] EndpointWriteError),
    /// The runtime could not provide its bounded session snapshot.
    #[error("live runtime owner snapshot is unavailable")]
    RuntimeUnavailable,
    /// The owner identity no longer exists in the live runtime.
    #[error("live runtime has no {kind} owner `{identity}`")]
    MissingRuntimeOwner {
        /// Kind of missing owner.
        kind: &'static str,
        /// Existing owner identity.
        identity: String,
    },
    /// More than one current runtime owner has the requested identity.
    #[error("live runtime has ambiguous {kind} owner `{identity}`")]
    AmbiguousRuntimeOwner {
        /// Kind of ambiguous owner.
        kind: &'static str,
        /// Existing owner identity.
        identity: String,
    },
    /// A current plugin instance did not expose the projected parameter.
    #[error("live plugin on track `{track}` has no parameter `{parameter}`")]
    MissingRuntimeParameter {
        /// Existing track identity.
        track: String,
        /// Existing parameter identity.
        parameter: String,
    },
    /// A validated endpoint float could not be represented by an owner API.
    #[error("endpoint value {0} cannot be represented as a 32-bit float")]
    FloatConversion(f64),
    /// A writable projected endpoint has no lowering implementation.
    #[error("writable endpoint `{0}` has no live-runtime lowering")]
    UnsupportedWrite(EndpointPath),
    /// The existing bounded runtime command channel rejected the write.
    #[error("live runtime command channel is saturated for endpoint `{0}`")]
    RuntimeSaturated(EndpointPath),
}

/// Project a canonical endpoint namespace from immutable owner facts.
///
/// The result contains metadata only. Repeating this operation with different
/// current plugin values produces an identical namespace.
///
/// # Errors
///
/// Returns [`EndpointProjectionError`] for invalid metadata, invalid typed
/// wiring, unresolved borrowed owners, or ambiguous owner identities.
pub fn project_endpoint_namespace(
    facts: &EndpointOwnerFacts<'_>,
) -> Result<EndpointNamespace, EndpointProjectionError> {
    validate_owner_identities(facts)?;

    let mut endpoints = Vec::new();
    project_transport(&mut endpoints)?;
    project_tracks(facts.session, &mut endpoints)?;
    project_buses(facts.typed_buses, &mut endpoints)?;
    project_plugins(facts, &mut endpoints)?;
    project_devices(facts.resolved_devices, &mut endpoints)?;
    project_mappings(facts.program, &mut endpoints)?;
    project_routes(facts.session, &mut endpoints)?;
    project_audio(facts.audio_catalog, &mut endpoints)?;
    Ok(EndpointNamespace::new(endpoints)?)
}

/// Validate and lower one transient endpoint value to public typed runtime APIs.
///
/// Owner identities are resolved against the runtime at the time of the call.
/// The adapter never stores the value or a runtime-derived index.
///
/// # Errors
///
/// Returns [`EndpointAdapterError`] when projection or validation fails, when
/// the live owner has disappeared or become ambiguous, or when a writable
/// endpoint cannot be lowered.
pub fn write_endpoint(
    runtime: &LiveRuntime,
    facts: &EndpointOwnerFacts<'_>,
    path: &EndpointPath,
    value: &EndpointValue,
) -> Result<(), EndpointAdapterError> {
    let namespace = project_endpoint_namespace(facts)?;
    write_endpoint_in_namespace(runtime, &namespace, path, value)
}

/// Validate against an existing immutable projection and lower one write.
///
/// This is the protocol-adapter entry point when a caller already owns the
/// exact [`EndpointNamespace`] it exposed to a client. It does not introduce
/// a registry or retain values. Runtime owner identities are still resolved
/// at the time of the write.
///
/// # Errors
///
/// Returns [`EndpointAdapterError`] for an unknown or invalid endpoint,
/// missing current owner, unsupported lowering, or bounded command-channel
/// saturation.
pub fn write_endpoint_in_namespace(
    runtime: &LiveRuntime,
    namespace: &EndpointNamespace,
    path: &EndpointPath,
    value: &EndpointValue,
) -> Result<(), EndpointAdapterError> {
    let descriptor = namespace
        .get(path)
        .ok_or_else(|| EndpointAdapterError::UnknownEndpoint(path.clone()))?;
    descriptor.validate_write(value)?;

    let segments = path.segments();
    let admitted = match (segments, value) {
        ([family, operation], EndpointValue::Trigger) if family == "transport" => {
            match operation.as_str() {
                "play" => runtime.try_play(),
                "stop" => runtime.try_stop(),
                "rewind" => runtime.try_rewind(),
                "midi_panic" => runtime.try_midi_panic(),
                _ => return Err(EndpointAdapterError::UnsupportedWrite(path.clone())),
            }
        }
        ([family, field], EndpointValue::Float(value))
            if family == "transport" && field == "bpm" =>
        {
            runtime.try_set_bpm(*value)
        }
        ([family, field], EndpointValue::Boolean(value))
            if family == "transport" && field == "click_enabled" =>
        {
            runtime.try_set_click_enabled(*value)
        }
        ([family, field], EndpointValue::Enum(value))
            if family == "clock" && field == "authority" =>
        {
            runtime.try_set_clock_authority(match value.as_str() {
                "internal" => ClockAuthority::Internal,
                "midi_clock" => ClockAuthority::MidiClock,
                "link" => ClockAuthority::Link,
                _ => return Err(EndpointAdapterError::UnsupportedWrite(path.clone())),
            })
        }
        ([family, field], EndpointValue::Float(value))
            if family == "clock" && field == "quantum" =>
        {
            runtime.try_set_clock_quantum(*value)
        }
        ([family, track_name, field], endpoint_value) if family == "tracks" => {
            return write_track(runtime, track_name, field, endpoint_value, path);
        }
        ([family, track_name, field], EndpointValue::Enum(preset))
            if family == "synths" && field == "program" =>
        {
            let owner = resolve_runtime_track(runtime, track_name)?;
            if !owner.output.starts_with("synth:") {
                return Err(EndpointAdapterError::MissingRuntimeOwner {
                    kind: "synth track",
                    identity: track_name.clone(),
                });
            }
            runtime.try_set_synth_program(owner.midi_channel, preset.clone())
        }
        ([family, track_name, field_name], EndpointValue::Float(value)) if family == "synths" => {
            let owner = resolve_runtime_track(runtime, track_name)?;
            if !owner.output.starts_with("synth:") || PatchField::from_name(field_name).is_none() {
                return Err(EndpointAdapterError::MissingRuntimeOwner {
                    kind: "synth field",
                    identity: format!("{track_name}.{field_name}"),
                });
            }
            return write_runtime_parameter(
                runtime,
                owner.index,
                track_name,
                field_name,
                *value,
                path,
            );
        }
        ([family, track_name, parameter_id], EndpointValue::Float(value))
            if family == "plugins" =>
        {
            let owner = resolve_runtime_track(runtime, track_name)?;
            let parameter_id = parameter_id
                .parse()
                .map_err(|_| EndpointAdapterError::UnsupportedWrite(path.clone()))?;
            return write_runtime_parameter_by_id(
                runtime,
                owner.index,
                track_name,
                parameter_id,
                *value,
                path,
            );
        }
        _ => return Err(EndpointAdapterError::UnsupportedWrite(path.clone())),
    };
    require_runtime_admission(path, admitted)
}

fn validate_owner_identities(
    facts: &EndpointOwnerFacts<'_>,
) -> Result<(), EndpointProjectionError> {
    unique(
        facts.session.tracks.iter().map(|track| track.name.as_str()),
        "track",
    )?;
    unique(
        facts.typed_buses.iter().map(|owner| owner.name),
        "typed bus",
    )?;
    unique(
        facts.plugin_parameters.iter().map(|owner| owner.track_name),
        "plugin track",
    )?;
    unique(
        facts
            .resolved_devices
            .iter()
            .map(|owner| owner.binding.name.as_str()),
        "resolved device",
    )?;
    unique(
        facts
            .session
            .devices
            .iter()
            .map(|binding| binding.name.as_str()),
        "device binding",
    )?;

    for owner in facts.plugin_parameters {
        exactly_one_track(facts.session, owner.track_name, "plugin")?;
        let mut parameter_ids = BTreeSet::new();
        for parameter in owner.parameters {
            if !parameter_ids.insert(parameter.id) {
                return Err(EndpointProjectionError::DuplicateOwnerIdentity {
                    kind: "plugin parameter id",
                    identity: parameter.id.to_string(),
                });
            }
        }
    }
    for owner in facts.resolved_devices {
        let matches = facts
            .session
            .devices
            .iter()
            .filter(|binding| binding.name == owner.binding.name)
            .count();
        if matches != 1
            || !facts
                .session
                .devices
                .iter()
                .any(|binding| binding == owner.binding)
        {
            return Err(EndpointProjectionError::UnknownOwner {
                kind: "device",
                identity: owner.binding.name.clone(),
            });
        }
        if owner.profile.name != owner.binding.profile {
            return Err(EndpointProjectionError::DeviceProfileMismatch {
                binding: owner.binding.name.clone(),
                expected: owner.binding.profile.clone(),
                actual: owner.profile.name.clone(),
            });
        }
    }
    Ok(())
}

fn unique<'a>(
    identities: impl IntoIterator<Item = &'a str>,
    kind: &'static str,
) -> Result<(), EndpointProjectionError> {
    let mut seen = BTreeSet::new();
    for identity in identities {
        if !seen.insert(identity) {
            return Err(EndpointProjectionError::DuplicateOwnerIdentity {
                kind,
                identity: identity.to_owned(),
            });
        }
    }
    Ok(())
}

fn exactly_one_track(
    session: &Session,
    track_name: &str,
    kind: &'static str,
) -> Result<(), EndpointProjectionError> {
    if session
        .tracks
        .iter()
        .filter(|track| track.name == track_name)
        .count()
        != 1
    {
        return Err(EndpointProjectionError::UnknownOwner {
            kind,
            identity: track_name.to_owned(),
        });
    }
    Ok(())
}

fn project_transport(
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for (name, label) in [
        ("play", "Play"),
        ("stop", "Stop"),
        ("rewind", "Rewind"),
        ("midi_panic", "MIDI panic"),
    ] {
        endpoints.push(descriptor(
            ["transport", name],
            label,
            EndpointValueKind::Trigger,
            EndpointAccess::WriteOnly,
        )?);
    }
    endpoints.push(
        descriptor(
            ["transport", "bpm"],
            "Tempo",
            EndpointValueKind::Float,
            EndpointAccess::ReadWrite,
        )?
        .with_range(EndpointRange::new(1.0, f64::MAX, None)?)?
        .with_unit(EndpointUnit::new("bpm")?),
    );
    endpoints.push(descriptor(
        ["transport", "click_enabled"],
        "Click enabled",
        EndpointValueKind::Boolean,
        EndpointAccess::ReadWrite,
    )?);
    endpoints.push(descriptor(
        ["clock", "authority"],
        "Clock authority",
        EndpointValueKind::Enum {
            choices: ["internal", "midi_clock", "link"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
        },
        EndpointAccess::ReadWrite,
    )?);
    endpoints.push(
        descriptor(
            ["clock", "quantum"],
            "Clock quantum",
            EndpointValueKind::Float,
            EndpointAccess::ReadWrite,
        )?
        .with_range(EndpointRange::new(0.0625, f64::MAX, None)?)?
        .with_unit(EndpointUnit::new("quarter_note_beats")?),
    );
    Ok(())
}

fn project_tracks(
    session: &Session,
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for track in &session.tracks {
        for (field, label) in [("mute", "Mute"), ("solo", "Solo"), ("arm", "Record arm")] {
            endpoints.push(descriptor(
                ["tracks", track.name.as_str(), field],
                format!("{} {label}", track.name),
                EndpointValueKind::Boolean,
                EndpointAccess::ReadWrite,
            )?);
        }
        endpoints.push(
            descriptor(
                ["tracks", track.name.as_str(), "volume_db"],
                format!("{} volume", track.name),
                EndpointValueKind::Float,
                EndpointAccess::ReadWrite,
            )?
            .with_unit(EndpointUnit::new("dB")?),
        );
        endpoints.push(
            descriptor(
                ["tracks", track.name.as_str(), "pan"],
                format!("{} pan", track.name),
                EndpointValueKind::Float,
                EndpointAccess::ReadWrite,
            )?
            .with_range(EndpointRange::new(-1.0, 1.0, None)?)?,
        );
        endpoints.push(descriptor(
            ["tracks", track.name.as_str(), "stop"],
            format!("Stop {}", track.name),
            EndpointValueKind::Trigger,
            EndpointAccess::WriteOnly,
        )?);

        if track.output.starts_with("synth:") {
            endpoints.push(
                descriptor(
                    ["synths", track.name.as_str(), "program"],
                    format!("{} synth program", track.name),
                    EndpointValueKind::Enum {
                        choices: neume_synth::names()
                            .iter()
                            .map(|name| (*name).to_owned())
                            .collect(),
                    },
                    EndpointAccess::ReadWrite,
                )?
                .with_port_kind(PortKind::Synth),
            );
            for field in PatchField::ALL {
                let (minimum, maximum) = field.range();
                let mut endpoint = descriptor(
                    ["synths", track.name.as_str(), field.canonical_name()],
                    format!("{} {}", track.name, field.canonical_name()),
                    EndpointValueKind::Float,
                    EndpointAccess::ReadWrite,
                )?
                .with_port_kind(PortKind::Synth)
                .with_range(EndpointRange::new(
                    minimum.into(),
                    maximum.into(),
                    None,
                )?)?;
                if let Some(unit) = synth_field_unit(*field) {
                    endpoint = endpoint.with_unit(EndpointUnit::new(unit)?);
                }
                endpoints.push(endpoint);
            }
        }
    }
    Ok(())
}

fn synth_field_unit(field: PatchField) -> Option<&'static str> {
    match field {
        PatchField::Cutoff | PatchField::LfoRate => Some("Hz"),
        PatchField::Osc2Detune => Some("cents"),
        PatchField::DrumTune => Some("semitones"),
        PatchField::AmpAttack
        | PatchField::AmpDecay
        | PatchField::AmpRelease
        | PatchField::FiltAttack
        | PatchField::FiltDecay
        | PatchField::FiltRelease
        | PatchField::Portamento => Some("seconds"),
        _ => None,
    }
}

fn project_buses(
    buses: &[NamedTypedBus<'_>],
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for owner in buses {
        owner
            .bus
            .type_check()
            .map_err(|source| EndpointProjectionError::InvalidBus {
                name: owner.name.to_owned(),
                source,
            })?;
        endpoints.push(
            descriptor(
                ["buses", owner.name, "output"],
                format!("{} bus output", owner.name),
                EndpointValueKind::Text,
                EndpointAccess::ReadOnly,
            )?
            .with_port_kind(owner.bus.output_kind().clone()),
        );
    }
    Ok(())
}

fn project_plugins(
    facts: &EndpointOwnerFacts<'_>,
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for owner in facts.plugin_parameters {
        let track = facts
            .session
            .tracks
            .iter()
            .find(|track| track.name == owner.track_name)
            .expect("plugin owners were validated against unique session tracks");
        let port_kind = if track.output.starts_with("vst3:") {
            Some(PortKind::Vst3)
        } else if track.output.starts_with("clap:") {
            Some(PortKind::Clap)
        } else {
            None
        };
        for parameter in owner.parameters {
            let access = if parameter.flags.is_readonly {
                EndpointAccess::ReadOnly
            } else {
                EndpointAccess::ReadWrite
            };
            let step = parameter.flags.is_stepped.then_some(1.0);
            let mut endpoint = descriptor(
                [
                    "plugins".to_owned(),
                    owner.track_name.to_owned(),
                    parameter.id.to_string(),
                ],
                format!("{} {}", owner.track_name, parameter.name),
                EndpointValueKind::Float,
                access,
            )?
            .with_range(EndpointRange::new(
                parameter.min.into(),
                parameter.max.into(),
                step,
            )?)?;
            if let Some(kind) = port_kind.clone() {
                endpoint = endpoint.with_port_kind(kind);
            }
            endpoints.push(endpoint);
        }
    }
    Ok(())
}

fn project_devices(
    devices: &[ResolvedDeviceOwner<'_>],
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for owner in devices {
        let base = ["devices", owner.binding.name.as_str()];
        for (field, label) in [
            ("profile", "profile"),
            ("port", "port binding"),
            ("channel", "channel binding"),
        ] {
            endpoints.push(
                descriptor(
                    [base[0], base[1], field],
                    format!("{} {label}", owner.binding.name),
                    EndpointValueKind::Text,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(PortKind::Device),
            );
        }
        for role in &owner.profile.ports.role {
            endpoints.push(
                descriptor(
                    [
                        "devices",
                        owner.binding.name.as_str(),
                        "ports",
                        role.kind.as_str(),
                        role.direction.as_str(),
                        role.name_glob.as_str(),
                    ],
                    format!(
                        "{} {} {} port",
                        owner.binding.name, role.kind, role.direction
                    ),
                    EndpointValueKind::Text,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(PortKind::Midi),
            );
        }
        if let Some(capabilities) = owner.capabilities {
            for mapping in &capabilities.cc {
                let [minimum, maximum] = mapping.value_range;
                endpoints.push(
                    descriptor(
                        [
                            "devices",
                            owner.binding.name.as_str(),
                            "parameters",
                            mapping.param.as_str(),
                        ],
                        format!("{} {}", owner.binding.name, mapping.param),
                        EndpointValueKind::Integer,
                        EndpointAccess::ReadOnly,
                    )?
                    .with_port_kind(PortKind::Midi)
                    .with_range(EndpointRange::new(
                        minimum.into(),
                        maximum.into(),
                        Some(1.0),
                    )?)?,
                );
            }
        }
    }
    Ok(())
}

fn project_mappings(
    program: &Program,
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for statement in &program.statements {
        match statement {
            Stmt::MappingDecl {
                surface, is_bind, ..
            } => endpoints.push(descriptor(
                ["mappings", "surfaces", surface.as_str()],
                format!(
                    "{} {} mapping",
                    surface,
                    if *is_bind { "bound" } else { "declared" }
                ),
                EndpointValueKind::Text,
                EndpointAccess::ReadOnly,
            )?),
            Stmt::ParamMapping { host, param, .. } => endpoints.push(descriptor(
                ["mappings", "parameters", host.as_str(), param.as_str()],
                format!("{host} {param} mapping"),
                EndpointValueKind::Text,
                EndpointAccess::ReadOnly,
            )?),
            _ => {}
        }
    }
    Ok(())
}

fn project_routes(
    session: &Session,
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for route in &session.routes {
        endpoints.push(
            descriptor(
                [
                    "routes".to_owned(),
                    route.source.clone(),
                    route_filter_identity(&route.filter),
                    route_target_identity(&route.target),
                ],
                format!("{} input route", route.source),
                EndpointValueKind::Text,
                EndpointAccess::ReadOnly,
            )?
            .with_port_kind(PortKind::Midi),
        );
    }
    for (binding, route) in session.performance_routes.iter().enumerate() {
        let instance = format!("{}-{binding}", route.name);
        for control in &route.controls {
            endpoints.push(
                descriptor(
                    [
                        "performance".to_owned(),
                        route.source.clone(),
                        instance.clone(),
                        "gesture".to_owned(),
                        control.gesture.clone(),
                    ],
                    format!(
                        "{} ({})",
                        route.name,
                        neume_dsl::unparse::unparse_performance_control(control)
                    ),
                    EndpointValueKind::Text,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(if control.cv.is_some() {
                    PortKind::Cv
                } else {
                    PortKind::Midi
                }),
            );
        }
        for (lane, target) in route.table.lanes.iter().zip(&route.outputs) {
            endpoints.push(
                descriptor(
                    [
                        "performance".to_owned(),
                        route.source.clone(),
                        instance.clone(),
                        "output".to_owned(),
                        lane.clone(),
                    ],
                    format!("{} {lane} → {}", route.name, route_target_identity(target)),
                    EndpointValueKind::Text,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(PortKind::Midi),
            );
        }
    }
    Ok(())
}

fn route_filter_identity(filter: &RouteFilter) -> String {
    match filter {
        RouteFilter::Any => "any".to_owned(),
        RouteFilter::Note { range, channel } => format!(
            "note:{}:{}",
            range.map_or_else(|| "any".to_owned(), |(low, high)| format!("{low}-{high}")),
            channel.map_or_else(|| "any".to_owned(), |channel| format!("ch{channel}"))
        ),
        RouteFilter::Cc { number, channel } => format!(
            "cc:{number}:{}",
            channel.map_or_else(|| "any".to_owned(), |channel| format!("ch{channel}"))
        ),
    }
}

fn route_target_identity(target: &RouteTarget) -> String {
    match target {
        RouteTarget::Bus { name } => format!("bus:{name}"),
        RouteTarget::Param { host, name } => format!("param:{host}:{name}"),
        RouteTarget::Command { name } => format!("control:{name}"),
        RouteTarget::Scene { index } => format!("scene:{index}"),
        RouteTarget::SceneBank { scenes } => format!("scene-bank:{scenes:?}"),
        RouteTarget::LaunchClip { track, scene } => format!("launch:{track}:{scene}"),
    }
}

fn project_audio(
    catalog: &AudioDeviceCatalog,
    endpoints: &mut Vec<EndpointDescriptor>,
) -> Result<(), EndpointProjectionError> {
    for device in &catalog.devices {
        let scope = match device.identity_stability {
            AudioIdentityStability::BackendReportedPersistent => "persistent",
            AudioIdentityStability::EnumerationScoped => "enumeration_scoped",
        };
        for (field, label) in [
            ("display_name", "display name"),
            ("backend", "backend"),
            ("direction", "direction"),
        ] {
            endpoints.push(
                descriptor(
                    ["audio", "devices", scope, device.catalog_id.as_str(), field],
                    format!("{} {label}", device.display_name),
                    EndpointValueKind::Text,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(PortKind::Audio),
            );
        }
        for config in &device.configurations {
            let config_identity = audio_config_identity(config);
            let prefix = [
                "audio".to_owned(),
                "devices".to_owned(),
                scope.to_owned(),
                device.catalog_id.clone(),
                "configurations".to_owned(),
                config_identity,
            ];
            endpoints.push(
                descriptor(
                    prefix.iter().cloned().chain(["sample_format".to_owned()]),
                    format!("{} sample format", device.display_name),
                    EndpointValueKind::Text,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(PortKind::Audio),
            );
            endpoints.push(
                descriptor(
                    prefix.iter().cloned().chain(["channels".to_owned()]),
                    format!("{} channels", device.display_name),
                    EndpointValueKind::Integer,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(PortKind::Audio)
                .with_range(EndpointRange::new(
                    config.channels.into(),
                    config.channels.into(),
                    Some(1.0),
                )?)?,
            );
            endpoints.push(
                descriptor(
                    prefix.iter().cloned().chain(["sample_rate_hz".to_owned()]),
                    format!("{} sample rate", device.display_name),
                    EndpointValueKind::Integer,
                    EndpointAccess::ReadOnly,
                )?
                .with_port_kind(PortKind::Audio)
                .with_range(EndpointRange::new(
                    config.min_sample_rate_hz.into(),
                    config.max_sample_rate_hz.into(),
                    Some(1.0),
                )?)?
                .with_unit(EndpointUnit::new("Hz")?),
            );
            if let AudioBufferRange::Range {
                min_frames,
                max_frames,
            } = config.buffer_range
            {
                endpoints.push(
                    descriptor(
                        prefix.iter().cloned().chain(["buffer_frames".to_owned()]),
                        format!("{} buffer frames", device.display_name),
                        EndpointValueKind::Integer,
                        EndpointAccess::ReadOnly,
                    )?
                    .with_port_kind(PortKind::Audio)
                    .with_range(EndpointRange::new(
                        min_frames.into(),
                        max_frames.into(),
                        Some(1.0),
                    )?)?
                    .with_unit(EndpointUnit::new("frames")?),
                );
            }
        }
    }
    Ok(())
}

fn audio_config_identity(config: &neume_rt::AudioSupportedConfig) -> String {
    let direction = match config.direction {
        AudioDirection::Input => "input",
        AudioDirection::Output => "output",
        AudioDirection::Duplex => "duplex",
        AudioDirection::Unknown => "unknown",
    };
    let buffer = match config.buffer_range {
        AudioBufferRange::Range {
            min_frames,
            max_frames,
        } => format!("buffer-{min_frames}-{max_frames}"),
        AudioBufferRange::Unknown => "buffer-unknown".to_owned(),
    };
    format!(
        "{direction}:{}:{}:{}-{}:{buffer}",
        config.channels, config.sample_format, config.min_sample_rate_hz, config.max_sample_rate_hz
    )
}

fn descriptor<I, S>(
    segments: I,
    label: impl Into<String>,
    value_kind: EndpointValueKind,
    access: EndpointAccess,
) -> Result<EndpointDescriptor, EndpointProjectionError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    Ok(EndpointDescriptor::new(
        EndpointPath::from_segments(segments)?,
        label,
        value_kind,
        access,
    )?)
}

struct RuntimeTrack {
    index: usize,
    midi_channel: u8,
    output: String,
}

fn resolve_runtime_track(
    runtime: &LiveRuntime,
    track_name: &str,
) -> Result<RuntimeTrack, EndpointAdapterError> {
    runtime
        .with_world(|session, _| {
            let mut matches = session
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, track)| track.name == track_name);
            let Some((index, track)) = matches.next() else {
                return Err(EndpointAdapterError::MissingRuntimeOwner {
                    kind: "track",
                    identity: track_name.to_owned(),
                });
            };
            if matches.next().is_some() {
                return Err(EndpointAdapterError::AmbiguousRuntimeOwner {
                    kind: "track",
                    identity: track_name.to_owned(),
                });
            }
            Ok(RuntimeTrack {
                index,
                midi_channel: track.midi_channel,
                output: track.output.to_string(),
            })
        })
        .ok_or(EndpointAdapterError::RuntimeUnavailable)?
}

fn write_track(
    runtime: &LiveRuntime,
    track_name: &str,
    field: &str,
    value: &EndpointValue,
    path: &EndpointPath,
) -> Result<(), EndpointAdapterError> {
    let owner = resolve_runtime_track(runtime, track_name)?;
    let admitted = match (field, value) {
        ("volume_db", EndpointValue::Float(value)) => {
            runtime.try_set_volume(owner.index, to_f32(*value)?)
        }
        ("pan", EndpointValue::Float(value)) => runtime.try_set_pan(owner.index, to_f32(*value)?),
        ("mute", EndpointValue::Boolean(desired)) => runtime.try_set_mute(owner.index, *desired),
        ("solo", EndpointValue::Boolean(desired)) => runtime.try_set_solo(owner.index, *desired),
        ("arm", EndpointValue::Boolean(desired)) => runtime.try_set_arm(owner.index, *desired),
        ("stop", EndpointValue::Trigger) => runtime.try_stop_track(owner.index),
        _ => return Err(EndpointAdapterError::UnsupportedWrite(path.clone())),
    };
    require_runtime_admission(path, admitted)
}

fn write_runtime_parameter(
    runtime: &LiveRuntime,
    track_index: usize,
    track_name: &str,
    parameter: &str,
    value: f64,
    path: &EndpointPath,
) -> Result<(), EndpointAdapterError> {
    let parameter_id = runtime
        .plugin_lookup_param_id(track_index, parameter)
        .ok_or_else(|| EndpointAdapterError::MissingRuntimeParameter {
            track: track_name.to_owned(),
            parameter: parameter.to_owned(),
        })?;
    require_runtime_admission(
        path,
        runtime.try_set_plugin_param(track_index, parameter_id, to_f32(value)?),
    )
}

fn write_runtime_parameter_by_id(
    runtime: &LiveRuntime,
    track_index: usize,
    track_name: &str,
    parameter_id: u32,
    value: f64,
    path: &EndpointPath,
) -> Result<(), EndpointAdapterError> {
    let matches = runtime
        .plugin_params(track_index)
        .ok_or_else(|| EndpointAdapterError::MissingRuntimeOwner {
            kind: "plugin",
            identity: track_name.to_owned(),
        })?
        .into_iter()
        .filter(|parameter| parameter.id == parameter_id)
        .count();
    match matches {
        0 => {
            return Err(EndpointAdapterError::MissingRuntimeParameter {
                track: track_name.to_owned(),
                parameter: parameter_id.to_string(),
            });
        }
        1 => {}
        _ => {
            return Err(EndpointAdapterError::AmbiguousRuntimeOwner {
                kind: "plugin parameter id",
                identity: format!("{track_name}.{parameter_id}"),
            });
        }
    }
    require_runtime_admission(
        path,
        runtime.try_set_plugin_param(track_index, parameter_id, to_f32(value)?),
    )
}

fn require_runtime_admission(
    path: &EndpointPath,
    admitted: bool,
) -> Result<(), EndpointAdapterError> {
    if admitted {
        Ok(())
    } else {
        Err(EndpointAdapterError::RuntimeSaturated(path.clone()))
    }
}

fn to_f32(value: f64) -> Result<f32, EndpointAdapterError> {
    let converted = value as f32;
    if converted.is_finite() {
        Ok(converted)
    } else {
        Err(EndpointAdapterError::FloatConversion(value))
    }
}
