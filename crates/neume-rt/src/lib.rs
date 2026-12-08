//! Real-time runtime for neume.
//!
//! The runtime is split into four layers:
//!
//! - [Transport](neume_engine::Transport): sample-accurate transport state (tempo, meter,
//!   tick / frame clocks, play / stop). Atomic, lock-free.
//! - [Scheduler](neume_engine::Scheduler): a tick-sorted event queue that drains events
//!   into per-block batches with sub-block frame offsets.
//! - I/O sinks: [`midi_out::MidiSink`] (via `midir`),
//!   [`osc_out::OscSink`] (via `rosc` + UDP), and
//!   [`audio_out::AudioSink`] (via `cpal`).
//! - [`engine::Engine`]: the high-level coordinator that owns a
//!   transport, a scheduler, and the sinks; one call to
//!   [`engine::Engine::pump_block`] advances the transport, drains
//!   the scheduler for the block, and routes each event to the
//!   matching sink.
//!
//! The intended driver is the audio callback: [`audio_out::open`]
//! sets up `cpal` so each output buffer triggers one pump.

#![doc(html_root_url = "https://docs.rs/neume-rt/0.3.0")]

pub mod async_audio_bridge;
pub mod audio_catalog;
pub mod audio_channel_map;
pub mod audio_in;
pub mod audio_out;
pub mod audio_profile;
pub mod audio_recovery;
pub mod clap_host;
pub mod clock_domain;
pub mod discovery;
pub mod engine;
pub mod latency_calibration;
pub mod link;
pub mod midi_clock;
pub mod midi_in;
pub mod midi_out;
pub mod osc_out;
pub mod plugin;
pub mod plugin_host;
pub mod plugin_window;
pub mod pulse;
pub mod retune;
pub mod stream_source;
pub mod voice_clock;
pub mod vst3_host;
pub mod vst3_preset;

pub use async_audio_bridge::{
    AsyncBridgeConfig, AsyncBridgeConsumer, AsyncBridgeError, AsyncBridgeProducer,
    AsyncBridgeSnapshot, AsyncBridgeTelemetry, AsyncBridgeTuning, BridgePushResult,
    bounded_async_audio_bridge,
};
pub use audio_catalog::{
    AUDIO_DEVICE_CATALOG_SCHEMA_VERSION, AudioAvailability, AudioBufferRange, AudioCatalogIssue,
    AudioDefaultStatus, AudioDeviceCatalog, AudioDeviceDescriptor, AudioDirection,
    AudioIdentityStability, AudioSupportedConfig, display_name_matches, enumerate_audio_devices,
};
pub use audio_channel_map::{
    AudioBusChannel, AudioChannelMapError, AudioChannelPolarity, HardwareInputChannelMap,
    HardwareInputChannelRoute,
};
pub use audio_in::{AudioInError, AudioInput, LoopRecorder, RingConsumer};
pub use audio_out::{
    AudioError, AudioSink, AudioTelemetry, AudioTelemetrySnapshot, BlockFn, BlockWindow,
    silent_block_fn,
};
pub use audio_profile::{
    AUDIO_PROFILE_SCHEMA_VERSION, ActiveAudioIo, AudioChannelBinding, AudioChannelRole,
    AudioChannelRoleRequest, AudioDeviceFallback, AudioDeviceIdentity, AudioDuplexClockPolicy,
    AudioEndpointOverrides, AudioFallbackAction, AudioFallbackApplied, AudioFallbackPolicy,
    AudioFieldSource, AudioInputFallback, AudioInvocationOverrides, AudioNegotiationReport,
    AudioOpenPlan, AudioPlanOpenError, AudioProfile, AudioProfileError, AudioProfileField,
    AudioSampleFormat, AudioSourceIntent, AudioStreamRequest, BufferSizeFallback, ChannelFallback,
    NegotiatedAudioConfiguration, NegotiatedAudioEndpoint, PreparedAudioEndpoint, PreparedAudioIo,
    ResolvedAudioField, ResolvedAudioRequest, ResolvedAudioStreamRequest, SampleFormatFallback,
    SampleRateFallback, resolve_and_negotiate,
};
pub use audio_recovery::{
    AudioFaultIncident, AudioFaultKind, AudioRecoveryApproval, AudioRecoveryCompletion,
    AudioRecoveryCoordinator, AudioRecoveryError, AudioRecoveryPermit, AudioRecoveryProbe,
    AudioRecoveryReport, MissingAudioEndpoint, ensure_recovery_processing_compatible,
    probe_exact_plan,
};
pub use clap_host::ClapHost;
pub use clock_domain::{
    ClockDriftMeter, ClockDriftSnapshot, DuplexClockError, DuplexClockMode, DuplexClockPlan,
    SplitClockPolicy,
};
/// Re-export of cpal so downstream crates can pass a `&cpal::Host` to
/// [`AudioSink::open_with_device`] without taking a direct dependency.
pub use cpal;
pub use discovery::{
    PluginCategory, PluginDescriptor, PluginFormat, PresetDescriptor, enumerate_plugins,
    enumerate_plugins_in, enumerate_presets, enumerate_presets_for,
};
pub use engine::{Engine, EngineError};
pub use latency_calibration::{
    CallbackLatencyMeter, CallbackLatencyObservation, CallbackLatencySnapshot,
    CallbackLatencyTelemetry, LatencyCalibrationError, MAX_ROUND_TRIP_TRIALS, RoundTripCalibration,
    RoundTripCalibrationConfig, RoundTripCalibrator, RoundTripTrial,
    cpal_input_device_latency_frames, cpal_output_device_latency_frames,
};
pub use link::{DEFAULT_QUANTUM, LinkProvider, LinkProviderError, LinkSnapshot, LinkSync};
pub use midi_clock::{
    ClockInPll, ClockInSnapshot, ClockOutScheduler, ClockRole, DriftAction, MIDI_CLOCK,
    MIDI_CONTINUE, MIDI_SPP, MIDI_START, MIDI_STOP, MidiClockConfig, decode_spp, drift_decision,
    encode_spp, pump_master_block, spp_sixteenths_to_tick, tick_to_spp_sixteenths,
};
pub use midi_in::{
    MidiInError, MidiInput, MidiInputDrain, MidiInputEvent, MidiInputEventClock,
    MidiMessage as MidiInputMessage, list_input_ports,
};
pub use midi_out::{MidiError, MidiMessage, MidiSink, list_output_ports};
pub use osc_out::{
    DecodedOscMessage, OscDatagramError, OscDecodeLimits, OscError, OscIngressMessage, OscInput,
    OscInputAuthorization, OscInputConfig, OscInputLimits, OscInputMonitor, OscInputOpenError,
    OscInputReceiveError, OscInputSnapshot, OscSink, decode_osc_datagram,
};
pub use plugin::{
    PluginError, clap_load_entry, default_clap_search_paths, default_search_paths,
    default_vst3_search_paths, discover_plugins, scan_directory, vst3_load_entry,
};
pub use plugin_host::{
    MAX_PLUGIN_STATE_BYTES, OpaquePluginState, PluginEvent, PluginHost, PluginHostError,
    PluginParam, PluginParamFlags, PluginStateFormat, PluginStateIdentity, PluginWindowHandle,
};
pub use plugin_window::{
    WindowId, WindowManagerHandle, WindowManagerSendError, WindowRequest, run_main_thread,
};
pub use pulse::{ClockAuthority, MidiClockPulse, PulseClock, PulseFrame, PulseSource};
pub use retune::{ChannelPool, RetuneError, retune, try_retune};
/// Re-export of rosc so downstream crates can build and decode the
/// [`rosc::OscMessage`] values that flow through [`osc_out::OscSink`]
/// without taking a direct dependency.
pub use rosc;
pub use stream_source::StreamSource;
pub use voice_clock::{ClockTransferError, ClockedSource, TRANSFER_HORIZON_TICKS, VoiceClock};
pub use vst3_host::Vst3Host;
pub use vst3_preset::{PresetError, Vst3Preset, load_vst3_preset, parse_vst3_preset};
