//! Audio-thread plugin host trait shared by the CLAP and VST3
//! integrations.
//!
//! # Audio-thread safety
//!
//! [`PluginHost::process`] and [`PluginHost::set_drum_modifiers`] are
//! audio-thread safe: implementations must not allocate, lock, or
//! make blocking system calls inside them. [`PluginHost::activate`]
//! and [`PluginHost::deactivate`] are the lifecycle entry points and
//! are explicitly **not** audio-thread safe: they may allocate audio
//! buffers, run the plugin's `init` / `activate` callbacks (which in
//! turn may call into the platform), and may take locks inside the
//! plugin implementation. Drive both from a non-realtime thread and
//! send the activated host to the audio thread via the existing
//! command-channel pattern in `neume_live::runtime`.
//!
//! [`PluginHost::params`], [`PluginHost::set_param`],
//! [`PluginHost::get_param`], and [`PluginHost::lookup_param_id`] are
//! parameter-introspection / control entry points. They are also not
//! audio-thread safe in the strict sense (they allocate or take the
//! plugin's parameter lock), and are intended to be driven from the
//! same coordination thread that owns `activate` / `deactivate`.
//! Parameter automation that must arrive in-band with audio
//! processing uses [`PluginEvent::ParamValue`] inside the events slice
//! passed to [`PluginHost::process`].
//!
//! [`PluginHost::capture_state`] and [`PluginHost::restore_state`] are also
//! control-thread operations. They may call native plug-in code and perform
//! bounded allocation, so the owner must exclude audio processing while they
//! run. Neume treats their payloads as opaque bytes and checks format,
//! identity, and size before restoration.
//!
//! Plugins may post messages (parameter automation tail, log lines,
//! GUI updates) back to the host. Those callbacks are routed through
//! a non-realtime worker; the audio thread only ever sees the
//! [`PluginHost`] trait surface.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Append an already activated native plugin to an engine insert chain.
///
/// The host must be active at the chain's sample rate. The chain supplies
/// one stereo frame at a time and retains the input if processing fails.
pub fn append_plugin_insert(
    chain: &mut neume_engine::effect::EffectChain,
    name: impl Into<String>,
    mut host: Box<dyn PluginHost>,
) {
    chain.push_processor(name, move |left, right| {
        let input = [*left, *right];
        let mut output = [0.0; 2];
        if host.process(&input, &mut output, &[]).is_ok() {
            [*left, *right] = output;
        }
    });
}

/// Hard ceiling for one plugin's opaque project-state payload.
pub const MAX_PLUGIN_STATE_BYTES: usize = 16 * 1024 * 1024;

/// Native format that owns an opaque plugin-state payload.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PluginStateFormat {
    /// CLAP `clap.state` bytes.
    Clap,
    /// VST3 component and controller state framed by the VST3 host.
    Vst3,
}

/// Exact native identity to which an opaque payload belongs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginStateIdentity {
    /// Native plugin format.
    pub format: PluginStateFormat,
    /// CLAP plugin id or normalized VST3 class id.
    pub stable_id: String,
}

/// Bounded bytes emitted and consumed only by the native plugin host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpaquePluginState {
    /// Native identity checked before restore.
    pub identity: PluginStateIdentity,
    /// Opaque native bytes. Neume does not interpret plugin content.
    pub payload: Vec<u8>,
}

/// Lock-free per-parameter value cache.
///
/// The plugin host writes each parameter's last-processed value here
/// from inside [`PluginHost::process`] (the audio thread) with plain
/// relaxed atomic stores. Control-side display code clones the `Arc`
/// returned by [`PluginHost::param_value_cache`] and reads the value
/// with [`ParamValueCache::get`], so a live automated value reaches the
/// UI without a COM call or the audio-world lock.
///
/// Values are held as `f32` bit patterns in an [`AtomicU32`]. The set of
/// parameter ids is fixed when the cache is built: a plugin's parameter
/// list only changes across a re-activation, and the host rebuilds the
/// cache there. `store` and `get` therefore never allocate, which is
/// what makes `store` legal on the audio thread.
#[derive(Debug, Default)]
pub struct ParamValueCache {
    entries: Vec<ParamValueSlot>,
}

#[derive(Debug)]
struct ParamValueSlot {
    id: u32,
    bits: AtomicU32,
}

impl ParamValueCache {
    /// Build a cache seeded from `(id, value)` pairs, one slot per id in
    /// iteration order. A repeated id overwrites the earlier slot's seed
    /// value rather than adding a second slot.
    #[must_use]
    pub fn new(seed: impl IntoIterator<Item = (u32, f32)>) -> Self {
        let mut entries: Vec<ParamValueSlot> = Vec::new();
        for (id, value) in seed {
            if let Some(slot) = entries.iter().find(|s| s.id == id) {
                slot.bits.store(value.to_bits(), Ordering::Relaxed);
            } else {
                entries.push(ParamValueSlot {
                    id,
                    bits: AtomicU32::new(value.to_bits()),
                });
            }
        }
        Self { entries }
    }

    /// Store the last-processed value for `id`. Audio-thread safe: a
    /// linear id lookup plus one relaxed atomic store, no allocation.
    /// An id the cache was not built with is ignored, so a host may call
    /// this unconditionally as it applies parameter changes.
    pub fn store(&self, id: u32, value: f32) {
        if let Some(slot) = self.entries.iter().find(|s| s.id == id) {
            slot.bits.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    /// Read the last-processed value for `id`, or `None` when the id is
    /// not in the cache.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<f32> {
        self.entries
            .iter()
            .find(|s| s.id == id)
            .map(|s| f32::from_bits(s.bits.load(Ordering::Relaxed)))
    }

    /// Number of parameters the cache tracks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when the cache tracks no parameters.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Per-block plugin event delivered to [`PluginHost::process`].
///
/// `frame` is the sample offset inside the block at which the event
/// should fire. The host implementation translates this into the
/// plugin format's native event representation (CLAP `clap_event_*`
/// or VST3 `Event` / `IParameterChanges`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PluginEvent {
    /// MIDI note-on.
    NoteOn {
        /// Channel, 0-15.
        channel: u8,
        /// MIDI note number.
        key: u8,
        /// Velocity, 0-127.
        velocity: u8,
        /// Sample offset inside the block.
        frame: u32,
    },
    /// MIDI note-off.
    NoteOff {
        /// Channel, 0-15.
        channel: u8,
        /// MIDI note number.
        key: u8,
        /// Sample offset inside the block.
        frame: u32,
    },
    /// MIDI continuous controller.
    Cc {
        /// Channel, 0-15.
        channel: u8,
        /// Controller number, 0-127.
        cc: u8,
        /// Controller value, 0-127.
        value: u8,
        /// Sample offset inside the block.
        frame: u32,
    },
    /// MIDI pitch bend. `value` is signed and centered at zero;
    /// `-8192` is full-down, `0` is centered, `+8191` is full-up.
    /// Hosts map this to MIDI 0xE0 status with the 14-bit value split
    /// across the two data bytes (LSB first, then MSB).
    PitchBend {
        /// Channel, 0-15.
        channel: u8,
        /// 14-bit signed value, `-8192..=8191`.
        value: i16,
        /// Sample offset inside the block.
        frame: u32,
    },
    /// MIDI channel pressure (aftertouch), 0-127.
    ChannelPressure {
        /// Channel, 0-15.
        channel: u8,
        /// Pressure value, 0-127.
        value: u8,
        /// Sample offset inside the block.
        frame: u32,
    },
    /// MIDI polyphonic key pressure (per-key aftertouch), 0-127.
    PolyAftertouch {
        /// Channel, 0-15.
        channel: u8,
        /// MIDI note number, 0-127.
        key: u8,
        /// Pressure value, 0-127.
        value: u8,
        /// Sample offset inside the block.
        frame: u32,
    },
    /// Per-block parameter automation point. `id` is the plugin's
    /// stable parameter id as reported by [`PluginHost::params`];
    /// `value` is the plain (non-normalized) parameter value for CLAP
    /// or the normalized 0..=1 value for VST3 (each host
    /// implementation converts to the format's expected scale).
    ParamValue {
        /// Plugin-stable parameter id.
        id: u32,
        /// Parameter value at this frame.
        value: f32,
        /// Sample offset inside the block.
        frame: u32,
    },
}

/// Boolean flags describing a single parameter.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginParamFlags {
    /// Automation can be recorded on this parameter.
    pub is_automatable: bool,
    /// Parameter is quantized to integer steps. `value` between
    /// `min` and `max` is interpreted as a discrete step.
    pub is_stepped: bool,
    /// Parameter should not be shown in user interfaces.
    pub is_hidden: bool,
    /// Parameter cannot be changed by the host.
    pub is_readonly: bool,
}

/// Plugin parameter descriptor, returned by [`PluginHost::params`].
///
/// The `value` field is a snapshot of the parameter's current value
/// at the time `params` was called; callers that need the live value
/// should use [`PluginHost::get_param`].
#[derive(Clone, Debug, PartialEq)]
pub struct PluginParam {
    /// Plugin-stable parameter id (CLAP `clap_param_info.id`, VST3
    /// `ParameterInfo.id`).
    pub id: u32,
    /// Human-readable name.
    pub name: String,
    /// Minimum plain value.
    pub min: f32,
    /// Maximum plain value.
    pub max: f32,
    /// Default plain value.
    pub default: f32,
    /// Current value snapshot.
    pub value: f32,
    /// Flags describing the parameter.
    pub flags: PluginParamFlags,
}

/// One resolved MIDI -> plugin-parameter mapping entry, used to
/// describe how a plugin receives MIDI continuous controllers, pitch
/// bend, channel pressure, and polyphonic aftertouch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiMappingEntry {
    /// Channel, 0-15.
    pub channel: u8,
    /// Source of the mapping (controller number, pitch bend, channel
    /// pressure, or per-key polyphonic aftertouch).
    pub source: MidiMappingSource,
    /// Plugin-stable parameter id the mapping targets.
    pub param_id: u32,
}
/// Source of a single [`MidiMappingEntry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiMappingSource {
    /// MIDI continuous controller number (0..=127).
    Cc(u8),
    /// 14-bit MIDI pitch bend.
    PitchBend,
    /// MIDI channel pressure (channel aftertouch).
    ChannelPressure,
    /// MIDI polyphonic key pressure on the given key (0..=127).
    PolyAftertouch(u8),
}
/// Resolved MIDI -> parameter mapping for a single plugin, returned
/// by [`PluginHost::midi_mapping_summary`]. The list is sorted by
/// `(channel, source)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiMappingSummary {
    /// All resolved mappings.
    pub entries: Vec<MidiMappingEntry>,
}

/// Errors raised by the plugin host lifecycle.
#[derive(Debug)]
pub enum PluginHostError {
    /// The plugin factory rejected instantiation.
    InstantiationFailed(String),
    /// `activate` returned an error or the plugin refused the
    /// supplied audio configuration.
    ActivationFailed(String),
    /// `process` was called before `activate`.
    NotActivated,
    /// Host-side callback failure (audio I/O wiring, parameter map,
    /// etc.).
    HostFailure(String),
    /// The host (or this build) does not implement the requested
    /// optional plugin entry point. Used by the default GUI hooks on
    /// [`PluginHost`] so callers can distinguish "plugin has no GUI"
    /// from a true failure.
    NotSupported(String),
    /// A plugin tried to save or load more state than the caller's bound.
    StateTooLarge {
        /// Maximum accepted payload size.
        limit: usize,
        /// Observed or requested size when known.
        actual: Option<usize>,
    },
    /// Opaque bytes were offered to a different native plugin identity.
    StateIdentityMismatch {
        /// Identity owned by this host.
        expected: PluginStateIdentity,
        /// Identity recorded beside the payload.
        actual: PluginStateIdentity,
    },
}

impl fmt::Display for PluginHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InstantiationFailed(msg) => write!(f, "plugin instantiation failed: {msg}"),
            Self::ActivationFailed(msg) => write!(f, "plugin activation failed: {msg}"),
            Self::NotActivated => write!(f, "plugin process() called before activate()"),
            Self::HostFailure(msg) => write!(f, "plugin host failure: {msg}"),
            Self::NotSupported(msg) => write!(f, "plugin host not supported: {msg}"),
            Self::StateTooLarge { limit, actual } => match actual {
                Some(actual) => write!(
                    f,
                    "plugin state is {actual} bytes, exceeding the {limit}-byte limit"
                ),
                None => write!(
                    f,
                    "plugin state exceeded the {limit}-byte limit while streaming"
                ),
            },
            Self::StateIdentityMismatch { expected, actual } => write!(
                f,
                "plugin state identity mismatch: expected {:?}:{}, got {:?}:{}",
                expected.format, expected.stable_id, actual.format, actual.stable_id
            ),
        }
    }
}

/// Platform-tagged, opaque parent-window handle handed to
/// [`PluginHost::open_gui`].
///
/// Each variant wraps the native windowing-system pointer the plugin
/// format expects:
///
/// - **macOS / Cocoa**: a `*mut NSView` cast to `*mut c_void`. Plugins
///   embed their own `NSView` as a subview of this view.
/// - **Linux / X11**: an X display connection plus an X window id. The
///   plugin reparents its own X window onto the supplied one.
/// - **Windows / Win32**: an `HWND` cast to `*mut c_void`. The plugin
///   creates its child window as a child of this handle.
///
/// Construction is the responsibility of the [`crate`] window manager;
/// the handle is opaque to plugin-host implementations except for the
/// final cast inside the format-specific embed call.
#[derive(Copy, Clone, Debug)]
pub enum PluginWindowHandle {
    /// macOS: pointer to an `NSView` that will own the plugin's view.
    #[cfg(target_os = "macos")]
    Cocoa(*mut std::ffi::c_void),
    /// Linux: an X11 `Display *` and the parent window id.
    #[cfg(target_os = "linux")]
    X11 {
        /// `Display *` from the host's connection.
        display: *mut std::ffi::c_void,
        /// X window id of the parent.
        window: u64,
    },
    /// Windows: `HWND` of the parent window.
    #[cfg(target_os = "windows")]
    Win32(*mut std::ffi::c_void),
}

// Safety: the wrapped pointers are platform window handles created on
// the main thread and only ever consumed on the main thread by the
// window manager's `on_attach` callback (which is shipped across a
// channel). The handle is logically a Send-only key; no method on it
// dereferences the pointer. The `unsafe impl Send` is the only place
// this module steps outside the workspace's `unsafe_code = "deny"`
// posture.
#[allow(unsafe_code)]
unsafe impl Send for PluginWindowHandle {}

impl std::error::Error for PluginHostError {}

/// Audio-thread plugin host trait.
///
/// Implementations wrap a single plugin instance and expose three
/// lifecycle phases:
///
/// 1. [`activate`](PluginHost::activate): non-realtime; commit a
///    sample rate and a maximum block size and let the plugin
///    allocate its working buffers.
/// 2. [`process`](PluginHost::process): realtime-safe; one stereo
///    interleaved block in, one stereo interleaved block out, with
///    a sub-block-accurate event list.
/// 3. [`deactivate`](PluginHost::deactivate): non-realtime; release
///    the plugin's working buffers.
pub trait PluginHost: Send {
    /// Activate at a known sample rate and maximum block size.
    /// Must be called before [`process`](PluginHost::process).
    ///
    /// Not audio-thread safe.
    fn activate(&mut self, sample_rate: f32, max_block_size: usize) -> Result<(), PluginHostError>;

    /// Process one stereo block. `input` and `output` are
    /// interleaved stereo buffers of length `2 * frames`. Events are
    /// sorted by `frame` ascending; the host implementation is
    /// responsible for translating them into the plugin format's
    /// native event representation.
    ///
    /// Audio-thread safe.
    fn process(
        &mut self,
        input: &[f32],
        output: &mut [f32],
        events: &[PluginEvent],
    ) -> Result<(), PluginHostError>;

    /// Update per-trigger modifiers on a built-in percussion host.
    /// Other hosts ignore these values. Audio-thread safe.
    fn set_drum_modifiers(&mut self, _modifiers: neume_synth::DrumModifiers) {}

    /// Deactivate the plugin and release its working buffers.
    ///
    /// Not audio-thread safe.
    fn deactivate(&mut self);

    /// List the plugin's parameters. Each entry's `value` is a
    /// snapshot at the time of this call. For plugins that do not
    /// expose any parameter introspection extension this returns the
    /// empty vec.
    ///
    /// Not audio-thread safe; allocates.
    fn params(&self) -> Vec<PluginParam>;

    /// Set a parameter by id. The new value is clamped to the
    /// parameter's range and propagated to the plugin so the next
    /// [`process`](PluginHost::process) call observes it.
    ///
    /// Returns an error if the plugin does not expose a parameter
    /// extension or if `id` does not match any of its parameters.
    fn set_param(&mut self, id: u32, value: f32) -> Result<(), PluginHostError>;

    /// Read the current value of a parameter by id. Returns `None`
    /// when the parameter is unknown or the plugin does not expose
    /// parameter introspection.
    fn get_param(&self, id: u32) -> Option<f32>;

    /// Lock-free handle to the per-parameter value cache the host
    /// updates during [`process`](PluginHost::process).
    ///
    /// Control-side display code clones the returned `Arc` (a cheap
    /// refcount bump, no COM call and no lock) and reads the
    /// last-processed value with [`ParamValueCache::get`]. This is the
    /// COM-free, lock-free path for showing a continuously-automated
    /// parameter's live value: the audio thread stores into the cache
    /// as it applies automation, and the reader never touches the
    /// plugin or the audio-world mutex.
    ///
    /// Returns `None` for hosts that maintain no cache; such hosts
    /// surface their current values only through
    /// [`params`](PluginHost::params) / [`get_param`](PluginHost::get_param).
    fn param_value_cache(&self) -> Option<Arc<ParamValueCache>> {
        None
    }

    /// Resolve a parameter id from its human-readable name. Returns
    /// `None` when no parameter matches.
    fn lookup_param_id(&self, name: &str) -> Option<u32>;

    /// Plain `(min, max)` range of a parameter. Returns `None` when
    /// the id is unknown.
    ///
    /// The default implementation walks the snapshot returned by
    /// [`params`](PluginHost::params); implementations that maintain
    /// a cached id-to-range index may override this for efficiency.
    /// Not audio-thread safe by default; callers driving the runtime's
    /// parameter-mapping path should call this at session setup and
    /// cache the result.
    fn param_range(&self, id: u32) -> Option<(f32, f32)> {
        self.params()
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| (p.min, p.max))
    }

    /// Plugin display name.
    fn plugin_name(&self) -> &str;

    /// Plugin vendor name.
    fn plugin_vendor(&self) -> &str;

    /// Capture the native plugin's opaque project state up to `max_bytes`.
    ///
    /// This method is not audio-thread safe. It must run on the plugin's
    /// coordination thread while the caller has exclusive host ownership.
    /// `None` means the plugin does not advertise a state facility.
    fn capture_state(
        &mut self,
        _max_bytes: usize,
    ) -> Result<Option<OpaquePluginState>, PluginHostError> {
        Ok(None)
    }

    /// Restore native opaque project state after checking its exact identity.
    ///
    /// This method is not audio-thread safe. It must run before publication or
    /// on the plugin's coordination thread while audio processing is excluded.
    fn restore_state(
        &mut self,
        _state: &OpaquePluginState,
        _max_bytes: usize,
    ) -> Result<(), PluginHostError> {
        Err(PluginHostError::NotSupported(
            "plugin does not expose opaque project state".to_owned(),
        ))
    }

    /// Resolved MIDI -> plugin-parameter mapping for hosts that
    /// expose one (currently the VST3 host via `IMidiMapping`).
    /// Returns `None` when the host does not implement MIDI mapping
    /// or the plugin reports no mappings.
    ///
    /// Not audio-thread safe.
    fn midi_mapping_summary(&self) -> Option<MidiMappingSummary> {
        None
    }

    /// Whether the host advertises a native plugin editor. Hosts that
    /// negotiate support when opening can also reject it in
    /// [`PluginHost::prepare_gui`].
    fn has_gui(&self) -> bool {
        false
    }

    /// Known `(width, height)` of the plugin editor in the platform's
    /// content units. Some hosts only learn this in
    /// [`PluginHost::prepare_gui`].
    fn gui_size(&self) -> Option<(u32, u32)> {
        None
    }

    /// Prepare a hidden editor on the window manager thread and return
    /// its preferred parent content size, if available. After success,
    /// callers must attach it with [`PluginHost::open_gui`] or release it
    /// with [`PluginHost::close_gui`].
    fn prepare_gui(&mut self) -> Result<Option<(u32, u32)>, PluginHostError> {
        Ok(None)
    }

    /// Embed the plugin's native view into `parent`. The view stays
    /// visible until [`PluginHost::close_gui`] is called or the host is
    /// dropped. Default implementation returns
    /// [`PluginHostError::NotSupported`] so hosts can be foundation-only
    /// until per-format wiring lands.
    fn open_gui(&mut self, parent: PluginWindowHandle) -> Result<(), PluginHostError> {
        let _ = parent;
        Err(PluginHostError::NotSupported(
            "plugin GUI not implemented for this host".into(),
        ))
    }

    /// Tear down an editor on the window manager thread. Releases both
    /// hidden prepared editors and visible editors. Calling again is safe.
    fn close_gui(&mut self) -> Result<(), PluginHostError> {
        Ok(())
    }

    /// `true` while the plugin's view is embedded.
    fn gui_is_open(&self) -> bool {
        false
    }

    /// Inform the plugin of the parent window's content scale (HiDPI
    /// factor). Default is a no-op so the call site can fire it
    /// unconditionally after [`PluginHost::open_gui`] succeeds.
    fn gui_set_scale(&mut self, _scale: f32) -> Result<(), PluginHostError> {
        Ok(())
    }

    /// Ask the plugin to resize its view. Hosts that wire the resize
    /// callback should resize the parent window before this returns;
    /// the default implementation returns
    /// [`PluginHostError::NotSupported`].
    fn gui_request_resize(&mut self, _w: u32, _h: u32) -> Result<(), PluginHostError> {
        Err(PluginHostError::NotSupported(
            "resize not implemented".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_insert_processes_native_passthrough_hosts() {
        let mut hosts: [Box<dyn PluginHost>; 2] = [
            Box::new(crate::ClapHost::passthrough()),
            Box::new(crate::Vst3Host::passthrough()),
        ];
        for host in &mut hosts {
            host.activate(48_000.0, 64).unwrap();
        }
        let mut chain = neume_engine::effect::EffectChain::new(48_000.0);
        for (host, name) in hosts.into_iter().zip(["CLAP", "VST3"]) {
            append_plugin_insert(&mut chain, name, host);
        }
        assert_eq!(chain.names(), ["CLAP", "VST3"]);
        let mut samples = [0.25, -0.5, 0.3, -0.4];
        chain.process_buffer(&mut samples);
        assert_eq!(
            samples.map(f32::to_bits),
            [0.25_f32, -0.5, 0.3, -0.4].map(f32::to_bits)
        );
    }

    #[test]
    fn display_smoke() {
        let e = PluginHostError::InstantiationFailed("oops".into());
        assert!(format!("{e}").contains("oops"));
        let e = PluginHostError::ActivationFailed("bad rate".into());
        assert!(format!("{e}").contains("bad rate"));
        let e = PluginHostError::NotActivated;
        assert!(format!("{e}").contains("activate"));
        let e = PluginHostError::HostFailure("io".into());
        assert!(format!("{e}").contains("io"));
        let e = PluginHostError::NotSupported("no gui".into());
        assert!(format!("{e}").contains("no gui"));
        let e = PluginHostError::StateTooLarge {
            limit: 16,
            actual: Some(17),
        };
        assert!(format!("{e}").contains("17"));
    }

    /// Minimal stand-in host that overrides nothing GUI-related. The
    /// default-impl trait surface must drive every method without
    /// requiring this fake to know about GUIs.
    struct FoundationOnlyHost;
    impl PluginHost for FoundationOnlyHost {
        fn activate(&mut self, _sr: f32, _b: usize) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn process(
            &mut self,
            _i: &[f32],
            _o: &mut [f32],
            _e: &[PluginEvent],
        ) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn deactivate(&mut self) {}
        fn params(&self) -> Vec<PluginParam> {
            Vec::new()
        }
        fn set_param(&mut self, _id: u32, _v: f32) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn get_param(&self, _id: u32) -> Option<f32> {
            None
        }
        fn lookup_param_id(&self, _n: &str) -> Option<u32> {
            None
        }
        fn plugin_name(&self) -> &'static str {
            "foundation"
        }
        fn plugin_vendor(&self) -> &'static str {
            "neume"
        }
    }

    #[test]
    fn default_gui_impls_report_unimplemented() {
        let mut h = FoundationOnlyHost;
        assert!(!h.has_gui());
        assert!(h.gui_size().is_none());
        assert!(!h.gui_is_open());
        assert!(h.close_gui().is_ok());
        assert!(h.gui_set_scale(2.0).is_ok());
        #[cfg(target_os = "macos")]
        let handle = PluginWindowHandle::Cocoa(std::ptr::null_mut());
        #[cfg(target_os = "linux")]
        let handle = PluginWindowHandle::X11 {
            display: std::ptr::null_mut(),
            window: 0,
        };
        #[cfg(target_os = "windows")]
        let handle = PluginWindowHandle::Win32(std::ptr::null_mut());
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        {
            let err = h
                .open_gui(handle)
                .expect_err("default returns NotSupported");
            assert!(matches!(err, PluginHostError::NotSupported(_)));
        }
        let err = h
            .gui_request_resize(800, 600)
            .expect_err("default returns NotSupported");
        assert!(matches!(err, PluginHostError::NotSupported(_)));
    }

    #[test]
    fn event_variants_are_copy() {
        let n = PluginEvent::NoteOn {
            channel: 0,
            key: 60,
            velocity: 100,
            frame: 0,
        };
        let copy = n;
        let again = copy;
        match again {
            PluginEvent::NoteOn { key, .. } => assert_eq!(key, 60),
            _ => unreachable!(),
        }
    }

    #[test]
    fn pitch_bend_round_trip() {
        let e = PluginEvent::PitchBend {
            channel: 2,
            value: -4096,
            frame: 12,
        };
        match e {
            PluginEvent::PitchBend {
                channel,
                value,
                frame,
            } => {
                assert_eq!(channel, 2);
                assert_eq!(value, -4096);
                assert_eq!(frame, 12);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn channel_pressure_round_trip() {
        let e = PluginEvent::ChannelPressure {
            channel: 5,
            value: 100,
            frame: 4,
        };
        match e {
            PluginEvent::ChannelPressure {
                channel,
                value,
                frame,
            } => {
                assert_eq!(channel, 5);
                assert_eq!(value, 100);
                assert_eq!(frame, 4);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn poly_aftertouch_round_trip() {
        let e = PluginEvent::PolyAftertouch {
            channel: 1,
            key: 60,
            value: 90,
            frame: 8,
        };
        match e {
            PluginEvent::PolyAftertouch {
                channel,
                key,
                value,
                frame,
            } => {
                assert_eq!(channel, 1);
                assert_eq!(key, 60);
                assert_eq!(value, 90);
                assert_eq!(frame, 8);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn param_value_round_trip() {
        let e = PluginEvent::ParamValue {
            id: 0xDEAD_BEEF,
            value: 0.75,
            frame: 16,
        };
        match e {
            PluginEvent::ParamValue { id, value, frame } => {
                assert_eq!(id, 0xDEAD_BEEF);
                assert!((value - 0.75).abs() < 1e-6);
                assert_eq!(frame, 16);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn plugin_param_flags_default_is_all_false() {
        let f = PluginParamFlags::default();
        assert!(!f.is_automatable);
        assert!(!f.is_stepped);
        assert!(!f.is_hidden);
        assert!(!f.is_readonly);
    }

    /// Foundation-only host that overrides nothing the trait provides a
    /// default for. The defaults must therefore drive every gui / param-
    /// range / midi-mapping method.
    struct FoundationOnlyHostTracked {
        activated: bool,
    }
    impl PluginHost for FoundationOnlyHostTracked {
        fn activate(&mut self, _sr: f32, _b: usize) -> Result<(), PluginHostError> {
            self.activated = true;
            Ok(())
        }
        fn process(
            &mut self,
            _i: &[f32],
            _o: &mut [f32],
            _e: &[PluginEvent],
        ) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn deactivate(&mut self) {
            self.activated = false;
        }
        fn params(&self) -> Vec<PluginParam> {
            Vec::new()
        }
        fn set_param(&mut self, _id: u32, _v: f32) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn get_param(&self, _id: u32) -> Option<f32> {
            None
        }
        fn lookup_param_id(&self, _n: &str) -> Option<u32> {
            None
        }
        fn plugin_name(&self) -> &'static str {
            "foundation-tracked"
        }
        fn plugin_vendor(&self) -> &'static str {
            "neume"
        }
    }

    #[test]
    fn default_impls_compose_cleanly() {
        let mut h = FoundationOnlyHostTracked { activated: false };
        // Activate / deactivate flip the documented field.
        h.activate(48_000.0, 64).unwrap();
        assert!(h.activated, "activate did not drive the override");
        // Every default returns the documented value.
        assert!(!h.has_gui(), "default has_gui must be false");
        assert!(h.gui_size().is_none(), "default gui_size must be None");
        assert!(!h.gui_is_open(), "default gui_is_open must be false");
        assert!(h.close_gui().is_ok(), "default close_gui must be Ok");
        assert!(
            h.gui_set_scale(1.5).is_ok(),
            "default gui_set_scale must be Ok"
        );
        assert!(
            h.midi_mapping_summary().is_none(),
            "default midi_mapping_summary must be None"
        );
        assert!(
            h.param_range(0).is_none(),
            "default param_range over empty params must be None"
        );
        // gui_request_resize default is NotSupported.
        let err = h
            .gui_request_resize(640, 480)
            .expect_err("default gui_request_resize returns NotSupported");
        assert!(
            matches!(err, PluginHostError::NotSupported(_)),
            "expected NotSupported, got {err:?}"
        );
        // open_gui default is NotSupported.
        #[cfg(target_os = "macos")]
        let handle = PluginWindowHandle::Cocoa(std::ptr::null_mut());
        #[cfg(target_os = "linux")]
        let handle = PluginWindowHandle::X11 {
            display: std::ptr::null_mut(),
            window: 0,
        };
        #[cfg(target_os = "windows")]
        let handle = PluginWindowHandle::Win32(std::ptr::null_mut());
        let err = h
            .open_gui(handle)
            .expect_err("default open_gui returns NotSupported");
        assert!(
            matches!(err, PluginHostError::NotSupported(_)),
            "expected NotSupported, got {err:?}"
        );
        h.deactivate();
        assert!(!h.activated, "deactivate did not drive the override");
    }

    #[test]
    fn not_supported_message_passes_through() {
        let mut h = FoundationOnlyHostTracked { activated: false };
        #[cfg(target_os = "macos")]
        let handle = PluginWindowHandle::Cocoa(std::ptr::null_mut());
        #[cfg(target_os = "linux")]
        let handle = PluginWindowHandle::X11 {
            display: std::ptr::null_mut(),
            window: 0,
        };
        #[cfg(target_os = "windows")]
        let handle = PluginWindowHandle::Win32(std::ptr::null_mut());
        match h.open_gui(handle) {
            Err(PluginHostError::NotSupported(reason)) => {
                assert_eq!(
                    reason, "plugin GUI not implemented for this host",
                    "documented reason string changed without a contract update"
                );
            }
            other => panic!("expected NotSupported, got {other:?}"),
        }
    }

    /// Fake host with one param at (0.0, 2.0) so the default
    /// `param_range` walks the snapshot.
    struct OneParamHost;
    impl PluginHost for OneParamHost {
        fn activate(&mut self, _sr: f32, _b: usize) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn process(
            &mut self,
            _i: &[f32],
            _o: &mut [f32],
            _e: &[PluginEvent],
        ) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn deactivate(&mut self) {}
        fn params(&self) -> Vec<PluginParam> {
            vec![PluginParam {
                id: 7,
                name: "Drive".to_owned(),
                min: 0.0,
                max: 2.0,
                default: 0.5,
                value: 0.5,
                flags: PluginParamFlags::default(),
            }]
        }
        fn set_param(&mut self, _id: u32, _v: f32) -> Result<(), PluginHostError> {
            Ok(())
        }
        fn get_param(&self, _id: u32) -> Option<f32> {
            None
        }
        fn lookup_param_id(&self, _n: &str) -> Option<u32> {
            None
        }
        fn plugin_name(&self) -> &'static str {
            "one-param"
        }
        fn plugin_vendor(&self) -> &'static str {
            "neume"
        }
    }

    #[test]
    fn param_range_default_walks_params() {
        let h = OneParamHost;
        assert_eq!(
            h.param_range(7),
            Some((0.0, 2.0)),
            "default param_range did not walk params() snapshot"
        );
        assert_eq!(
            h.param_range(99),
            None,
            "default param_range must return None for unknown id"
        );
    }

    #[test]
    fn param_value_cache_seeds_stores_and_reads() {
        let cache = ParamValueCache::new([(7u32, 0.25f32), (3, -1.0)]);
        assert_eq!(cache.len(), 2);
        assert!(!cache.is_empty());
        assert_eq!(cache.get(7), Some(0.25));
        assert_eq!(cache.get(3), Some(-1.0));
        // Unknown id reads as None and stores are ignored.
        assert_eq!(cache.get(99), None);
        cache.store(99, 5.0);
        assert_eq!(cache.get(99), None);
        // A store overwrites the last-processed value in place.
        cache.store(7, 0.9);
        assert_eq!(cache.get(7), Some(0.9));
    }

    #[test]
    fn param_value_cache_repeated_seed_id_overwrites() {
        let cache = ParamValueCache::new([(1u32, 0.1f32), (1, 0.4)]);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(1), Some(0.4));
    }

    #[test]
    fn param_value_cache_default_is_empty() {
        let cache = ParamValueCache::default();
        assert!(cache.is_empty());
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get(0), None);
    }

    #[test]
    fn default_param_value_cache_is_none() {
        let h = FoundationOnlyHost;
        assert!(h.param_value_cache().is_none());
    }

    fn assert_send<T: Send>() {}

    #[test]
    fn plugin_window_handle_is_send() {
        // Compile-time check that the platform-tagged handle stays
        // `Send` across the worker -> main-thread boundary.
        assert_send::<PluginWindowHandle>();
    }
}
