//! Acceptance tests for the immutable live endpoint namespace adapter.

use std::str::FromStr;
use std::time::{Duration, Instant};

use neume_bus::{
    EndpointAccess, EndpointPath, EndpointValue, EndpointValueKind, PortKind, TypedBus,
};
use neume_devices::{CCMapping, CapabilitySet, DeviceProfile, PortRole, PortRoles};
use neume_dsl::ast::{RouteFilter, RouteTarget};
use neume_live::builtin_synth_host::BuiltinSynthHost;
use neume_live::{
    DeviceBinding, EndpointAdapterError, EndpointOwnerFacts, EndpointProjectionError, InputRoute,
    LivePlugins, LiveRuntime, NamedTypedBus, PluginParameterOwner, ResolvedDeviceOwner,
    RuntimeOptions, Session, Track, project_endpoint_namespace, write_endpoint,
};
use neume_rt::{
    AudioAvailability, AudioBufferRange, AudioDefaultStatus, AudioDeviceCatalog,
    AudioDeviceDescriptor, AudioDirection, AudioIdentityStability, AudioSupportedConfig,
    ClockAuthority, PluginParam, PluginParamFlags,
};

fn parameter(name: &str, value: f32) -> PluginParam {
    parameter_with_id(41, name, value)
}

fn parameter_with_id(id: u32, name: &str, value: f32) -> PluginParam {
    PluginParam {
        id,
        name: name.to_owned(),
        min: 20.0,
        max: 20_000.0,
        default: 440.0,
        value,
        flags: PluginParamFlags {
            is_automatable: true,
            ..PluginParamFlags::default()
        },
    }
}

fn catalog() -> AudioDeviceCatalog {
    let configuration = AudioSupportedConfig {
        direction: AudioDirection::Output,
        channels: 2,
        sample_format: "f32".to_owned(),
        min_sample_rate_hz: 44_100,
        max_sample_rate_hz: 96_000,
        buffer_range: AudioBufferRange::Range {
            min_frames: 64,
            max_frames: 1024,
        },
    };
    let device = |catalog_id: &str, identity_stability| AudioDeviceDescriptor {
        catalog_id: catalog_id.to_owned(),
        backend_device_id: matches!(
            identity_stability,
            AudioIdentityStability::BackendReportedPersistent
        )
        .then(|| format!("backend:{catalog_id}")),
        identity_stability,
        backend: "test-backend".to_owned(),
        direction: AudioDirection::Output,
        display_name: format!("Interface {catalog_id}"),
        availability: AudioAvailability::Available,
        default_input: AudioDefaultStatus::NotDefault,
        default_output: AudioDefaultStatus::NotDefault,
        configurations: vec![configuration.clone()],
    };
    AudioDeviceCatalog {
        schema_version: 1,
        devices: vec![
            device(
                "persistent-id",
                AudioIdentityStability::BackendReportedPersistent,
            ),
            device(
                "enumerated-row-2",
                AudioIdentityStability::EnumerationScoped,
            ),
        ],
        issues: Vec::new(),
    }
}

fn project_fixture(plugin_value: f32, plugin_default: f32) -> neume_bus::EndpointNamespace {
    let mut session = Session::new("endpoint fixture");
    session.add_track(Track::audio("recording", 0));
    let mut synth = Track::midi("lead synth", 0);
    synth.output = "synth:soft_lead".into();
    synth.midi_channel = 3;
    session.add_track(synth);
    let binding = DeviceBinding {
        name: "controller/main".to_owned(),
        profile: "vendor/controller".to_owned(),
        port: Some("Controller MIDI".to_owned()),
        channel: Some(1),
    };
    session.devices.push(binding.clone());
    session.routes.push(InputRoute {
        cc_map: None,
        cc_state: 0,
        cc_selection: None,
        source: "keys/front".to_owned(),
        filter: RouteFilter::Note {
            range: Some((36, 84)),
            channel: Some(1),
        },
        target: RouteTarget::Param {
            host: "lead synth".to_owned(),
            name: "cutoff".to_owned(),
        },
    });

    let midi_to_synth = TypedBus::Series {
        left: Box::new(TypedBus::Hole {
            kind: PortKind::Midi,
        }),
        right: Box::new(TypedBus::Sink {
            name: "lead synth".to_owned(),
            kind: PortKind::Synth,
        }),
    };
    let audio_bus = TypedBus::Sink {
        name: "main output".to_owned(),
        kind: PortKind::Audio,
    };
    let buses = [
        NamedTypedBus {
            name: "lead bus",
            bus: &midi_to_synth,
        },
        NamedTypedBus {
            name: "main bus",
            bus: &audio_bus,
        },
    ];

    let mut plugin = parameter("Filter/Cutoff", plugin_value);
    plugin.default = plugin_default;
    let parameters = [plugin];
    let plugin_owners = [PluginParameterOwner {
        track_name: "lead synth",
        parameters: &parameters,
    }];

    let profile = DeviceProfile {
        name: "vendor/controller".to_owned(),
        ports: PortRoles {
            role: vec![
                PortRole {
                    kind: "control_surface".to_owned(),
                    name_glob: "Controller MIDI".to_owned(),
                    direction: "duplex".to_owned(),
                },
                PortRole {
                    kind: "control_surface".to_owned(),
                    name_glob: "Controller DAW".to_owned(),
                    direction: "duplex".to_owned(),
                },
            ],
        },
        ..DeviceProfile::default()
    };
    let capabilities = CapabilitySet {
        cc: vec![CCMapping {
            param: "macro/brightness".to_owned(),
            cc: Some(74),
            nrpn_msb: None,
            nrpn_lsb: None,
            value_range: [0, 127],
        }],
        ..CapabilitySet::default()
    };
    let resolved_devices = [ResolvedDeviceOwner {
        binding: &binding,
        profile: &profile,
        capabilities: Some(&capabilities),
    }];

    let program = neume_dsl::parse(concat!(
        "mapping controller :=\n",
        "    pad 1 -> lead\n",
        "param lead.cutoff = 0.5\n",
    ))
    .expect("mapping fixture parses");
    let audio_catalog = catalog();
    project_endpoint_namespace(&EndpointOwnerFacts {
        session: &session,
        typed_buses: &buses,
        plugin_parameters: &plugin_owners,
        resolved_devices: &resolved_devices,
        program: &program,
        audio_catalog: &audio_catalog,
    })
    .expect("comprehensive owner facts project")
}

fn path(source: &str) -> EndpointPath {
    EndpointPath::from_str(source).expect("test path is canonical")
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < f64::EPSILON,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn comprehensive_fixture_projects_every_owner_family() {
    let namespace = project_fixture(1_200.0, 440.0);
    let paths = namespace
        .endpoints()
        .iter()
        .map(|endpoint| endpoint.path().to_string())
        .collect::<Vec<_>>();
    assert!(paths.windows(2).all(|pair| pair[0] < pair[1]));

    for family in [
        "/transport/",
        "/clock/",
        "/tracks/",
        "/synths/",
        "/buses/",
        "/plugins/",
        "/devices/",
        "/mappings/",
        "/routes/",
        "/audio/",
    ] {
        assert!(
            paths.iter().any(|candidate| candidate.starts_with(family)),
            "missing {family} family"
        );
    }

    let pan = namespace
        .get(&path("/tracks/recording/pan"))
        .expect("track pan");
    assert_eq!(pan.value_kind(), &EndpointValueKind::Float);
    assert_eq!(pan.access(), EndpointAccess::ReadWrite);
    assert_close(pan.range().expect("pan range").minimum(), -1.0);
    assert_close(pan.range().expect("pan range").maximum(), 1.0);

    let synth_cutoff = namespace
        .get(&path("/synths/lead%20synth/cutoff"))
        .expect("synth cutoff");
    assert_eq!(synth_cutoff.port_kind(), Some(&PortKind::Synth));
    assert_eq!(synth_cutoff.unit().expect("cutoff unit").as_str(), "Hz");
    assert_close(synth_cutoff.range().expect("cutoff range").minimum(), 20.0);
    assert_close(
        synth_cutoff.range().expect("cutoff range").maximum(),
        20_000.0,
    );

    let plugin = namespace
        .get(&path("/plugins/lead%20synth/41"))
        .expect("plugin parameter");
    assert_close(plugin.range().expect("plugin range").minimum(), 20.0);
    assert_close(plugin.range().expect("plugin range").maximum(), 20_000.0);

    let device_parameter = namespace
        .get(&path(
            "/devices/controller%2Fmain/parameters/macro%2Fbrightness",
        ))
        .expect("resolved CC capability");
    assert_eq!(device_parameter.port_kind(), Some(&PortKind::Midi));
    assert_eq!(device_parameter.value_kind(), &EndpointValueKind::Integer);
    assert_close(device_parameter.range().expect("CC range").maximum(), 127.0);
    let device_ports = namespace
        .endpoints()
        .iter()
        .filter(|endpoint| {
            endpoint
                .path()
                .to_string()
                .starts_with("/devices/controller%2Fmain/ports/control_surface/duplex/")
        })
        .map(|endpoint| endpoint.path().to_string())
        .collect::<Vec<_>>();
    assert_eq!(device_ports.len(), 2);
    assert!(
        device_ports
            .iter()
            .any(|path| path.ends_with("/Controller%20MIDI"))
    );
    assert!(
        device_ports
            .iter()
            .any(|path| path.ends_with("/Controller%20DAW"))
    );

    let bus = namespace
        .get(&path("/buses/lead%20bus/output"))
        .expect("typed bus");
    assert_eq!(bus.port_kind(), Some(&PortKind::Synth));
    assert!(PortKind::Midi.can_flow_to(bus.port_kind().expect("bus kind")));
    assert!(!PortKind::Audio.can_flow_to(bus.port_kind().expect("bus kind")));

    let route = namespace
        .endpoints()
        .iter()
        .find(|endpoint| endpoint.path().to_string().starts_with("/routes/"))
        .expect("route");
    assert_eq!(route.port_kind(), Some(&PortKind::Midi));

    let audio_config = namespace
        .endpoints()
        .iter()
        .find(|endpoint| endpoint.path().to_string().ends_with("/sample_rate_hz"))
        .expect("audio sample-rate descriptor");
    assert_eq!(audio_config.port_kind(), Some(&PortKind::Audio));
    assert_eq!(
        audio_config.unit().expect("sample-rate unit").as_str(),
        "Hz"
    );
}

#[test]
fn projection_ignores_plugin_current_and_default_values() {
    assert_eq!(
        project_fixture(21.0, 30.0),
        project_fixture(19_999.0, 12_345.0)
    );

    let json = serde_json::to_value(project_fixture(440.0, 880.0)).expect("serialize namespace");
    for descriptor in json["endpoints"].as_array().expect("endpoint array") {
        let object = descriptor.as_object().expect("descriptor object");
        assert!(!object.contains_key("value"));
        assert!(!object.contains_key("current_value"));
        assert!(!object.contains_key("default"));
        assert!(!object.contains_key("runtime"));
        assert!(!object.contains_key("revision"));
    }
}

#[test]
fn enumeration_scoped_audio_identity_stays_qualified_and_canonical() {
    let namespace = project_fixture(440.0, 440.0);
    let endpoint = namespace
        .endpoints()
        .iter()
        .find(|endpoint| {
            endpoint
                .path()
                .to_string()
                .contains("/enumeration_scoped/enumerated-row-2/")
        })
        .expect("enumeration-scoped audio endpoint");
    let encoded = endpoint.path().to_string();
    assert_eq!(
        encoded.parse::<EndpointPath>().expect("canonical path"),
        *endpoint.path()
    );
    assert!(!encoded.contains("/persistent/enumerated-row-2/"));
}

#[test]
fn duplicate_and_invalid_owner_facts_are_rejected() {
    let program = neume_dsl::Program::default();
    let audio_catalog = AudioDeviceCatalog {
        schema_version: 1,
        devices: Vec::new(),
        issues: Vec::new(),
    };

    let mut duplicate_tracks = Session::new("duplicates");
    duplicate_tracks.add_track(Track::audio("same", 0));
    duplicate_tracks.add_track(Track::midi("same", 0));
    let error = project_endpoint_namespace(&EndpointOwnerFacts {
        session: &duplicate_tracks,
        typed_buses: &[],
        plugin_parameters: &[],
        resolved_devices: &[],
        program: &program,
        audio_catalog: &audio_catalog,
    })
    .expect_err("duplicate tracks are ambiguous");
    assert!(matches!(
        error,
        EndpointProjectionError::DuplicateOwnerIdentity { kind: "track", .. }
    ));

    let session = Session::new("invalid bus");
    let invalid_bus = TypedBus::Series {
        left: Box::new(TypedBus::Hole {
            kind: PortKind::Midi,
        }),
        right: Box::new(TypedBus::Sink {
            name: "speakers".to_owned(),
            kind: PortKind::Audio,
        }),
    };
    let buses = [NamedTypedBus {
        name: "bad",
        bus: &invalid_bus,
    }];
    let error = project_endpoint_namespace(&EndpointOwnerFacts {
        session: &session,
        typed_buses: &buses,
        plugin_parameters: &[],
        resolved_devices: &[],
        program: &program,
        audio_catalog: &audio_catalog,
    })
    .expect_err("MIDI must not flow directly to audio");
    assert!(matches!(error, EndpointProjectionError::InvalidBus { .. }));
}

#[test]
fn plugin_paths_use_existing_ids_not_mutable_or_duplicate_display_names() {
    let mut session = Session::new("plugin identity");
    let mut track = Track::midi("instrument", 0);
    track.output = "vst3:test".into();
    session.add_track(track);
    let program = neume_dsl::Program::default();
    let audio_catalog = AudioDeviceCatalog {
        schema_version: 1,
        devices: Vec::new(),
        issues: Vec::new(),
    };

    let first_parameters = [
        parameter_with_id(7, "Shared name", 440.0),
        parameter_with_id(8, "Shared name", 880.0),
    ];
    let first_owners = [PluginParameterOwner {
        track_name: "instrument",
        parameters: &first_parameters,
    }];
    let first = project_endpoint_namespace(&EndpointOwnerFacts {
        session: &session,
        typed_buses: &[],
        plugin_parameters: &first_owners,
        resolved_devices: &[],
        program: &program,
        audio_catalog: &audio_catalog,
    })
    .expect("duplicate display names are not duplicate identities");
    let first_paths = first
        .endpoints()
        .iter()
        .filter(|endpoint| endpoint.path().to_string().starts_with("/plugins/"))
        .map(|endpoint| endpoint.path().clone())
        .collect::<Vec<_>>();
    assert_eq!(
        first_paths,
        vec![path("/plugins/instrument/7"), path("/plugins/instrument/8")]
    );

    let renamed_parameters = [
        parameter_with_id(7, "Renamed cutoff", 440.0),
        parameter_with_id(8, "Shared name", 880.0),
    ];
    let renamed_owners = [PluginParameterOwner {
        track_name: "instrument",
        parameters: &renamed_parameters,
    }];
    let renamed = project_endpoint_namespace(&EndpointOwnerFacts {
        session: &session,
        typed_buses: &[],
        plugin_parameters: &renamed_owners,
        resolved_devices: &[],
        program: &program,
        audio_catalog: &audio_catalog,
    })
    .expect("renamed display label projects");
    let renamed_paths = renamed
        .endpoints()
        .iter()
        .filter(|endpoint| endpoint.path().to_string().starts_with("/plugins/"))
        .map(|endpoint| endpoint.path().clone())
        .collect::<Vec<_>>();
    assert_eq!(renamed_paths, first_paths);
    assert!(
        renamed
            .get(&path("/plugins/instrument/7"))
            .expect("stable ID path")
            .label()
            .contains("Renamed cutoff")
    );

    let duplicate_ids = [
        parameter_with_id(7, "One", 440.0),
        parameter_with_id(7, "Two", 880.0),
    ];
    let duplicate_owners = [PluginParameterOwner {
        track_name: "instrument",
        parameters: &duplicate_ids,
    }];
    let error = project_endpoint_namespace(&EndpointOwnerFacts {
        session: &session,
        typed_buses: &[],
        plugin_parameters: &duplicate_owners,
        resolved_devices: &[],
        program: &program,
        audio_catalog: &audio_catalog,
    })
    .expect_err("duplicate stable IDs are ambiguous");
    assert!(matches!(
        error,
        EndpointProjectionError::DuplicateOwnerIdentity {
            kind: "plugin parameter id",
            ..
        }
    ));
}

#[test]
fn descriptor_validation_precedes_any_live_write() {
    let namespace = project_fixture(440.0, 440.0);
    let pan = namespace
        .get(&path("/tracks/recording/pan"))
        .expect("pan endpoint");
    assert!(pan.validate_write(&EndpointValue::Float(0.5)).is_ok());
    assert!(pan.validate_write(&EndpointValue::Float(2.0)).is_err());
    assert!(pan.validate_write(&EndpointValue::Boolean(true)).is_err());

    let bus = namespace
        .get(&path("/buses/main%20bus/output"))
        .expect("read-only bus endpoint");
    assert!(
        bus.validate_write(&EndpointValue::Text("audio".into()))
            .is_err()
    );
}

#[test]
fn endpoint_adapter_source_has_no_mirrored_state_or_control_operation_type() {
    let source = include_str!("../src/endpoint.rs");
    assert!(!source.contains("Command::"));
    assert!(!source.contains("enum EndpointCommand"));
    assert!(!source.contains("struct EndpointRegistry"));
    assert!(!source.contains("current_value:"));
    assert!(!source.contains("runtime_handle:"));
    assert!(!source.contains("Box<dyn Fn"));
}

#[test]
fn writes_resolve_current_track_identity_and_call_typed_runtime_methods() {
    let mut session = Session::new("write adapter");
    let mut track = Track::midi("live lead", 0);
    track.output = "synth:soft_lead".into();
    track.midi_channel = 2;
    session.add_track(track);
    let owner_session = session.clone();

    let host = BuiltinSynthHost::new("soft_lead", 2).expect("registered preset");
    let mut plugins = LivePlugins::empty_for(1);
    plugins.instruments[0] = Some(Box::new(host));
    let Ok(runtime) = LiveRuntime::start_with_plugins(
        session,
        plugins,
        &RuntimeOptions {
            enable_builtin_synth: false,
            ..RuntimeOptions::default()
        },
    ) else {
        return;
    };

    let parameters = [parameter_with_id(0, "cutoff", 440.0)];
    let plugin_owners = [PluginParameterOwner {
        track_name: "live lead",
        parameters: &parameters,
    }];
    let program = neume_dsl::Program::default();
    let audio_catalog = AudioDeviceCatalog {
        schema_version: 1,
        devices: Vec::new(),
        issues: Vec::new(),
    };
    let facts = EndpointOwnerFacts {
        session: &owner_session,
        typed_buses: &[],
        plugin_parameters: &plugin_owners,
        resolved_devices: &[],
        program: &program,
        audio_catalog: &audio_catalog,
    };

    let activation_deadline = Instant::now() + Duration::from_millis(750);
    while runtime.snapshot().block_count < 2 {
        assert!(
            Instant::now() < activation_deadline,
            "live plugin host did not activate"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    write_endpoint(
        &runtime,
        &facts,
        &path("/tracks/live%20lead/volume_db"),
        &EndpointValue::Float(-9.0),
    )
    .expect("volume write lowers");
    write_endpoint(
        &runtime,
        &facts,
        &path("/tracks/live%20lead/mute"),
        &EndpointValue::Boolean(true),
    )
    .expect("mute write lowers");
    write_endpoint(
        &runtime,
        &facts,
        &path("/transport/bpm"),
        &EndpointValue::Float(137.0),
    )
    .expect("tempo write lowers");
    write_endpoint(
        &runtime,
        &facts,
        &path("/clock/authority"),
        &EndpointValue::Enum("midi_clock".to_owned()),
    )
    .expect("clock authority write lowers");
    write_endpoint(
        &runtime,
        &facts,
        &path("/synths/live%20lead/cutoff"),
        &EndpointValue::Float(2_000.0),
    )
    .expect("synth parameter write lowers");
    write_endpoint(
        &runtime,
        &facts,
        &path("/plugins/live%20lead/0"),
        &EndpointValue::Float(1_800.0),
    )
    .expect("plugin parameter ID write lowers");

    let deadline = Instant::now() + Duration::from_millis(750);
    loop {
        let track_updated = runtime
            .with_world(|session, _| {
                (session.tracks[0].volume_db - -9.0).abs() < f32::EPSILON && session.tracks[0].mute
            })
            .unwrap_or(false);
        let tempo_updated = (runtime.snapshot().bpm - 137.0).abs() < f64::EPSILON;
        let authority_updated = runtime.clock_authority() == ClockAuthority::MidiClock;
        let synth_updated = runtime
            .plugin_params(0)
            .and_then(|parameters| {
                parameters
                    .into_iter()
                    .find(|parameter| parameter.name == "cutoff")
            })
            .is_some_and(|parameter| (parameter.value - 1_800.0).abs() < 0.01);
        if track_updated && tempo_updated && authority_updated && synth_updated {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "typed endpoint writes did not settle: track={track_updated}, tempo={tempo_updated}, authority={authority_updated}, synth={synth_updated}, bpm={}, clock={:?}, params={:?}",
            runtime.snapshot().bpm,
            runtime.clock_authority(),
            runtime.plugin_params(0),
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let error = write_endpoint(
        &runtime,
        &facts,
        &path("/buses/nonexistent/output"),
        &EndpointValue::Text("audio".to_owned()),
    )
    .expect_err("unknown path is rejected");
    assert!(matches!(error, EndpointAdapterError::UnknownEndpoint(_)));
}
