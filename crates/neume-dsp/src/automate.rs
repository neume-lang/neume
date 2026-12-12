//! Automatable parameter surface shared by every built-in DSP effect.
//!
//! Each effect (Reverb, Delay, Compressor, Limiter, Saturator,
//! EqEight, BitCrush, CoarsePitch, Formant) implements
//! [`Automatable`], which lists its addressable fields, the natural
//! range of each, a read/write API, and a stereo-interleaved process
//! call. The neume-live `DspEffectHost` wraps any
//! `Box<dyn Automatable>` and presents it as a
//! `neume_rt::PluginHost`, so DSL `param send.<field> = <expr>`
//! mappings flow through the same code path that drives VST3 / CLAP /
//! built-in synth tracks.

use crate::{
    BitCrush, BitCrushParams, CoarsePitch, CoarsePitchParams, Compressor, CompressorParams, Delay,
    DelayParams, EqEight, EqEightParams, FormantFilter, FormantParams, Limiter, LimiterParams,
    Reverb, ReverbParams, Saturator, SaturatorParams,
};

/// One addressable field on an automatable effect: its canonical
/// name, its plain `(min, max)` range, and the value currently held by
/// the effect (returned by [`Automatable::current_value`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutomatableField {
    /// Canonical lowercase identifier (the recommended DSL
    /// spelling). Synonyms accepted by [`Automatable::set_field`]
    /// (e.g. `Mix`, `Dry/Wet`, `dry_wet`) all resolve back to this
    /// name.
    pub name: &'static str,
    /// Plain `(min, max)` range. Param-runtime evaluators rescale
    /// into this range when a mapping targets the field.
    pub range: (f32, f32),
    /// Default value reported in [`Automatable::field_descriptors`].
    pub default: f32,
}

/// Canonical built-in return and insert effect names accepted by scores.
pub const EFFECT_NAMES: &[&str] = &[
    "bit_crush",
    "coarse_pitch",
    "compressor",
    "delay",
    "eq",
    "formant",
    "limiter",
    "reverb",
    "saturator",
];

type FieldAliases = fn(&str) -> Option<&'static str>;

fn effect_fields(kind: &str) -> Option<(&'static [AutomatableField], FieldAliases)> {
    Some(match kind {
        "reverb" => (REVERB_FIELDS, reverb_canonical),
        "delay" => (DELAY_FIELDS, delay_canonical),
        "compressor" => (COMPRESSOR_FIELDS, compressor_canonical),
        "limiter" => (LIMITER_FIELDS, limiter_canonical),
        "saturator" => (SATURATOR_FIELDS, saturator_canonical),
        "eq" | "eq_eight" | "eqeight" => (EQ_EIGHT_FIELDS, eq_canonical),
        "bit_crush" | "bitcrush" => (BIT_CRUSH_FIELDS, bit_crush_canonical),
        "coarse_pitch" | "pitch" => (COARSE_PITCH_FIELDS, coarse_pitch_canonical),
        "formant" => (FORMANT_FIELDS, formant_canonical),
        _ => return None,
    })
}

/// Available automation fields without instantiating the audio effect.
#[must_use]
pub fn effect_field_descriptors(kind: &str) -> Option<&'static [AutomatableField]> {
    effect_fields(kind).map(|(fields, _)| fields)
}

/// Look up a parameter using the same aliases as the audio host.
#[must_use]
pub fn effect_field_descriptor(kind: &str, name: &str) -> Option<&'static AutomatableField> {
    let (fields, canonical) = effect_fields(kind)?;
    let name = canonical(name)?;
    fields.iter().find(|field| field.name == name)
}

/// Every built-in DSP effect implements this trait so the engine
/// can drive it uniformly through the plugin pipeline.
pub trait Automatable: Send {
    /// Canonical lowercase tag for the effect kind
    /// (`"reverb"`, `"delay"`, ...). Surfaced to UI and to the
    /// `PluginHost::plugin_name` of the wrapping host.
    fn kind_name(&self) -> &'static str;

    /// Every addressable parameter on this effect, in canonical
    /// order. The order is stable across versions so VST3-style
    /// numeric `param_id`s can index into the list.
    fn field_descriptors(&self) -> &'static [AutomatableField];

    /// Read one field's current value. Returns `None` when `name`
    /// does not resolve to any field on this effect.
    fn get_field(&self, name: &str) -> Option<f32>;

    /// Write one field. `value` is clamped into the field's
    /// natural range. Returns `false` when `name` does not
    /// resolve.
    fn set_field(&mut self, name: &str, value: f32) -> bool;

    /// Resolve a user-supplied parameter name (case-insensitive,
    /// accepting common synonyms like `Mix` / `dry_wet` / `Dry/Wet`)
    /// to the canonical field name. Returns `None` when no field
    /// matches.
    fn resolve_field_name(&self, name: &str) -> Option<&'static str>;

    /// Process a stereo-interleaved buffer in place.
    ///
    /// `buf.len()` must be a multiple of two.
    fn process_interleaved(&mut self, buf: &mut [f32]);

    /// Reactivate at `sample_rate`. Effects that derive internal
    /// state from the rate (delay buffers, filter coefficients)
    /// override this; the rest accept the default no-op.
    fn activate(&mut self, _sample_rate: f32) {}
}

fn normalise(name: &str) -> String {
    name.trim()
        .to_ascii_lowercase()
        .replace([' ', '/', '-'], "_")
}

// ---------------------------------------------------------------------------
// Reverb
// ---------------------------------------------------------------------------

const REVERB_FIELDS: &[AutomatableField] = &[
    AutomatableField {
        name: "predelay_ms",
        range: (0.0, 250.0),
        default: 12.0,
    },
    AutomatableField {
        name: "size",
        range: (0.0, 1.0),
        default: 0.65,
    },
    AutomatableField {
        name: "decay_s",
        range: (0.05, 30.0),
        default: 1.8,
    },
    AutomatableField {
        name: "damping",
        range: (0.0, 1.0),
        default: 0.45,
    },
    AutomatableField {
        name: "width",
        range: (0.0, 1.0),
        default: 1.0,
    },
    AutomatableField {
        name: "mix",
        range: (0.0, 1.0),
        default: 1.0,
    },
];

fn reverb_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "predelay_ms" | "predelay" | "pre_delay" => Some("predelay_ms"),
        "size" | "room" | "room_size" => Some("size"),
        "decay" | "decay_s" | "decay_time" | "time" | "rt60" => Some("decay_s"),
        "damping" | "damp" | "hf_damping" => Some("damping"),
        "width" | "stereo_width" => Some("width"),
        "mix" | "dry_wet" | "wet" | "dry_wet_mix" => Some("mix"),
        _ => None,
    }
}

impl Automatable for Reverb {
    fn kind_name(&self) -> &'static str {
        "reverb"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        REVERB_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        reverb_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match reverb_canonical(name)? {
            "predelay_ms" => Some(p.predelay_ms),
            "size" => Some(p.size),
            "decay_s" => Some(p.decay_s),
            "damping" => Some(p.damping),
            "width" => Some(p.width),
            "mix" => Some(p.mix),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = reverb_canonical(name) else {
            return false;
        };
        let descriptor = REVERB_FIELDS.iter().find(|f| f.name == canonical).unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "predelay_ms" => p.predelay_ms = v,
            "size" => p.size = v,
            "decay_s" => p.decay_s = v,
            "damping" => p.damping = v,
            "width" => p.width = v,
            "mix" => p.mix = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_buffer(buf);
    }

    fn activate(&mut self, sample_rate: f32) {
        let p = *self.params();
        *self = Reverb::new(sample_rate);
        self.set_params(p);
    }
}

// ---------------------------------------------------------------------------
// Delay
// ---------------------------------------------------------------------------

const DELAY_FIELDS: &[AutomatableField] = &[
    AutomatableField {
        name: "time_l_s",
        range: (0.001, 5.0),
        default: 0.375,
    },
    AutomatableField {
        name: "time_r_s",
        range: (0.001, 5.0),
        default: 0.500,
    },
    AutomatableField {
        name: "feedback",
        range: (0.0, 0.99),
        default: 0.4,
    },
    AutomatableField {
        name: "cross_feed",
        range: (0.0, 0.99),
        default: 0.15,
    },
    AutomatableField {
        name: "lp_hz",
        range: (200.0, 20_000.0),
        default: 8_000.0,
    },
    AutomatableField {
        name: "hp_hz",
        range: (10.0, 5_000.0),
        default: 80.0,
    },
    AutomatableField {
        name: "mix",
        range: (0.0, 1.0),
        default: 0.5,
    },
];

fn delay_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "time" | "time_s" | "delay_time" | "time_l" | "time_left" | "time_l_s" => Some("time_l_s"),
        "time_r" | "time_right" | "time_r_s" => Some("time_r_s"),
        "feedback" | "fb" => Some("feedback"),
        "cross_feed" | "crossfeed" | "ping_pong" => Some("cross_feed"),
        "lp_hz" | "lp" | "lowpass" | "low_pass" => Some("lp_hz"),
        "hp_hz" | "hp" | "highpass" | "high_pass" => Some("hp_hz"),
        "mix" | "dry_wet" | "wet" => Some("mix"),
        _ => None,
    }
}

impl Automatable for Delay {
    fn kind_name(&self) -> &'static str {
        "delay"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        DELAY_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        delay_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match delay_canonical(name)? {
            "time_l_s" => Some(p.time_l_s),
            "time_r_s" => Some(p.time_r_s),
            "feedback" => Some(p.feedback),
            "cross_feed" => Some(p.cross_feed),
            "lp_hz" => Some(p.lp_hz),
            "hp_hz" => Some(p.hp_hz),
            "mix" => Some(p.mix),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = delay_canonical(name) else {
            return false;
        };
        let descriptor = DELAY_FIELDS.iter().find(|f| f.name == canonical).unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "time_l_s" => p.time_l_s = v,
            "time_r_s" => p.time_r_s = v,
            "feedback" => p.feedback = v,
            "cross_feed" => p.cross_feed = v,
            "lp_hz" => p.lp_hz = v,
            "hp_hz" => p.hp_hz = v,
            "mix" => p.mix = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_buffer(buf);
    }

    fn activate(&mut self, sample_rate: f32) {
        let p = *self.params();
        *self = Delay::new(sample_rate);
        self.set_params(p);
    }
}

// ---------------------------------------------------------------------------
// Compressor
// ---------------------------------------------------------------------------

const COMPRESSOR_FIELDS: &[AutomatableField] = &[
    AutomatableField {
        name: "threshold_db",
        range: (-60.0, 0.0),
        default: -18.0,
    },
    AutomatableField {
        name: "ratio",
        range: (1.0, 20.0),
        default: 4.0,
    },
    AutomatableField {
        name: "knee_db",
        range: (0.0, 24.0),
        default: 6.0,
    },
    AutomatableField {
        name: "attack_ms",
        range: (0.1, 200.0),
        default: 10.0,
    },
    AutomatableField {
        name: "release_ms",
        range: (1.0, 2000.0),
        default: 150.0,
    },
    AutomatableField {
        name: "makeup_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "mix",
        range: (0.0, 1.0),
        default: 1.0,
    },
];

fn compressor_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "threshold" | "threshold_db" | "thresh" => Some("threshold_db"),
        "ratio" => Some("ratio"),
        "knee" | "knee_db" => Some("knee_db"),
        "attack" | "attack_ms" => Some("attack_ms"),
        "release" | "release_ms" => Some("release_ms"),
        "makeup" | "makeup_db" | "makeup_gain" | "gain" => Some("makeup_db"),
        "mix" | "dry_wet" | "wet" => Some("mix"),
        _ => None,
    }
}

impl Automatable for Compressor {
    fn kind_name(&self) -> &'static str {
        "compressor"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        COMPRESSOR_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        compressor_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match compressor_canonical(name)? {
            "threshold_db" => Some(p.threshold_db),
            "ratio" => Some(p.ratio),
            "knee_db" => Some(p.knee_db),
            "attack_ms" => Some(p.attack_ms),
            "release_ms" => Some(p.release_ms),
            "makeup_db" => Some(p.makeup_db),
            "mix" => Some(p.mix),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = compressor_canonical(name) else {
            return false;
        };
        let descriptor = COMPRESSOR_FIELDS
            .iter()
            .find(|f| f.name == canonical)
            .unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "threshold_db" => p.threshold_db = v,
            "ratio" => p.ratio = v,
            "knee_db" => p.knee_db = v,
            "attack_ms" => p.attack_ms = v,
            "release_ms" => p.release_ms = v,
            "makeup_db" => p.makeup_db = v,
            "mix" => p.mix = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_buffer(buf);
    }

    fn activate(&mut self, sample_rate: f32) {
        let p = *self.params();
        *self = Compressor::new(sample_rate);
        self.set_params(p);
    }
}

// ---------------------------------------------------------------------------
// Limiter
// ---------------------------------------------------------------------------

const LIMITER_FIELDS: &[AutomatableField] = &[
    AutomatableField {
        name: "ceiling_db",
        range: (-24.0, 0.0),
        default: -1.0,
    },
    AutomatableField {
        name: "lookahead_ms",
        range: (0.0, 20.0),
        default: 2.0,
    },
    AutomatableField {
        name: "release_ms",
        range: (1.0, 1000.0),
        default: 80.0,
    },
];

fn limiter_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "ceiling" | "ceiling_db" | "out_ceiling" => Some("ceiling_db"),
        "lookahead" | "lookahead_ms" => Some("lookahead_ms"),
        "release" | "release_ms" => Some("release_ms"),
        _ => None,
    }
}

impl Automatable for Limiter {
    fn kind_name(&self) -> &'static str {
        "limiter"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        LIMITER_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        limiter_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match limiter_canonical(name)? {
            "ceiling_db" => Some(p.ceiling_db),
            "lookahead_ms" => Some(p.lookahead_ms),
            "release_ms" => Some(p.release_ms),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = limiter_canonical(name) else {
            return false;
        };
        let descriptor = LIMITER_FIELDS.iter().find(|f| f.name == canonical).unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "ceiling_db" => p.ceiling_db = v,
            "lookahead_ms" => p.lookahead_ms = v,
            "release_ms" => p.release_ms = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_buffer(buf);
    }

    fn activate(&mut self, sample_rate: f32) {
        let p = *self.params();
        *self = Limiter::new(sample_rate);
        self.set_params(p);
    }
}

// ---------------------------------------------------------------------------
// Saturator
// ---------------------------------------------------------------------------

const SATURATOR_FIELDS: &[AutomatableField] = &[
    AutomatableField {
        name: "drive_db",
        range: (0.0, 24.0),
        default: 6.0,
    },
    AutomatableField {
        name: "output_db",
        range: (-24.0, 12.0),
        default: 0.0,
    },
    AutomatableField {
        name: "mix",
        range: (0.0, 1.0),
        default: 1.0,
    },
];

fn saturator_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "drive" | "drive_db" | "input_drive" => Some("drive_db"),
        "output" | "output_db" | "out_gain" => Some("output_db"),
        "mix" | "dry_wet" | "wet" => Some("mix"),
        _ => None,
    }
}

impl Automatable for Saturator {
    fn kind_name(&self) -> &'static str {
        "saturator"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        SATURATOR_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        saturator_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match saturator_canonical(name)? {
            "drive_db" => Some(p.drive_db),
            "output_db" => Some(p.output_db),
            "mix" => Some(p.mix),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = saturator_canonical(name) else {
            return false;
        };
        let descriptor = SATURATOR_FIELDS
            .iter()
            .find(|f| f.name == canonical)
            .unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "drive_db" => p.drive_db = v,
            "output_db" => p.output_db = v,
            "mix" => p.mix = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_buffer(buf);
    }
}

// ---------------------------------------------------------------------------
// EqEight: 8 bands * (frequency_hz, q, gain_db) + output_gain_db
// ---------------------------------------------------------------------------

const EQ_EIGHT_FIELDS: &[AutomatableField] = &[
    AutomatableField {
        name: "band1_freq_hz",
        range: (10.0, 20_000.0),
        default: 80.0,
    },
    AutomatableField {
        name: "band1_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band1_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "band2_freq_hz",
        range: (10.0, 20_000.0),
        default: 200.0,
    },
    AutomatableField {
        name: "band2_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band2_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "band3_freq_hz",
        range: (10.0, 20_000.0),
        default: 500.0,
    },
    AutomatableField {
        name: "band3_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band3_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "band4_freq_hz",
        range: (10.0, 20_000.0),
        default: 1_000.0,
    },
    AutomatableField {
        name: "band4_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band4_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "band5_freq_hz",
        range: (10.0, 20_000.0),
        default: 2_000.0,
    },
    AutomatableField {
        name: "band5_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band5_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "band6_freq_hz",
        range: (10.0, 20_000.0),
        default: 4_000.0,
    },
    AutomatableField {
        name: "band6_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band6_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "band7_freq_hz",
        range: (10.0, 20_000.0),
        default: 8_000.0,
    },
    AutomatableField {
        name: "band7_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band7_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "band8_freq_hz",
        range: (10.0, 20_000.0),
        default: 16_000.0,
    },
    AutomatableField {
        name: "band8_q",
        range: (0.05, 18.0),
        default: 0.71,
    },
    AutomatableField {
        name: "band8_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
    AutomatableField {
        name: "output_gain_db",
        range: (-24.0, 24.0),
        default: 0.0,
    },
];

fn eq_canonical(name: &str) -> Option<&'static str> {
    let n = normalise(name);
    for desc in EQ_EIGHT_FIELDS {
        if n == desc.name {
            return Some(desc.name);
        }
    }
    // Aliases: band<N>_<short> shapes.
    for band in 1..=8u32 {
        let prefix = format!("band{band}_");
        if let Some(rest) = n.strip_prefix(&prefix) {
            let canonical = match rest {
                "frequency" | "freq" | "freq_hz" | "hz" => Some("freq_hz"),
                "q" | "quality" => Some("q"),
                "gain" | "gain_db" | "db" => Some("gain_db"),
                _ => None,
            };
            if let Some(suffix) = canonical {
                let s: &'static str = match (band, suffix) {
                    (1, "freq_hz") => "band1_freq_hz",
                    (1, "q") => "band1_q",
                    (1, "gain_db") => "band1_gain_db",
                    (2, "freq_hz") => "band2_freq_hz",
                    (2, "q") => "band2_q",
                    (2, "gain_db") => "band2_gain_db",
                    (3, "freq_hz") => "band3_freq_hz",
                    (3, "q") => "band3_q",
                    (3, "gain_db") => "band3_gain_db",
                    (4, "freq_hz") => "band4_freq_hz",
                    (4, "q") => "band4_q",
                    (4, "gain_db") => "band4_gain_db",
                    (5, "freq_hz") => "band5_freq_hz",
                    (5, "q") => "band5_q",
                    (5, "gain_db") => "band5_gain_db",
                    (6, "freq_hz") => "band6_freq_hz",
                    (6, "q") => "band6_q",
                    (6, "gain_db") => "band6_gain_db",
                    (7, "freq_hz") => "band7_freq_hz",
                    (7, "q") => "band7_q",
                    (7, "gain_db") => "band7_gain_db",
                    (8, "freq_hz") => "band8_freq_hz",
                    (8, "q") => "band8_q",
                    (8, "gain_db") => "band8_gain_db",
                    _ => return None,
                };
                return Some(s);
            }
        }
    }
    match n.as_str() {
        "output_gain" | "output_gain_db" | "out_gain" | "gain" => Some("output_gain_db"),
        _ => None,
    }
}

fn eq_index(canonical: &str) -> Option<(usize, &'static str)> {
    for band in 0..8usize {
        let n = band + 1;
        if canonical == format!("band{n}_freq_hz") {
            return Some((band, "freq_hz"));
        }
        if canonical == format!("band{n}_q") {
            return Some((band, "q"));
        }
        if canonical == format!("band{n}_gain_db") {
            return Some((band, "gain_db"));
        }
    }
    None
}

impl Automatable for EqEight {
    fn kind_name(&self) -> &'static str {
        "eq_eight"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        EQ_EIGHT_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        eq_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let canonical = eq_canonical(name)?;
        if canonical == "output_gain_db" {
            return Some(self.output_gain_db());
        }
        let (idx, sub) = eq_index(canonical)?;
        let band = *self.band(idx);
        Some(match sub {
            "freq_hz" => band.frequency_hz,
            "q" => band.q,
            "gain_db" => band.gain_db,
            _ => return None,
        })
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = eq_canonical(name) else {
            return false;
        };
        let descriptor = EQ_EIGHT_FIELDS
            .iter()
            .find(|f| f.name == canonical)
            .unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        if canonical == "output_gain_db" {
            self.set_output_gain_db(v);
            return true;
        }
        if let Some((idx, sub)) = eq_index(canonical) {
            let mut band = *self.band(idx);
            match sub {
                "freq_hz" => band.frequency_hz = v,
                "q" => band.q = v,
                "gain_db" => band.gain_db = v,
                _ => return false,
            }
            self.set_band(idx, band);
            true
        } else {
            false
        }
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_buffer(buf);
    }

    fn activate(&mut self, sample_rate: f32) {
        let p = self.params_snapshot();
        *self = EqEight::from_params(sample_rate, &p);
    }
}

// ---------------------------------------------------------------------------
// BitCrush
// ---------------------------------------------------------------------------

const BIT_CRUSH_FIELDS: &[AutomatableField] = &[
    AutomatableField {
        name: "bits",
        range: (1.0, 24.0),
        default: 12.0,
    },
    AutomatableField {
        name: "decim_rate",
        range: (1.0, 64.0),
        default: 1.0,
    },
];

fn bit_crush_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "bits" | "bit_depth" => Some("bits"),
        "decim_rate" | "decimation" | "rate" | "downsample" => Some("decim_rate"),
        _ => None,
    }
}

impl Automatable for BitCrush {
    fn kind_name(&self) -> &'static str {
        "bit_crush"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        BIT_CRUSH_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        bit_crush_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match bit_crush_canonical(name)? {
            "bits" => Some(f32::from(p.bits)),
            "decim_rate" => Some(p.decim_rate),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = bit_crush_canonical(name) else {
            return false;
        };
        let descriptor = BIT_CRUSH_FIELDS
            .iter()
            .find(|f| f.name == canonical)
            .unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "bits" => p.bits = v.round().clamp(1.0, 24.0) as u8,
            "decim_rate" => p.decim_rate = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_interleaved(buf);
    }
}

// ---------------------------------------------------------------------------
// CoarsePitch
// ---------------------------------------------------------------------------

const COARSE_PITCH_FIELDS: &[AutomatableField] = &[AutomatableField {
    name: "semitones",
    range: (-24.0, 24.0),
    default: 0.0,
}];

fn coarse_pitch_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "semitones" | "pitch" | "transpose" | "tone" => Some("semitones"),
        _ => None,
    }
}

impl Automatable for CoarsePitch {
    fn kind_name(&self) -> &'static str {
        "coarse_pitch"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        COARSE_PITCH_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        coarse_pitch_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match coarse_pitch_canonical(name)? {
            "semitones" => Some(p.semitones),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = coarse_pitch_canonical(name) else {
            return false;
        };
        let descriptor = COARSE_PITCH_FIELDS
            .iter()
            .find(|f| f.name == canonical)
            .unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "semitones" => p.semitones = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_interleaved(buf);
    }
}

// ---------------------------------------------------------------------------
// Formant
// ---------------------------------------------------------------------------

const FORMANT_FIELDS: &[AutomatableField] = &[AutomatableField {
    name: "q",
    range: (0.1, 24.0),
    default: 8.0,
}];

fn formant_canonical(name: &str) -> Option<&'static str> {
    match normalise(name).as_str() {
        "q" | "resonance" | "sharpness" => Some("q"),
        _ => None,
    }
}

impl Automatable for FormantFilter {
    fn kind_name(&self) -> &'static str {
        "formant"
    }
    fn field_descriptors(&self) -> &'static [AutomatableField] {
        FORMANT_FIELDS
    }

    fn resolve_field_name(&self, name: &str) -> Option<&'static str> {
        formant_canonical(name)
    }

    fn get_field(&self, name: &str) -> Option<f32> {
        let p = *self.params();
        match formant_canonical(name)? {
            "q" => Some(p.q),
            _ => None,
        }
    }

    fn set_field(&mut self, name: &str, value: f32) -> bool {
        let Some(canonical) = formant_canonical(name) else {
            return false;
        };
        let descriptor = FORMANT_FIELDS.iter().find(|f| f.name == canonical).unwrap();
        let v = value.clamp(descriptor.range.0, descriptor.range.1);
        let mut p = *self.params();
        match canonical {
            "q" => p.q = v,
            _ => return false,
        }
        self.set_params(p);
        true
    }

    fn process_interleaved(&mut self, buf: &mut [f32]) {
        self.process_interleaved(buf);
    }
}

// ---------------------------------------------------------------------------
// Factory: build an `Automatable` from a parsed DSL `send X : <kind> kw=v ...`
// ---------------------------------------------------------------------------

/// Errors raised when building an [`Automatable`] from a DSL effect
/// chain declaration.
#[derive(Debug, Clone, thiserror::Error)]
pub enum BuildAutomatableError {
    /// The effect kind tag (`reverb` / `delay` / ...) is not a
    /// shipped built-in effect.
    #[error("unknown DSP effect kind `{0}`")]
    UnknownKind(String),
    /// The user passed an unknown kwarg to a recognised effect.
    #[error("effect `{kind}` does not have parameter `{param}`")]
    UnknownParam {
        /// Effect kind tag.
        kind: String,
        /// Unrecognised parameter name.
        param: String,
    },
    /// A kwarg value could not be coerced to `f32`.
    #[error("effect `{kind}` parameter `{param}` expected a numeric value")]
    NonNumericParam {
        /// Effect kind tag.
        kind: String,
        /// Parameter name.
        param: String,
    },
}

/// A kwarg pair as supplied at the DSL surface: `key=value`. The
/// `value` is in plain parameter units (seconds, dB, Hz, etc.).
#[derive(Clone, Debug)]
pub struct AutomatableKwarg<'a> {
    /// Parameter name as the user typed it.
    pub key: &'a str,
    /// Parameter value in plain units.
    pub value: f32,
}

/// Construct an `Automatable` effect at `sample_rate` from a kind tag
/// (`"reverb"`, `"delay"`, `"compressor"`, ...) and a list of
/// kwarg pairs.
///
/// # Errors
///
/// Returns [`BuildAutomatableError::UnknownKind`] for an unrecognised
/// kind tag and [`BuildAutomatableError::UnknownParam`] if a kwarg
/// name does not resolve on the named effect.
pub fn build_automatable(
    kind: &str,
    sample_rate: f32,
    kwargs: &[AutomatableKwarg<'_>],
) -> Result<Box<dyn Automatable>, BuildAutomatableError> {
    let mut effect: Box<dyn Automatable> = match kind {
        "reverb" => {
            let mut r = Reverb::new(sample_rate);
            r.set_params(ReverbParams {
                predelay_ms: 12.0,
                size: 0.65,
                decay_s: 1.8,
                damping: 0.45,
                width: 1.0,
                mix: 1.0,
            });
            Box::new(r)
        }
        "delay" => {
            let mut d = Delay::new(sample_rate);
            d.set_params(DelayParams {
                time_l_s: 0.375,
                time_r_s: 0.500,
                feedback: 0.4,
                cross_feed: 0.15,
                lp_hz: 8_000.0,
                hp_hz: 80.0,
                mix: 0.5,
            });
            Box::new(d)
        }
        "compressor" => {
            let mut c = Compressor::new(sample_rate);
            c.set_params(CompressorParams::default());
            Box::new(c)
        }
        "limiter" => {
            let mut l = Limiter::new(sample_rate);
            l.set_params(LimiterParams {
                ceiling_db: -1.0,
                lookahead_ms: 2.0,
                release_ms: 80.0,
            });
            Box::new(l)
        }
        "saturator" => {
            let mut s = Saturator::new();
            s.set_params(SaturatorParams::default());
            Box::new(s)
        }
        "eq" | "eq_eight" | "eqeight" => {
            Box::new(EqEight::from_params(sample_rate, &EqEightParams::default()))
        }
        "bit_crush" | "bitcrush" => {
            let mut bc = BitCrush::new(sample_rate);
            bc.set_params(BitCrushParams::default());
            Box::new(bc)
        }
        "coarse_pitch" | "pitch" => {
            let mut cp = CoarsePitch::new(sample_rate);
            cp.set_params(CoarsePitchParams::default());
            Box::new(cp)
        }
        "formant" => {
            let mut f = FormantFilter::new(sample_rate);
            f.set_params(FormantParams::default());
            Box::new(f)
        }
        other => return Err(BuildAutomatableError::UnknownKind(other.to_owned())),
    };

    for kw in kwargs {
        if !effect.set_field(kw.key, kw.value) {
            return Err(BuildAutomatableError::UnknownParam {
                kind: kind.to_owned(),
                param: kw.key.to_owned(),
            });
        }
    }
    Ok(effect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverb_round_trips_through_automatable_surface() {
        let mut r = Reverb::new(48_000.0);
        r.set_params(ReverbParams {
            predelay_ms: 12.0,
            size: 0.5,
            decay_s: 1.2,
            damping: 0.4,
            width: 1.0,
            mix: 0.8,
        });
        let auto: &mut dyn Automatable = &mut r;
        assert_eq!(auto.kind_name(), "reverb");
        assert!(auto.set_field("Mix", 0.5));
        assert!((auto.get_field("mix").unwrap() - 0.5).abs() < 1e-6);
        // Aliases.
        assert!(auto.set_field("dry_wet", 0.3));
        assert!((auto.get_field("mix").unwrap() - 0.3).abs() < 1e-6);
        assert!(auto.set_field("Decay", 2.5));
        assert!((auto.get_field("decay_s").unwrap() - 2.5).abs() < 1e-6);
    }

    #[test]
    fn delay_resolves_user_aliases() {
        let mut d = Delay::new(48_000.0);
        d.set_params(DelayParams {
            time_l_s: 0.25,
            time_r_s: 0.25,
            feedback: 0.4,
            cross_feed: 0.15,
            lp_hz: 6_500.0,
            hp_hz: 120.0,
            mix: 0.5,
        });
        let auto: &mut dyn Automatable = &mut d;
        assert!(auto.set_field("feedback", 0.55));
        assert!((auto.get_field("Feedback").unwrap() - 0.55).abs() < 1e-6);
        assert!(auto.set_field("Time", 0.4));
        assert!((auto.get_field("time_l_s").unwrap() - 0.4).abs() < 1e-6);
    }

    #[test]
    fn eq_eight_addresses_individual_band_gains() {
        let mut e = EqEight::from_params(48_000.0, &EqEightParams::default());
        let auto: &mut dyn Automatable = &mut e;
        assert!(auto.set_field("band3_gain_db", -6.0));
        assert!((auto.get_field("band3_gain_db").unwrap() - -6.0).abs() < 1e-6);
        assert!(auto.set_field("band5_freq_hz", 2_500.0));
        assert!((auto.get_field("band5_freq_hz").unwrap() - 2_500.0).abs() < 1e-6);
    }

    #[test]
    fn build_automatable_parses_reverb_kwargs() {
        let auto = build_automatable(
            "reverb",
            48_000.0,
            &[
                AutomatableKwarg {
                    key: "decay",
                    value: 3.5,
                },
                AutomatableKwarg {
                    key: "damping",
                    value: 0.55,
                },
                AutomatableKwarg {
                    key: "width",
                    value: 0.95,
                },
                AutomatableKwarg {
                    key: "predelay_ms",
                    value: 22.0,
                },
                AutomatableKwarg {
                    key: "mix",
                    value: 1.0,
                },
            ],
        )
        .unwrap();
        assert_eq!(auto.kind_name(), "reverb");
        assert!((auto.get_field("decay_s").unwrap() - 3.5).abs() < 1e-6);
        assert!((auto.get_field("damping").unwrap() - 0.55).abs() < 1e-6);
        assert!((auto.get_field("predelay_ms").unwrap() - 22.0).abs() < 1e-6);
    }

    #[test]
    fn build_automatable_rejects_unknown_kind_and_param() {
        match build_automatable("nonsense", 48_000.0, &[]) {
            Ok(_) => panic!("expected unknown-kind rejection"),
            Err(BuildAutomatableError::UnknownKind(name)) => assert_eq!(name, "nonsense"),
            Err(other) => panic!("unexpected error: {other:?}"),
        }
        match build_automatable(
            "reverb",
            48_000.0,
            &[AutomatableKwarg {
                key: "wobble",
                value: 1.0,
            }],
        ) {
            Ok(_) => panic!("expected unknown-param rejection"),
            Err(BuildAutomatableError::UnknownParam { kind, param }) => {
                assert_eq!(kind, "reverb");
                assert_eq!(param, "wobble");
            }
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn editor_descriptors_match_the_audio_host() {
        for &kind in EFFECT_NAMES {
            let host = build_automatable(kind, 48_000.0, &[]).unwrap();
            assert_eq!(
                effect_field_descriptors(kind).unwrap(),
                host.field_descriptors()
            );
        }
        assert_eq!(
            effect_field_descriptor("reverb", "decay").unwrap().name,
            "decay_s"
        );
        assert_eq!(
            effect_field_descriptor("delay", "time").unwrap().name,
            "time_l_s"
        );
    }
}
