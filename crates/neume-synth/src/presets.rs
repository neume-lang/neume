//! Built-in patch library. Each preset is a fully-specified [`Patch`]
//! constant that the synth resolves at program-change time.

use crate::env::AdsrParams;
use crate::filter::FilterMode;
use crate::osc::Waveform;
use crate::patch::{FilterTopology, Patch, PatchParams, VoiceKindTag};

/// Resolve a preset name to a [`Patch`]. Returns `None` for unknown
/// names so callers reject at the load boundary with an "available
/// presets: ..." diagnostic instead of silently typo-promoting to
/// the default patch.
///
/// GM drum dispatch is keyed on `midi_channel == 9` in the audio
/// engine, not on preset. A bus that should play the drum kit is
/// declared `bus drums : synth 'default' @ ch=10`, never via a
/// magic preset name. There is no `'drums'` preset; the audio path
/// uses [`crate::drums`] independently of preset selection.
#[must_use]
pub fn lookup(name: &str) -> Option<Patch> {
    let patch = match name {
        "default" => default(),
        "piano" => piano(),
        "epiano" | "e_piano" | "rhodes" => epiano(),
        "organ" => organ(),
        "strings" => strings(),
        "brass" => brass(),
        "pad" => pad(),
        "lead" => lead(),
        "bass" => bass(),
        "pluck" => pluck(),
        "bell" => bell(),
        "choir" => choir(),
        "synth" => synth_neutral(),
        "sawtooth_pad" => sawtooth_pad(),
        "harmonic_bell" => harmonic_bell(),
        "square_lead" => square_lead(),
        "hollow_flute" => hollow_flute(),
        "piano_hit" => piano_hit(),
        "bass_pluck" => bass_pluck(),
        // Flagship-quality additions (unison + drift + drive + ladder).
        "supersaw" => supersaw(),
        "deep_bass" => deep_bass(),
        "warm_pad" => warm_pad(),
        "analog_strings" => analog_strings(),
        "acid_bass" => acid_bass(),
        "soft_lead" => soft_lead(),
        "micro_pluck" => micro_pluck(),
        "glass_bell" => glass_bell(),
        "reese_bass" => reese_bass(),
        "vocal_stab" => vocal_stab(),
        "ambient_drone" => ambient_drone(),
        // True 6-operator FM presets (algorithm + per-op envelopes).
        "fm_epiano" | "dx_epiano" => fm_epiano(),
        "fm_bell" => fm_bell(),
        "fm_brass" => fm_brass(),
        "fm_bass" => fm_bass(),
        "fm_marimba" => fm_marimba(),
        "fm_organ" => fm_organ(),
        "fm_bell_chain" => fm_bell_chain(),
        // Multi-frame morphing wavetable presets.
        "morph_pad" => morph_pad(),
        "morph_lead" => morph_lead(),
        "vowel_pad" => vowel_pad(),
        "pwm_bass" => pwm_bass(),
        "evolving_bell" => evolving_bell(),
        // Single-drum-on-tonal-channel presets - put one drum
        // element on its own bus with dedicated routing.
        "kick909_bus" => kick909_bus(),
        "kick808_bus" => kick808_bus(),
        "kick_acoustic_bus" => kick_acoustic_bus(),
        "snare909_bus" => snare909_bus(),
        "snare_acoustic_bus" => snare_acoustic_bus(),
        "clap909_bus" => clap909_bus(),
        "hat_closed_808_bus" => hat_closed_808_bus(),
        "hat_open_808_bus" => hat_open_808_bus(),
        _ => return None,
    };
    Some(patch)
}

/// Resolve an individual drum preset to its one-shot sound.
#[must_use]
pub fn drum_kind(name: &str) -> Option<crate::DrumKind> {
    lookup(name)
        .filter(|patch| patch.params.voice_kind == VoiceKindTag::Drum)
        .map(|patch| patch.params.drum_kind)
}

/// List every preset name shipped in this build.
#[must_use]
pub fn names() -> &'static [&'static str] {
    &[
        "default",
        "piano",
        "epiano",
        "organ",
        "strings",
        "brass",
        "pad",
        "lead",
        "bass",
        "pluck",
        "bell",
        "choir",
        "synth",
        "sawtooth_pad",
        "harmonic_bell",
        "square_lead",
        "hollow_flute",
        "piano_hit",
        "bass_pluck",
        "supersaw",
        "deep_bass",
        "warm_pad",
        "analog_strings",
        "acid_bass",
        "soft_lead",
        "micro_pluck",
        "glass_bell",
        "reese_bass",
        "vocal_stab",
        "ambient_drone",
        "fm_epiano",
        "fm_bell",
        "fm_brass",
        "fm_bass",
        "fm_marimba",
        "fm_organ",
        "fm_bell_chain",
        "morph_pad",
        "morph_lead",
        "vowel_pad",
        "pwm_bass",
        "evolving_bell",
        "kick909_bus",
        "kick808_bus",
        "kick_acoustic_bus",
        "snare909_bus",
        "snare_acoustic_bus",
        "clap909_bus",
        "hat_closed_808_bus",
        "hat_open_808_bus",
    ]
}

fn default() -> Patch {
    Patch::default()
}

fn piano() -> Patch {
    Patch {
        name: "piano".into(),
        params: PatchParams {
            osc1_wave: Waveform::Triangle,
            osc1_level: 0.7,
            osc2_wave: Waveform::Sine,
            osc2_level: 0.5,
            osc2_detune_cents: 0.0,
            osc2_octave: 1,
            sub_wave: Waveform::Sine,
            sub_level: 0.3,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.003,
                hold: 0.0,
                decay: 1.2,
                sustain: 0.0,
                release: 0.35,
            },
            filt_env: AdsrParams {
                attack: 0.0,
                hold: 0.0,
                decay: 0.6,
                sustain: 0.0,
                release: 0.3,
            },
            filt_env_amount: 2.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_500.0,
            resonance: 0.05,
            key_track: 0.7,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 4.5,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.5,
            mod_to_cutoff: 0.5,
            portamento: 0.0,
            gain: 0.6,
            pan: 0.0,
            reverb_send: 0.25,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn epiano() -> Patch {
    Patch {
        name: "epiano".into(),
        params: PatchParams {
            osc1_wave: Waveform::Sine,
            osc1_level: 0.55,
            osc2_wave: Waveform::Triangle,
            osc2_level: 0.45,
            osc2_detune_cents: 0.0,
            osc2_octave: 1,
            sub_wave: Waveform::Sine,
            sub_level: 0.35,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.002,
                hold: 0.0,
                decay: 0.9,
                sustain: 0.15,
                release: 0.45,
            },
            filt_env: AdsrParams {
                attack: 0.0,
                hold: 0.0,
                decay: 0.5,
                sustain: 0.0,
                release: 0.3,
            },
            filt_env_amount: 2.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_300.0,
            resonance: 0.1,
            key_track: 0.6,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.5,
            lfo_to_pitch: 0.05,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.5,
            mod_to_cutoff: 0.3,
            portamento: 0.0,
            gain: 0.55,
            pan: 0.0,
            reverb_send: 0.35,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn organ() -> Patch {
    Patch {
        name: "organ".into(),
        params: PatchParams {
            osc1_wave: Waveform::Sine,
            osc1_level: 0.5,
            osc2_wave: Waveform::Sine,
            osc2_level: 0.5,
            osc2_detune_cents: 0.0,
            osc2_octave: 1,
            sub_wave: Waveform::Sine,
            sub_level: 0.4,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.005,
                hold: 0.0,
                decay: 0.0,
                sustain: 1.0,
                release: 0.05,
            },
            filt_env: AdsrParams::snappy(),
            filt_env_amount: 0.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 5_000.0,
            resonance: 0.0,
            key_track: 0.0,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 6.0,
            lfo_to_pitch: 0.1,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.05,
            mod_to_pitch: 0.5,
            mod_to_cutoff: 0.5,
            portamento: 0.0,
            gain: 0.5,
            pan: 0.0,
            reverb_send: 0.2,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn strings() -> Patch {
    Patch {
        name: "strings".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.55,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.55,
            osc2_detune_cents: 11.0,
            osc2_octave: 0,
            sub_wave: Waveform::Sine,
            sub_level: 0.15,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.25,
                hold: 0.0,
                decay: 0.3,
                sustain: 0.85,
                release: 0.6,
            },
            filt_env: AdsrParams {
                attack: 0.3,
                hold: 0.0,
                decay: 0.4,
                sustain: 0.7,
                release: 0.4,
            },
            filt_env_amount: 1.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 900.0,
            resonance: 0.1,
            key_track: 0.5,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 4.5,
            lfo_to_pitch: 0.08,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.05,
            mod_to_pitch: 0.5,
            mod_to_cutoff: 0.5,
            portamento: 0.0,
            gain: 0.45,
            pan: 0.0,
            reverb_send: 0.45,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn brass() -> Patch {
    Patch {
        name: "brass".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.55,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.45,
            osc2_detune_cents: 5.0,
            osc2_octave: 0,
            sub_wave: Waveform::Square,
            sub_level: 0.15,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.04,
                hold: 0.0,
                decay: 0.25,
                sustain: 0.75,
                release: 0.25,
            },
            filt_env: AdsrParams {
                attack: 0.03,
                hold: 0.0,
                decay: 0.3,
                sustain: 0.5,
                release: 0.25,
            },
            filt_env_amount: 2.8,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 800.0,
            resonance: 0.2,
            key_track: 0.4,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.0,
            lfo_to_pitch: 0.05,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.5,
            mod_to_cutoff: 0.8,
            portamento: 0.0,
            gain: 0.5,
            pan: 0.0,
            reverb_send: 0.3,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn pad() -> Patch {
    Patch {
        name: "pad".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.5,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.5,
            osc2_detune_cents: 15.0,
            osc2_octave: 0,
            sub_wave: Waveform::Triangle,
            sub_level: 0.25,
            noise_level: 0.02,
            amp_env: AdsrParams {
                attack: 0.7,
                hold: 0.0,
                decay: 0.5,
                sustain: 0.9,
                release: 1.2,
            },
            filt_env: AdsrParams {
                attack: 0.9,
                hold: 0.0,
                decay: 0.6,
                sustain: 0.8,
                release: 1.0,
            },
            filt_env_amount: 1.2,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 700.0,
            resonance: 0.15,
            key_track: 0.3,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.4,
            lfo_to_pitch: 0.05,
            lfo_to_cutoff: 0.2,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.0,
            portamento: 0.0,
            gain: 0.4,
            pan: 0.0,
            reverb_send: 0.6,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn lead() -> Patch {
    Patch {
        name: "lead".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.6,
            osc2_wave: Waveform::Square,
            osc2_level: 0.4,
            osc2_detune_cents: 7.0,
            osc2_octave: 0,
            sub_wave: Waveform::Square,
            sub_level: 0.2,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.005,
                hold: 0.0,
                decay: 0.2,
                sustain: 0.7,
                release: 0.2,
            },
            filt_env: AdsrParams {
                attack: 0.01,
                hold: 0.0,
                decay: 0.4,
                sustain: 0.4,
                release: 0.2,
            },
            filt_env_amount: 3.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_000.0,
            resonance: 0.35,
            key_track: 0.5,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.5,
            lfo_to_pitch: 0.12,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.0,
            portamento: 0.06,
            gain: 0.5,
            pan: 0.0,
            reverb_send: 0.25,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn bass() -> Patch {
    Patch {
        name: "bass".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.7,
            osc2_wave: Waveform::Square,
            osc2_level: 0.0,
            osc2_detune_cents: 0.0,
            osc2_octave: 0,
            sub_wave: Waveform::Sine,
            sub_level: 0.55,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.003,
                hold: 0.0,
                decay: 0.3,
                sustain: 0.5,
                release: 0.2,
            },
            filt_env: AdsrParams {
                attack: 0.003,
                hold: 0.0,
                decay: 0.18,
                sustain: 0.0,
                release: 0.2,
            },
            filt_env_amount: 3.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 280.0,
            resonance: 0.3,
            key_track: 0.6,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.8,
            portamento: 0.0,
            gain: 0.6,
            pan: 0.0,
            reverb_send: 0.1,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn pluck() -> Patch {
    Patch {
        name: "pluck".into(),
        params: PatchParams {
            osc1_wave: Waveform::Triangle,
            osc1_level: 0.5,
            osc2_wave: Waveform::Triangle,
            osc2_level: 0.45,
            osc2_detune_cents: 9.0,
            osc2_octave: 1,
            sub_wave: Waveform::Sine,
            sub_level: 0.25,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.002,
                hold: 0.0,
                decay: 0.35,
                sustain: 0.0,
                release: 0.2,
            },
            filt_env: AdsrParams {
                attack: 0.0,
                hold: 0.0,
                decay: 0.25,
                sustain: 0.0,
                release: 0.1,
            },
            filt_env_amount: 2.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_400.0,
            resonance: 0.1,
            key_track: 0.5,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.6,
            portamento: 0.0,
            gain: 0.55,
            pan: 0.0,
            reverb_send: 0.35,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn bell() -> Patch {
    Patch {
        name: "bell".into(),
        params: PatchParams {
            osc1_wave: Waveform::Sine,
            osc1_level: 0.55,
            osc2_wave: Waveform::Sine,
            osc2_level: 0.4,
            osc2_detune_cents: 0.0,
            osc2_octave: 2,
            sub_wave: Waveform::Sine,
            sub_level: 0.15,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.0,
                hold: 0.0,
                decay: 1.8,
                sustain: 0.0,
                release: 1.0,
            },
            filt_env: AdsrParams {
                attack: 0.0,
                hold: 0.0,
                decay: 1.0,
                sustain: 0.0,
                release: 0.5,
            },
            filt_env_amount: 0.0,
            filter_mode: FilterMode::HighPass,
            cutoff_hz: 200.0,
            resonance: 0.0,
            key_track: 0.0,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 4.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.05,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.0,
            portamento: 0.0,
            gain: 0.5,
            pan: 0.0,
            reverb_send: 0.5,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn choir() -> Patch {
    Patch {
        name: "choir".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.5,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.5,
            osc2_detune_cents: 18.0,
            osc2_octave: 0,
            sub_wave: Waveform::Triangle,
            sub_level: 0.2,
            noise_level: 0.03,
            amp_env: AdsrParams {
                attack: 0.5,
                hold: 0.0,
                decay: 0.4,
                sustain: 0.8,
                release: 0.8,
            },
            filt_env: AdsrParams {
                attack: 0.4,
                hold: 0.0,
                decay: 0.5,
                sustain: 0.7,
                release: 0.6,
            },
            filt_env_amount: 1.0,
            filter_mode: FilterMode::BandPass,
            cutoff_hz: 1_200.0,
            resonance: 0.4,
            key_track: 0.4,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 3.5,
            lfo_to_pitch: 0.08,
            lfo_to_cutoff: 0.1,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.5,
            portamento: 0.0,
            gain: 0.45,
            pan: 0.0,
            reverb_send: 0.55,
            voice_kind: crate::patch::VoiceKindTag::Subtractive,
            wavetable_id: 0,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY,
        },
    }
}

fn synth_neutral() -> Patch {
    Patch {
        name: "synth".into(),
        params: PatchParams {
            ..PatchParams::default()
        },
    }
}

fn sawtooth_pad() -> Patch {
    Patch {
        name: "sawtooth_pad".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 1, // band-limited saw
            amp_env: AdsrParams {
                attack: 0.5,
                hold: 0.0,
                decay: 0.4,
                sustain: 0.85,
                release: 0.9,
            },
            filt_env: AdsrParams {
                attack: 0.6,
                hold: 0.0,
                decay: 0.5,
                sustain: 0.7,
                release: 0.7,
            },
            filt_env_amount: 1.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 900.0,
            resonance: 0.2,
            key_track: 0.3,
            gain: 0.45,
            pan: 0.0,
            reverb_send: 0.5,
            ..PatchParams::default()
        },
    }
}

fn harmonic_bell() -> Patch {
    Patch {
        name: "harmonic_bell".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 4, // harmonic-bell additive table
            amp_env: AdsrParams {
                attack: 0.0,
                hold: 0.0,
                decay: 1.6,
                sustain: 0.0,
                release: 0.9,
            },
            filt_env: AdsrParams::snappy(),
            filt_env_amount: 0.0,
            filter_mode: FilterMode::HighPass,
            cutoff_hz: 200.0,
            resonance: 0.0,
            key_track: 0.0,
            gain: 0.5,
            pan: 0.0,
            reverb_send: 0.55,
            ..PatchParams::default()
        },
    }
}

fn square_lead() -> Patch {
    Patch {
        name: "square_lead".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 2, // band-limited square
            amp_env: AdsrParams {
                attack: 0.005,
                hold: 0.0,
                decay: 0.25,
                sustain: 0.7,
                release: 0.2,
            },
            filt_env: AdsrParams {
                attack: 0.01,
                hold: 0.0,
                decay: 0.3,
                sustain: 0.4,
                release: 0.2,
            },
            filt_env_amount: 2.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_400.0,
            resonance: 0.3,
            key_track: 0.5,
            gain: 0.5,
            pan: 0.0,
            reverb_send: 0.25,
            ..PatchParams::default()
        },
    }
}

fn hollow_flute() -> Patch {
    Patch {
        name: "hollow_flute".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 6, // hollow odd-harmonic additive
            amp_env: AdsrParams {
                attack: 0.08,
                hold: 0.0,
                decay: 0.2,
                sustain: 0.85,
                release: 0.3,
            },
            filt_env: AdsrParams::snappy(),
            filt_env_amount: 0.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 4_000.0,
            resonance: 0.05,
            key_track: 0.3,
            gain: 0.45,
            pan: 0.0,
            reverb_send: 0.4,
            ..PatchParams::default()
        },
    }
}

fn piano_hit() -> Patch {
    Patch {
        name: "piano_hit".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Sample,
            sample_clip_id: 0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_stereo: 0.0,
            unison_phase_random: 0.5,
            voice_drift: 0.0,
            drive_pre: 0.0,
            drive_post: 0.0,
            noise_pink: false,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.0,
            lfo2_to_pitch: 0.0,
            lfo2_to_cutoff: 0.0,
            lfo2_to_amp: 0.0,
            lfo_fade_in_s: 0.0,
            filter_topology: crate::patch::FilterTopology::Svf,
            fm_config: crate::fm::FmConfig::default(),
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.0,
            lfo_to_wavetable_pos: 0.0,
            drum_kind: crate::drums::DrumKind::Perc,
            drum_mods: crate::drums::DrumModifiers::IDENTITY, // bundled sine pulse
            amp_env: AdsrParams {
                attack: 0.002,
                hold: 0.0,
                decay: 0.4,
                sustain: 0.0,
                release: 0.25,
            },
            gain: 0.6,
            pan: 0.0,
            reverb_send: 0.3,
            ..PatchParams::default()
        },
    }
}

fn bass_pluck() -> Patch {
    Patch {
        name: "bass_pluck".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Sample,
            sample_clip_id: 1, // bundled saw pulse
            amp_env: AdsrParams {
                attack: 0.002,
                hold: 0.0,
                decay: 0.3,
                sustain: 0.0,
                release: 0.2,
            },
            gain: 0.6,
            pan: 0.0,
            reverb_send: 0.15,
            ..PatchParams::default()
        },
    }
}

// ============================================================
// Flagship-quality presets (unison / drift / drive / ladder)
// ============================================================
//
// Each preset below is a recipe drawn from the soft-synth research
// (JP-8000 supersaw, Diva-style analog drift, Romanian-microhouse
// chord stabs, etc.). They use the new Patch fields:
//   - `unison_voices` + `unison_detune_cents` + `unison_stereo`
//   - `voice_drift` for analog "no two notes the same"
//   - `drive_pre` / `drive_post` for harmonic richness
//   - `noise_pink` for natural-spectrum noise
//   - `lfo2_*` for a second slow modulator
//   - `filter_topology: Ladder` for Moog-style 4-pole resonance

/// JP-8000 supersaw lead (Adam Szabo's recipe). 7-voice saw stack
/// with detune ~22 cents at the outer voices, hard stereo spread,
/// per-voice phase randomisation for the lush attack.
fn supersaw() -> Patch {
    Patch {
        name: "supersaw".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.7,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.5,
            osc2_octave: -1,
            osc2_detune_cents: 0.0,
            sub_wave: Waveform::Sine,
            sub_level: 0.25,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.020,
                hold: 0.0,
                decay: 0.30,
                sustain: 0.85,
                release: 0.40,
            },
            filt_env: AdsrParams {
                attack: 0.010,
                hold: 0.0,
                decay: 0.50,
                sustain: 0.50,
                release: 0.30,
            },
            filt_env_amount: 1.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 2_400.0,
            resonance: 0.20,
            key_track: 0.75,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.5,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.12,
            mod_to_cutoff: 1.5,
            portamento: 0.0,
            gain: 0.42,
            pan: 0.0,
            reverb_send: 0.20,
            voice_kind: VoiceKindTag::Subtractive,
            unison_voices: 7,
            unison_detune_cents: 22.0,
            unison_stereo: 0.85,
            unison_phase_random: 0.6,
            voice_drift: 0.25,
            drive_pre: 0.10,
            drive_post: 0.05,
            filter_topology: FilterTopology::Ladder,
            lfo_fade_in_s: 0.35,
            ..PatchParams::default()
        },
    }
}

/// Deep house sub bass: pure sine + sine an octave down through a
/// low cutoff with a touch of drive for warm low-mid harmonics.
/// Mono with portamento for legato bass lines.
fn deep_bass() -> Patch {
    Patch {
        name: "deep_bass".into(),
        params: PatchParams {
            osc1_wave: Waveform::Sine,
            osc1_level: 1.0,
            osc2_wave: Waveform::Sine,
            osc2_level: 0.55,
            osc2_octave: -1,
            osc2_detune_cents: 0.0,
            sub_wave: Waveform::Sine,
            sub_level: 0.30,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.008,
                hold: 0.0,
                decay: 0.20,
                sustain: 0.85,
                release: 0.08,
            },
            filt_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 0.10,
                sustain: 0.0,
                release: 0.05,
            },
            filt_env_amount: 0.3,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 320.0,
            resonance: 0.15,
            key_track: 0.30,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.0,
            portamento: 0.06,
            gain: 0.65,
            pan: 0.0,
            reverb_send: 0.0,
            voice_kind: VoiceKindTag::Subtractive,
            drive_pre: 0.18,
            voice_drift: 0.15,
            filter_topology: FilterTopology::Ladder,
            ..PatchParams::default()
        },
    }
}

/// Warm Romanian-microhouse pad. 5-voice unison saw stack with
/// 6-cent detune, ladder filter at a low cutoff, slow LFO breath
/// on the cutoff, and a second LFO drifting the unison spread for
/// constant gentle movement.
fn warm_pad() -> Patch {
    Patch {
        name: "warm_pad".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.55,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.45,
            osc2_octave: 0,
            osc2_detune_cents: 5.0,
            sub_wave: Waveform::Triangle,
            sub_level: 0.20,
            noise_level: 0.03,
            amp_env: AdsrParams {
                attack: 0.80,
                hold: 0.0,
                decay: 1.50,
                sustain: 0.85,
                release: 1.80,
            },
            filt_env: AdsrParams {
                attack: 1.20,
                hold: 0.0,
                decay: 1.50,
                sustain: 0.75,
                release: 1.20,
            },
            filt_env_amount: 1.4,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 600.0,
            resonance: 0.15,
            key_track: 0.30,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.22,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.45,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.0,
            portamento: 0.0,
            gain: 0.30,
            pan: 0.0,
            reverb_send: 0.55,
            voice_kind: VoiceKindTag::Subtractive,
            unison_voices: 5,
            unison_detune_cents: 6.0,
            unison_stereo: 0.70,
            unison_phase_random: 0.8,
            voice_drift: 0.45,
            drive_pre: 0.05,
            noise_pink: true,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.07,
            lfo2_to_cutoff: 0.20,
            filter_topology: FilterTopology::Ladder,
            lfo_fade_in_s: 0.40,
            ..PatchParams::default()
        },
    }
}

/// 80s analog strings (JUNO / OB-8 style). Two slightly detuned
/// saws + pulse with PWM, ladder filter, per-voice drift for the
/// "string ensemble" effect.
fn analog_strings() -> Patch {
    Patch {
        name: "analog_strings".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.55,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.50,
            osc2_octave: 1,
            osc2_detune_cents: 7.0,
            sub_wave: Waveform::Square,
            sub_level: 0.15,
            noise_level: 0.02,
            amp_env: AdsrParams {
                attack: 0.50,
                hold: 0.0,
                decay: 0.50,
                sustain: 1.0,
                release: 1.20,
            },
            filt_env: AdsrParams {
                attack: 0.40,
                hold: 0.0,
                decay: 0.50,
                sustain: 0.75,
                release: 0.80,
            },
            filt_env_amount: 1.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_400.0,
            resonance: 0.18,
            key_track: 0.55,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 4.5,
            lfo_to_pitch: 0.05,
            lfo_to_cutoff: 0.15,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.10,
            mod_to_cutoff: 1.0,
            portamento: 0.0,
            gain: 0.32,
            pan: 0.0,
            reverb_send: 0.40,
            voice_kind: VoiceKindTag::Subtractive,
            unison_voices: 3,
            unison_detune_cents: 9.0,
            unison_stereo: 0.55,
            unison_phase_random: 0.7,
            voice_drift: 0.35,
            drive_pre: 0.08,
            filter_topology: FilterTopology::Ladder,
            lfo_fade_in_s: 0.50,
            ..PatchParams::default()
        },
    }
}

/// TB-303 acid bass via the Moog ladder. Square + saw, ladder
/// filter with high resonance and a fast filter envelope. Mono
/// with portamento.
fn acid_bass() -> Patch {
    Patch {
        name: "acid_bass".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.8,
            osc2_wave: Waveform::Square,
            osc2_level: 0.0,
            osc2_octave: 0,
            osc2_detune_cents: 0.0,
            sub_wave: Waveform::Sine,
            sub_level: 0.20,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 0.40,
                sustain: 0.30,
                release: 0.10,
            },
            filt_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 0.18,
                sustain: 0.0,
                release: 0.05,
            },
            filt_env_amount: 3.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 280.0,
            resonance: 0.78,
            key_track: 0.55,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.5,
            portamento: 0.07,
            gain: 0.42,
            pan: 0.0,
            reverb_send: 0.08,
            voice_kind: VoiceKindTag::Subtractive,
            drive_pre: 0.35,
            drive_post: 0.15,
            voice_drift: 0.10,
            filter_topology: FilterTopology::Ladder,
            ..PatchParams::default()
        },
    }
}

/// Soft saw lead with light unison and pre-filter drive. Bridges
/// the gap between `lead` (clean) and `supersaw` (huge stack).
fn soft_lead() -> Patch {
    Patch {
        name: "soft_lead".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.65,
            osc2_wave: Waveform::Square,
            osc2_level: 0.35,
            osc2_octave: -1,
            osc2_detune_cents: 7.0,
            sub_wave: Waveform::Square,
            sub_level: 0.15,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.015,
                hold: 0.0,
                decay: 0.25,
                sustain: 0.85,
                release: 0.22,
            },
            filt_env: AdsrParams {
                attack: 0.010,
                hold: 0.0,
                decay: 0.35,
                sustain: 0.55,
                release: 0.20,
            },
            filt_env_amount: 2.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_500.0,
            resonance: 0.30,
            key_track: 0.55,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.5,
            lfo_to_pitch: 0.08,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.15,
            mod_to_cutoff: 1.2,
            portamento: 0.04,
            gain: 0.48,
            pan: 0.0,
            reverb_send: 0.22,
            voice_kind: VoiceKindTag::Subtractive,
            unison_voices: 3,
            unison_detune_cents: 5.0,
            unison_stereo: 0.40,
            unison_phase_random: 0.6,
            voice_drift: 0.25,
            drive_pre: 0.18,
            filter_topology: FilterTopology::Ladder,
            lfo_fade_in_s: 0.40,
            ..PatchParams::default()
        },
    }
}

/// Microhouse sub-pluck: tight square + sine, fast filter envelope
/// for the pluck attack, mono with short glide. The bread-and-
/// butter Romanian microhouse bass.
fn micro_pluck() -> Patch {
    Patch {
        name: "micro_pluck".into(),
        params: PatchParams {
            osc1_wave: Waveform::Square,
            osc1_level: 0.70,
            osc2_wave: Waveform::Sine,
            osc2_level: 0.55,
            osc2_octave: -1,
            osc2_detune_cents: 0.0,
            sub_wave: Waveform::Sine,
            sub_level: 0.30,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 0.25,
                sustain: 0.0,
                release: 0.08,
            },
            filt_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 0.12,
                sustain: 0.0,
                release: 0.06,
            },
            filt_env_amount: 2.8,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 380.0,
            resonance: 0.30,
            key_track: 0.50,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.0,
            portamento: 0.03,
            gain: 0.50,
            pan: 0.0,
            reverb_send: 0.12,
            voice_kind: VoiceKindTag::Subtractive,
            drive_pre: 0.20,
            drive_post: 0.05,
            voice_drift: 0.15,
            filter_topology: FilterTopology::Ladder,
            ..PatchParams::default()
        },
    }
}

/// Glass bell: high inharmonic FM-flavoured wavetable bell using
/// the band-limited glassy-bell wavetable. Long shimmering decay,
/// big reverb send, slight detune-spread for stereo width.
fn glass_bell() -> Patch {
    Patch {
        name: "glass_bell".into(),
        params: PatchParams {
            osc1_wave: Waveform::Sine,
            osc1_level: 0.0,
            osc2_wave: Waveform::Sine,
            osc2_level: 0.0,
            sub_wave: Waveform::Sine,
            sub_level: 0.0,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 1.40,
                sustain: 0.0,
                release: 0.90,
            },
            filt_env: AdsrParams::default(),
            filt_env_amount: 0.0,
            filter_mode: FilterMode::HighPass,
            cutoff_hz: 220.0,
            resonance: 0.15,
            key_track: 0.0,
            gain: 0.50,
            reverb_send: 0.65,
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 5, // glassy-bell from the default registry
            unison_voices: 2,
            unison_detune_cents: 8.0,
            unison_stereo: 0.55,
            unison_phase_random: 0.5,
            voice_drift: 0.30,
            ..PatchParams::default()
        },
    }
}

/// Reese bass (DnB classic). Two saws detuned ±7 cents an octave
/// down for the beating fundamental; heavy drive; low resonance.
fn reese_bass() -> Patch {
    Patch {
        name: "reese_bass".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.8,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.8,
            osc2_octave: -1,
            osc2_detune_cents: 14.0,
            sub_wave: Waveform::Square,
            sub_level: 0.30,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 0.50,
                sustain: 0.95,
                release: 0.18,
            },
            filt_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 0.20,
                sustain: 0.0,
                release: 0.10,
            },
            filt_env_amount: 0.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 700.0,
            resonance: 0.40,
            key_track: 0.50,
            lfo_shape: Waveform::Triangle,
            lfo_freq_hz: 0.30,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.45,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.0,
            portamento: 0.0,
            gain: 0.45,
            pan: 0.0,
            reverb_send: 0.05,
            voice_kind: VoiceKindTag::Subtractive,
            drive_pre: 0.45,
            drive_post: 0.20,
            voice_drift: 0.20,
            filter_topology: FilterTopology::Ladder,
            ..PatchParams::default()
        },
    }
}

/// Vocal chord stab. Triple-saw unison through a band-pass filter
/// at vowel-formant frequencies, fast pluck envelope. Sounds like
/// "talking-stab" microhouse chord hits when fed dotted-8 delay
/// and plate reverb.
fn vocal_stab() -> Patch {
    Patch {
        name: "vocal_stab".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.65,
            osc2_wave: Waveform::Saw,
            osc2_level: 0.55,
            osc2_octave: 0,
            osc2_detune_cents: 12.0,
            sub_wave: Waveform::Sine,
            sub_level: 0.10,
            noise_level: 0.0,
            amp_env: AdsrParams {
                attack: 0.003,
                hold: 0.0,
                decay: 0.35,
                sustain: 0.0,
                release: 0.18,
            },
            filt_env: AdsrParams {
                attack: 0.002,
                hold: 0.0,
                decay: 0.20,
                sustain: 0.0,
                release: 0.10,
            },
            filt_env_amount: 1.2,
            filter_mode: FilterMode::BandPass,
            cutoff_hz: 800.0,
            resonance: 0.55,
            key_track: 0.20,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.0,
            portamento: 0.0,
            gain: 0.42,
            pan: 0.0,
            reverb_send: 0.45,
            voice_kind: VoiceKindTag::Subtractive,
            unison_voices: 3,
            unison_detune_cents: 10.0,
            unison_stereo: 0.50,
            unison_phase_random: 0.6,
            voice_drift: 0.20,
            drive_pre: 0.10,
            filter_topology: FilterTopology::Svf,
            ..PatchParams::default()
        },
    }
}

/// Ambient drone pad. Maximum unison stack on the saw, very slow
/// LFO sweep, long attack and release, pink noise for atmosphere,
/// pronounced per-voice drift.
fn ambient_drone() -> Patch {
    Patch {
        name: "ambient_drone".into(),
        params: PatchParams {
            osc1_wave: Waveform::Saw,
            osc1_level: 0.55,
            osc2_wave: Waveform::Triangle,
            osc2_level: 0.40,
            osc2_octave: 0,
            osc2_detune_cents: 11.0,
            sub_wave: Waveform::Sine,
            sub_level: 0.20,
            noise_level: 0.06,
            amp_env: AdsrParams {
                attack: 1.80,
                hold: 0.0,
                decay: 3.0,
                sustain: 1.0,
                release: 3.50,
            },
            filt_env: AdsrParams {
                attack: 2.0,
                hold: 0.0,
                decay: 3.0,
                sustain: 0.75,
                release: 2.50,
            },
            filt_env_amount: 1.0,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 600.0,
            resonance: 0.10,
            key_track: 0.20,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.07,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.50,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 1.0,
            portamento: 0.0,
            gain: 0.28,
            pan: 0.0,
            reverb_send: 0.80,
            voice_kind: VoiceKindTag::Subtractive,
            unison_voices: 7,
            unison_detune_cents: 14.0,
            unison_stereo: 0.95,
            unison_phase_random: 0.9,
            voice_drift: 0.65,
            drive_pre: 0.06,
            noise_pink: true,
            lfo2_shape: Waveform::Sine,
            lfo2_freq_hz: 0.03,
            lfo2_to_cutoff: 0.25,
            filter_topology: FilterTopology::Ladder,
            lfo_fade_in_s: 1.0,
            ..PatchParams::default()
        },
    }
}

// ============================================================
// True 6-operator FM (phase modulation) presets
// ============================================================
//
// These patches drive `VoiceKindTag::Fm` and carry an inline
// [`FmConfig`]. The FM engine honors pitch bend, mod wheel
// (modulation-index macro + vibrato LFO), and per-operator
// velocity sensitivity - the signature DX7 expressivity knob
// that makes a piano hit hard sound bell-like and a piano hit
// soft sound mellow.

/// DX7 E.PIANO 1 approximation. Algorithm 5: three parallel
/// modulator-carrier pairs.
///   Pair 1 (bell tine, velocity-sensitive): Op2 (ratio 14) -> Op1 (1)
///   Pair 2 (body):                          Op4 (ratio 1)  -> Op3 (1)
///   Pair 3 (warm thump):                    Op6 (ratio 1)  -> Op5 (1)
/// Op6 has self-feedback. The 14:1 ratio on the bell tine is the
/// canonical Rhodes-FM detail; with high velocity sensitivity on
/// Op2 the bell pops out only on hard hits.
fn fm_epiano() -> Patch {
    use crate::fm::{FmAlgorithm, FmConfig, FmOperator};
    let body_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 2.4,
        sustain: 0.0,
        release: 0.55,
    };
    let bell_mod_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.18,
        sustain: 0.0,
        release: 0.10,
    };
    let body_mod_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.50,
        sustain: 0.20,
        release: 0.30,
    };
    let mut config = FmConfig {
        algorithm: FmAlgorithm::Algo5,
        master_gain: 0.55,
        mod_to_mod_index: 0.45,
        mod_to_vibrato: 0.10,
        lfo_rate_hz: 5.2,
        pitch_bend_range_semis: 2.0,
        operators: [FmOperator::default(); 6],
    };
    // Op1 (carrier 1): body sine, full sustain decay
    config.operators[0] = FmOperator {
        ratio: 1.0,
        level: 1.0,
        env: body_env,
        ..FmOperator::default()
    };
    // Op2 (modulator 1, bell tine): ratio 14, velocity-scaled
    config.operators[1] = FmOperator {
        ratio: 14.0,
        level: 2.8,
        velocity_sens: 0.85,
        env: bell_mod_env,
        ..FmOperator::default()
    };
    // Op3 (carrier 2): body sine, slightly detuned
    config.operators[2] = FmOperator {
        ratio: 1.0,
        detune_cents: 7.0,
        level: 0.8,
        env: body_env,
        ..FmOperator::default()
    };
    // Op4 (modulator 2, body warmth): ratio 1, slow modulator
    config.operators[3] = FmOperator {
        ratio: 1.0,
        level: 0.6,
        velocity_sens: 0.3,
        env: body_mod_env,
        ..FmOperator::default()
    };
    // Op5 (carrier 3): sub thump
    config.operators[4] = FmOperator {
        ratio: 0.5,
        level: 0.5,
        env: body_env,
        ..FmOperator::default()
    };
    // Op6 (modulator 3, with self-feedback): noise spice
    config.operators[5] = FmOperator {
        ratio: 1.0,
        level: 0.4,
        velocity_sens: 0.2,
        feedback: 0.35,
        env: body_mod_env,
        ..FmOperator::default()
    };
    Patch {
        name: "fm_epiano".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Fm,
            fm_config: config,
            gain: 0.55,
            pan: 0.0,
            reverb_send: 0.30,
            ..PatchParams::default()
        },
    }
}

/// FM bell (Algo BellPair: two parallel modulators into one carrier).
/// Long shimmer decay; ratio 3.5 + 7.0 on the modulators gives the
/// classic inharmonic bell partial structure.
fn fm_bell() -> Patch {
    use crate::fm::{FmAlgorithm, FmConfig, FmOperator};
    let carrier_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 3.5,
        sustain: 0.0,
        release: 1.20,
    };
    let mod_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.50,
        sustain: 0.0,
        release: 0.30,
    };
    let mut config = FmConfig {
        algorithm: FmAlgorithm::BellPair,
        master_gain: 0.5,
        mod_to_mod_index: 0.30,
        mod_to_vibrato: 0.0,
        lfo_rate_hz: 4.0,
        pitch_bend_range_semis: 2.0,
        operators: [FmOperator::default(); 6],
    };
    config.operators[0] = FmOperator {
        ratio: 1.0,
        level: 1.0,
        env: carrier_env,
        ..FmOperator::default()
    };
    config.operators[1] = FmOperator {
        ratio: 3.5,
        level: 2.0,
        velocity_sens: 0.6,
        env: mod_env,
        ..FmOperator::default()
    };
    config.operators[2] = FmOperator {
        ratio: 7.0,
        level: 1.4,
        velocity_sens: 0.5,
        env: mod_env,
        ..FmOperator::default()
    };
    Patch {
        name: "fm_bell".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Fm,
            fm_config: config,
            gain: 0.55,
            pan: 0.0,
            reverb_send: 0.55,
            ..PatchParams::default()
        },
    }
}

/// FM brass (Algorithm 16 - one carrier, three modulators + chain).
/// Bright, plastic, the classic DX7 brass-stack sound. Vibrato on
/// the mod wheel gives expressive playing.
fn fm_brass() -> Patch {
    use crate::fm::{FmAlgorithm, FmConfig, FmOperator};
    let carrier_env = AdsrParams {
        attack: 0.05,
        hold: 0.0,
        decay: 0.30,
        sustain: 0.85,
        release: 0.30,
    };
    let mod_env = AdsrParams {
        attack: 0.05,
        hold: 0.0,
        decay: 0.40,
        sustain: 0.60,
        release: 0.30,
    };
    let mut config = FmConfig {
        algorithm: FmAlgorithm::Algo16,
        master_gain: 0.45,
        mod_to_mod_index: 0.55,
        mod_to_vibrato: 0.15,
        lfo_rate_hz: 5.0,
        pitch_bend_range_semis: 2.0,
        operators: [FmOperator::default(); 6],
    };
    config.operators[0] = FmOperator {
        ratio: 1.0,
        level: 1.0,
        env: carrier_env,
        ..FmOperator::default()
    };
    // Three modulators of the carrier: ratios 2, 3, 4 give brass-y
    // even harmonic dominance.
    config.operators[1] = FmOperator {
        ratio: 2.0,
        level: 1.3,
        velocity_sens: 0.5,
        env: mod_env,
        ..FmOperator::default()
    };
    config.operators[2] = FmOperator {
        ratio: 3.0,
        level: 1.1,
        velocity_sens: 0.4,
        env: mod_env,
        ..FmOperator::default()
    };
    config.operators[3] = FmOperator {
        ratio: 4.0,
        level: 0.9,
        velocity_sens: 0.4,
        env: mod_env,
        ..FmOperator::default()
    };
    // Chain Op6 -> Op5 -> Op3
    config.operators[4] = FmOperator {
        ratio: 5.0,
        level: 0.7,
        velocity_sens: 0.3,
        env: mod_env,
        ..FmOperator::default()
    };
    config.operators[5] = FmOperator {
        ratio: 7.0,
        level: 0.5,
        feedback: 0.35,
        velocity_sens: 0.3,
        env: mod_env,
        ..FmOperator::default()
    };
    Patch {
        name: "fm_brass".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Fm,
            fm_config: config,
            gain: 0.5,
            pan: 0.0,
            reverb_send: 0.25,
            ..PatchParams::default()
        },
    }
}

/// FM bass (Two-Op stack). Carrier sine + modulator at ratio 2.0
/// with feedback gives a punchy, harmonic-rich bass that pokes
/// through any mix. Common FM bass patch in trance / techno.
fn fm_bass() -> Patch {
    use crate::fm::{FmAlgorithm, FmConfig, FmOperator};
    let carrier_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.30,
        sustain: 0.75,
        release: 0.10,
    };
    let mod_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.18,
        sustain: 0.35,
        release: 0.08,
    };
    let mut config = FmConfig {
        algorithm: FmAlgorithm::TwoOp,
        master_gain: 0.65,
        mod_to_mod_index: 0.50,
        mod_to_vibrato: 0.0,
        lfo_rate_hz: 5.0,
        pitch_bend_range_semis: 2.0,
        operators: [FmOperator::default(); 6],
    };
    config.operators[0] = FmOperator {
        ratio: 1.0,
        level: 1.0,
        env: carrier_env,
        ..FmOperator::default()
    };
    config.operators[1] = FmOperator {
        ratio: 2.0,
        level: 1.5,
        velocity_sens: 0.7,
        feedback: 0.45,
        env: mod_env,
        ..FmOperator::default()
    };
    Patch {
        name: "fm_bass".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Fm,
            fm_config: config,
            gain: 0.55,
            pan: 0.0,
            reverb_send: 0.05,
            ..PatchParams::default()
        },
    }
}

/// FM marimba (Two-Op stack with very short modulator envelope).
/// Modulator at ratio 3.5 with attack 0 decay 60 ms gives the
/// percussive wooden mallet character.
fn fm_marimba() -> Patch {
    use crate::fm::{FmAlgorithm, FmConfig, FmOperator};
    let carrier_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.80,
        sustain: 0.0,
        release: 0.30,
    };
    let mod_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.06,
        sustain: 0.0,
        release: 0.05,
    };
    let mut config = FmConfig {
        algorithm: FmAlgorithm::TwoOp,
        master_gain: 0.55,
        mod_to_mod_index: 0.20,
        mod_to_vibrato: 0.0,
        lfo_rate_hz: 5.0,
        pitch_bend_range_semis: 2.0,
        operators: [FmOperator::default(); 6],
    };
    config.operators[0] = FmOperator {
        ratio: 1.0,
        level: 1.0,
        env: carrier_env,
        ..FmOperator::default()
    };
    config.operators[1] = FmOperator {
        ratio: 3.5,
        level: 1.8,
        velocity_sens: 0.5,
        env: mod_env,
        ..FmOperator::default()
    };
    Patch {
        name: "fm_marimba".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Fm,
            fm_config: config,
            gain: 0.55,
            pan: 0.0,
            reverb_send: 0.30,
            ..PatchParams::default()
        },
    }
}

/// Additive organ via the 6-carrier additive algorithm (DX7 Alg 32).
/// Six harmonically-related sines summed in parallel make a clean
/// tonewheel-organ-style timbre. Drawbar levels emulate Hammond
/// 16'/8'/5⅓'/4'/2⅔'/2' drawbars.
fn fm_organ() -> Patch {
    use crate::fm::{FmAlgorithm, FmConfig, FmOperator};
    let env = AdsrParams {
        attack: 0.005,
        hold: 0.0,
        decay: 0.0,
        sustain: 1.0,
        release: 0.10,
    };
    let mut config = FmConfig {
        algorithm: FmAlgorithm::Algo32,
        master_gain: 0.35,
        mod_to_mod_index: 0.0,
        mod_to_vibrato: 0.20,
        lfo_rate_hz: 6.0,
        pitch_bend_range_semis: 2.0,
        operators: [FmOperator::default(); 6],
    };
    // Hammond-style drawbar mix: 16' / 8' / 5⅓' / 4' / 2⅔' / 2'
    // corresponding to ratios 0.5, 1.0, 1.5, 2.0, 3.0, 4.0.
    let drawbars = [
        (0.5, 0.80),
        (1.0, 1.00),
        (1.5, 0.50),
        (2.0, 0.65),
        (3.0, 0.35),
        (4.0, 0.45),
    ];
    for (i, (r, l)) in drawbars.iter().enumerate() {
        config.operators[i] = FmOperator {
            ratio: *r,
            level: *l,
            velocity_sens: 0.10,
            env,
            ..FmOperator::default()
        };
    }
    // Op6 self-feedback adds organ key-click character.
    config.operators[5].feedback = 0.10;
    Patch {
        name: "fm_organ".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Fm,
            fm_config: config,
            gain: 0.50,
            pan: 0.0,
            reverb_send: 0.20,
            ..PatchParams::default()
        },
    }
}

/// DX7 TUBULAR BELLS-style metallic resonance. Algo1 chain with
/// inharmonic ratios. Long decay, mod wheel sweeps the chain
/// modulator level for "bell scrape" expression.
fn fm_bell_chain() -> Patch {
    use crate::fm::{FmAlgorithm, FmConfig, FmOperator};
    let carrier_env = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 4.0,
        sustain: 0.0,
        release: 1.50,
    };
    let mod_env_fast = AdsrParams {
        attack: 0.001,
        hold: 0.0,
        decay: 0.60,
        sustain: 0.0,
        release: 0.40,
    };
    let mod_env_slow = AdsrParams {
        attack: 0.05,
        hold: 0.0,
        decay: 2.0,
        sustain: 0.15,
        release: 0.80,
    };
    let mut config = FmConfig {
        algorithm: FmAlgorithm::Algo1,
        master_gain: 0.4,
        mod_to_mod_index: 0.65,
        mod_to_vibrato: 0.05,
        lfo_rate_hz: 4.5,
        pitch_bend_range_semis: 2.0,
        operators: [FmOperator::default(); 6],
    };
    // Carrier 1 (Op1) and its modulator Op2.
    config.operators[0] = FmOperator {
        ratio: 1.0,
        level: 1.0,
        env: carrier_env,
        ..FmOperator::default()
    };
    config.operators[1] = FmOperator {
        ratio: 3.5,
        level: 1.2,
        velocity_sens: 0.5,
        env: mod_env_fast,
        ..FmOperator::default()
    };
    // Carrier 2 (Op3): Op4 -> Op5 -> Op6 chain modulates this carrier.
    config.operators[2] = FmOperator {
        ratio: 2.01,
        level: 0.7,
        env: carrier_env,
        ..FmOperator::default()
    };
    config.operators[3] = FmOperator {
        ratio: 7.0,
        level: 1.0,
        velocity_sens: 0.4,
        env: mod_env_fast,
        ..FmOperator::default()
    };
    config.operators[4] = FmOperator {
        ratio: 11.0,
        level: 0.7,
        velocity_sens: 0.3,
        env: mod_env_slow,
        ..FmOperator::default()
    };
    config.operators[5] = FmOperator {
        ratio: 1.0,
        level: 0.6,
        feedback: 0.55,
        velocity_sens: 0.3,
        env: mod_env_slow,
        ..FmOperator::default()
    };
    Patch {
        name: "fm_bell_chain".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Fm,
            fm_config: config,
            gain: 0.50,
            pan: 0.0,
            reverb_send: 0.60,
            ..PatchParams::default()
        },
    }
}

// ============================================================
// Multi-frame morphing wavetable presets
// ============================================================
//
// These patches drive the wavetable engine with a multi-frame
// table (Z-axis morph). The patch's `wavetable_pos` sets the
// static Z position; `mod_to_wavetable_pos` exposes it to the
// mod wheel; `lfo_to_wavetable_pos` makes the LFO sweep through
// the table for evolving timbres.

/// Slow-evolving pad on the harmonic-sweep wavetable (id 10).
/// LFO1 modulates Z position at 0.06 Hz so the timbre breathes
/// across a full bar cycle. Mod-wheel jumps the timbre forward.
fn morph_pad() -> Patch {
    Patch {
        name: "morph_pad".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 10,
            wavetable_pos: 0.2,
            mod_to_wavetable_pos: 0.6,
            lfo_to_wavetable_pos: 0.35,
            amp_env: AdsrParams {
                attack: 0.80,
                hold: 0.0,
                decay: 1.5,
                sustain: 0.85,
                release: 1.80,
            },
            filt_env: AdsrParams {
                attack: 0.5,
                hold: 0.0,
                decay: 1.5,
                sustain: 0.75,
                release: 1.2,
            },
            filt_env_amount: 0.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_200.0,
            resonance: 0.12,
            key_track: 0.30,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.06,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.10,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.5,
            portamento: 0.0,
            gain: 0.40,
            pan: 0.0,
            reverb_send: 0.50,
            lfo_fade_in_s: 0.50,
            filter_topology: FilterTopology::Ladder,
            drive_pre: 0.05,
            ..PatchParams::default()
        },
    }
}

/// Sine-to-saw morph lead. Mod wheel sweeps the timbre from clean
/// sine (clean low pitches) all the way to bright saw (full
/// harmonic content): the iconic flagship-wavetable expressivity.
fn morph_lead() -> Patch {
    Patch {
        name: "morph_lead".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 8, // sine -> saw
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 1.0,
            lfo_to_wavetable_pos: 0.10,
            amp_env: AdsrParams {
                attack: 0.015,
                hold: 0.0,
                decay: 0.25,
                sustain: 0.85,
                release: 0.25,
            },
            filt_env: AdsrParams {
                attack: 0.010,
                hold: 0.0,
                decay: 0.35,
                sustain: 0.55,
                release: 0.20,
            },
            filt_env_amount: 1.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_800.0,
            resonance: 0.25,
            key_track: 0.55,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 5.5,
            lfo_to_pitch: 0.08,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.15,
            mod_to_cutoff: 1.0,
            portamento: 0.04,
            gain: 0.45,
            pan: 0.0,
            reverb_send: 0.20,
            filter_topology: FilterTopology::Ladder,
            drive_pre: 0.12,
            lfo_fade_in_s: 0.35,
            ..PatchParams::default()
        },
    }
}

/// Vowel pad: morphs through A → E → I → O → U as Z sweeps. The
/// LFO drives Z slowly so the pad "talks". Mod wheel locks the
/// vowel (overrides the LFO via depth precedence).
fn vowel_pad() -> Patch {
    Patch {
        name: "vowel_pad".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 11, // vowel formant morph
            wavetable_pos: 0.25,
            mod_to_wavetable_pos: 0.75,
            lfo_to_wavetable_pos: 0.40,
            amp_env: AdsrParams {
                attack: 0.50,
                hold: 0.0,
                decay: 1.0,
                sustain: 0.90,
                release: 1.20,
            },
            filt_env: AdsrParams {
                attack: 0.4,
                hold: 0.0,
                decay: 1.0,
                sustain: 0.80,
                release: 0.8,
            },
            filt_env_amount: 0.6,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 1_500.0,
            resonance: 0.20,
            key_track: 0.40,
            lfo_shape: Waveform::Triangle,
            lfo_freq_hz: 0.12,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.20,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.6,
            portamento: 0.0,
            gain: 0.42,
            pan: 0.0,
            reverb_send: 0.55,
            lfo_fade_in_s: 0.30,
            filter_topology: FilterTopology::Ladder,
            ..PatchParams::default()
        },
    }
}

/// PWM bass: pulse-width morph wavetable (id 13). The LFO sweeps
/// PWM (Z position) at a moderate rate giving the classic
/// "rotating PWM" 80s bass character.
fn pwm_bass() -> Patch {
    Patch {
        name: "pwm_bass".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 13, // PWM morph
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.6,
            lfo_to_wavetable_pos: 0.45,
            amp_env: AdsrParams {
                attack: 0.005,
                hold: 0.0,
                decay: 0.20,
                sustain: 0.85,
                release: 0.10,
            },
            filt_env: AdsrParams {
                attack: 0.005,
                hold: 0.0,
                decay: 0.15,
                sustain: 0.0,
                release: 0.06,
            },
            filt_env_amount: 1.2,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 450.0,
            resonance: 0.30,
            key_track: 0.40,
            lfo_shape: Waveform::Sine,
            lfo_freq_hz: 0.7,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.05,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.8,
            portamento: 0.06,
            gain: 0.50,
            pan: 0.0,
            reverb_send: 0.05,
            filter_topology: FilterTopology::Ladder,
            drive_pre: 0.20,
            ..PatchParams::default()
        },
    }
}

/// Evolving bell: bell timbre transitions from bright FM-like
/// attack to warm sine body as Z sweeps from 0 to 1. LFO drives
/// the transition over the note's lifespan.
fn evolving_bell() -> Patch {
    Patch {
        name: "evolving_bell".into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Wavetable,
            wavetable_id: 12, // bell evolution
            wavetable_pos: 0.0,
            mod_to_wavetable_pos: 0.3,
            lfo_to_wavetable_pos: 0.7,
            amp_env: AdsrParams {
                attack: 0.001,
                hold: 0.0,
                decay: 2.5,
                sustain: 0.0,
                release: 1.2,
            },
            filt_env: AdsrParams::default(),
            filt_env_amount: 0.0,
            filter_mode: FilterMode::HighPass,
            cutoff_hz: 200.0,
            resonance: 0.10,
            key_track: 0.0,
            lfo_shape: Waveform::Saw, // ramp from bright to warm
            lfo_freq_hz: 0.4,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            lfo_to_amp: 0.0,
            mod_to_pitch: 0.0,
            mod_to_cutoff: 0.0,
            portamento: 0.0,
            gain: 0.50,
            pan: 0.0,
            reverb_send: 0.55,
            unison_voices: 2,
            unison_detune_cents: 6.0,
            unison_stereo: 0.40,
            unison_phase_random: 0.5,
            voice_drift: 0.20,
            ..PatchParams::default()
        },
    }
}

// ============================================================
// Single-drum-on-tonal-channel presets (VoiceKindTag::Drum)
// ============================================================
//
// These let a producer put one drum element on its own bus (its
// own pan, volume, sends, sidechain target). Without these, all
// drum elements share MIDI channel 10 in the synth's GM drum
// dispatch, so they all share one set of sends. Putting the kick
// on `synth 'kick909_bus' @ ch=11` (or whatever channel) gives
// the kick a dedicated routing path - the dry-kick-while-other-
// drums-are-wet problem becomes trivially solvable.
//
// The patch's `pan`, `gain`, `reverb_send` work as normal. Note-on
// triggers the drum at the played MIDI note's velocity (the drum
// is one-shot and not pitched by note number - pitch comes from
// the recipe and any `param x.tune` modifier).

fn drum_bus_patch(name: &str, kind: crate::drums::DrumKind) -> Patch {
    Patch {
        name: name.into(),
        params: PatchParams {
            voice_kind: VoiceKindTag::Drum,
            drum_kind: kind,
            gain: 1.0,
            pan: 0.0,
            reverb_send: 0.0, // Default to dry; the bus-level send takes over.
            ..PatchParams::default()
        },
    }
}

/// TR-909 kick on its own bus. Use to put the kick on a dedicated
/// MIDI channel with its own (typically dry) reverb / delay routing.
fn kick909_bus() -> Patch {
    drum_bus_patch("kick909_bus", crate::drums::DrumKind::Kick909)
}

/// TR-808 kick on its own bus.
fn kick808_bus() -> Patch {
    drum_bus_patch("kick808_bus", crate::drums::DrumKind::Kick808)
}

/// Acoustic kick on its own bus.
fn kick_acoustic_bus() -> Patch {
    drum_bus_patch("kick_acoustic_bus", crate::drums::DrumKind::KickAcoustic)
}

/// TR-909 snare on its own bus.
fn snare909_bus() -> Patch {
    drum_bus_patch("snare909_bus", crate::drums::DrumKind::Snare909)
}

/// Acoustic snare on its own bus.
fn snare_acoustic_bus() -> Patch {
    drum_bus_patch("snare_acoustic_bus", crate::drums::DrumKind::SnareAcoustic)
}

/// TR-909 clap on its own bus.
fn clap909_bus() -> Patch {
    drum_bus_patch("clap909_bus", crate::drums::DrumKind::Clap909)
}

/// TR-808 closed hi-hat on its own bus.
fn hat_closed_808_bus() -> Patch {
    drum_bus_patch("hat_closed_808_bus", crate::drums::DrumKind::HatClosed808)
}

/// TR-808 open hi-hat on its own bus.
fn hat_open_808_bus() -> Patch {
    drum_bus_patch("hat_open_808_bus", crate::drums::DrumKind::HatOpen808)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unwrap_preset(name: &str) -> Patch {
        lookup(name).unwrap_or_else(|| panic!("preset `{name}` must resolve"))
    }

    #[test]
    fn all_named_presets_resolve() {
        for name in names() {
            let p = unwrap_preset(name);
            assert_eq!(p.name, *name, "lookup({name}) returned {}", p.name);
        }
    }

    #[test]
    fn unknown_preset_returns_none() {
        assert!(
            lookup("nonexistent_preset").is_none(),
            "lookup of unknown preset must return None so callers can reject at load time",
        );
        // Specifically: the fictional `drums` preset is removed and
        // must surface as a load-time error (Issue 9 in the DSL
        // handoff). Channel-9 drum dispatch is opted into via
        // `bus drums : synth 'default' @ ch=10`, never via preset.
        assert!(lookup("drums").is_none());
        assert!(lookup("kit").is_none());
    }

    #[test]
    fn every_documented_preset_resolves() {
        let documented = [
            "default",
            "piano",
            "epiano",
            "organ",
            "strings",
            "brass",
            "pad",
            "lead",
            "bass",
            "pluck",
            "bell",
            "choir",
            "synth",
            "sawtooth_pad",
            "harmonic_bell",
            "square_lead",
            "hollow_flute",
            "piano_hit",
            "bass_pluck",
        ];
        for name in documented {
            let p = unwrap_preset(name);
            assert_eq!(p.name, name, "lookup({name}) returned {}", p.name);
        }
    }

    #[test]
    fn flagship_presets_resolve_and_use_new_features() {
        // The flagship-quality presets must (a) resolve, (b) match
        // their name, and (c) actually use one of the new Patch
        // features (unison, drift, drive, ladder, pink noise, LFO2,
        // or FM voice kind) so refactors cannot accidentally
        // strip the upgrades.
        let flagships = [
            "supersaw",
            "deep_bass",
            "warm_pad",
            "analog_strings",
            "acid_bass",
            "soft_lead",
            "micro_pluck",
            "glass_bell",
            "reese_bass",
            "vocal_stab",
            "ambient_drone",
            // FM-engine flagships:
            "fm_epiano",
            "fm_bell",
            "fm_brass",
            "fm_bass",
            "fm_marimba",
            "fm_organ",
            "fm_bell_chain",
            // Multi-frame morphing wavetable flagships:
            "morph_pad",
            "morph_lead",
            "vowel_pad",
            "pwm_bass",
            "evolving_bell",
        ];
        for name in flagships {
            let p = unwrap_preset(name);
            assert_eq!(p.name, name);
            let uses_unison = p.unison_voices > 1;
            let uses_drift = p.voice_drift > 0.0;
            let uses_drive = p.drive_pre > 0.0 || p.drive_post > 0.0;
            let uses_ladder = matches!(p.filter_topology, FilterTopology::Ladder);
            let uses_pink = p.noise_pink;
            let uses_lfo2 = p.lfo2_freq_hz > 0.0;
            let uses_fm = matches!(p.voice_kind, VoiceKindTag::Fm);
            let uses_morph = matches!(p.voice_kind, VoiceKindTag::Wavetable)
                && (p.lfo_to_wavetable_pos > 0.0 || p.mod_to_wavetable_pos > 0.0);
            assert!(
                uses_unison
                    || uses_drift
                    || uses_drive
                    || uses_ladder
                    || uses_pink
                    || uses_lfo2
                    || uses_fm
                    || uses_morph,
                "{name}: should engage at least one flagship feature",
            );
        }
    }

    #[test]
    fn supersaw_uses_seven_voice_stack() {
        // Specifically: the supersaw preset is the JP-8000 7-osc
        // stack. If an edit drops the unison count, this
        // test catches it.
        let p = unwrap_preset("supersaw");
        assert_eq!(p.unison_voices, 7);
        assert!(p.unison_detune_cents >= 15.0);
        assert!(p.unison_stereo > 0.6);
    }

    #[test]
    fn aliases_resolve_to_epiano() {
        for alias in ["epiano", "e_piano", "rhodes"] {
            let p = unwrap_preset(alias);
            assert_eq!(p.name, "epiano", "alias {alias}");
        }
    }

    #[test]
    fn every_preset_passes_sanity_ranges() {
        for name in names() {
            let p = unwrap_preset(name);
            assert!(
                (0.0..=1.5).contains(&p.osc1_level),
                "{name}: osc1_level {} out of [0, 1.5]",
                p.osc1_level
            );
            assert!(
                (0.0..=1.5).contains(&p.osc2_level),
                "{name}: osc2_level {} out of [0, 1.5]",
                p.osc2_level
            );
            assert!(
                (0.0..=1.5).contains(&p.sub_level),
                "{name}: sub_level {} out of [0, 1.5]",
                p.sub_level
            );
            assert!(
                (0.0..=1.5).contains(&p.noise_level),
                "{name}: noise_level {} out of [0, 1.5]",
                p.noise_level
            );
            assert!(
                (20.0..=20_000.0).contains(&p.cutoff_hz),
                "{name}: cutoff_hz {} out of [20, 20000]",
                p.cutoff_hz
            );
            assert!(
                (0.0..=1.0).contains(&p.reverb_send),
                "{name}: reverb_send {} out of [0, 1]",
                p.reverb_send
            );
            assert!(
                (-1.0..=1.0).contains(&p.pan),
                "{name}: pan {} out of [-1, 1]",
                p.pan
            );
        }
    }

    #[test]
    fn voice_kind_metadata_is_coherent() {
        use crate::patch::VoiceKindTag;
        use crate::sample::SampleRegistry;
        use crate::wavetable::WavetableRegistry;
        let wt = WavetableRegistry::default_set();
        let smp = SampleRegistry::default_set();
        for name in names() {
            let p = unwrap_preset(name);
            match p.voice_kind {
                VoiceKindTag::Subtractive | VoiceKindTag::Drum => {}
                VoiceKindTag::Wavetable => {
                    assert!(
                        wt.get(p.wavetable_id).is_some(),
                        "{name}: wavetable_id {} not in default registry",
                        p.wavetable_id
                    );
                }
                VoiceKindTag::Sample => {
                    assert!(
                        smp.get(p.sample_clip_id).is_some(),
                        "{name}: sample_clip_id {} not in default registry",
                        p.sample_clip_id
                    );
                }
                VoiceKindTag::Fm => {
                    // FM presets carry their config inline; the only
                    // thing to validate is that at least one carrier
                    // has a non-zero level so the patch makes sound.
                    let topo = p.fm_config.algorithm.topology();
                    let has_audible_carrier = topo
                        .carriers
                        .iter()
                        .any(|&i| p.fm_config.operators[i].level > 0.0);
                    assert!(
                        has_audible_carrier,
                        "{name}: FM patch has no audible carrier",
                    );
                }
            }
        }
    }

    #[test]
    fn new_voice_kind_presets_resolve() {
        for name in [
            "sawtooth_pad",
            "harmonic_bell",
            "square_lead",
            "hollow_flute",
        ] {
            let p = unwrap_preset(name);
            assert_eq!(p.voice_kind, crate::patch::VoiceKindTag::Wavetable);
            assert_eq!(p.name, name);
        }
        for name in ["piano_hit", "bass_pluck"] {
            let p = unwrap_preset(name);
            assert_eq!(p.voice_kind, crate::patch::VoiceKindTag::Sample);
            assert_eq!(p.name, name);
        }
    }

    #[test]
    fn names_list_is_complete() {
        for name in names() {
            let p = unwrap_preset(name);
            assert_eq!(p.name, *name);
        }
    }
}
