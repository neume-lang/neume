//! Built-in synth wrapped as a [`PluginHost`].
//!
//! Gives the engine a single uniform abstraction over plugin
//! instruments: VST3, CLAP, and the built-in subtractive / wavetable
//! / sample synth in [`neume_synth::DefaultSynth`] all implement the
//! same [`PluginHost`] trait. A track declared `bus X : synth
//! 'preset'` carries a `BuiltinSynthHost` in its plugin sidecar; the
//! engine routes [`PluginEvent`]s to it through the standard plugin
//! pipeline. Parameter automation (`param X.cutoff = lfo(...)`)
//! reaches the audio thread the same way it does for a VST3 plugin:
//! the param runtime samples each evaluator per block and emits a
//! `PluginEvent::ParamValue { id, value }`, and `set_param` writes
//! into the channel's patch field.

use std::{collections::BTreeMap, sync::Arc};

use neume_engine::synth::TrackSynth;
use neume_rt::plugin_host::{
    MidiMappingSummary, ParamValueCache, PluginEvent, PluginHost, PluginHostError, PluginParam,
    PluginParamFlags,
};
use neume_synth::patch::PatchField;
use neume_synth::{DRUM_CHANNEL, DrumKind, DrumModifiers, gm_map};

/// Adapter from native plugin events to one portable track instrument.
pub struct BuiltinSynthHost {
    instrument: TrackSynth,
    drum_kit: BTreeMap<u8, DrumKind>,
    drum_modifiers: DrumModifiers,
    /// Lock-free per-parameter value cache. `process` mirrors the
    /// synth's live patch fields here every block so control-side
    /// display reads the last-processed value through
    /// [`PluginHost::param_value_cache`] without the audio-world lock.
    param_cache: Arc<ParamValueCache>,
}

impl BuiltinSynthHost {
    /// Construct a host bound to `preset_name` (a registered
    /// [`neume_synth::presets::lookup`] name) on MIDI channel `channel`. The synth
    /// is allocated lazily inside [`activate`](PluginHost::activate)
    /// because that is the call where the sample rate is fixed.
    ///
    /// # Errors
    ///
    /// Returns `Err(preset_name)` when `preset_name` is not a
    /// registered preset.
    pub fn new(preset_name: impl Into<String>, channel: u8) -> Result<Self, String> {
        Ok(Self {
            instrument: TrackSynth::new(preset_name, channel)?,
            drum_kit: BTreeMap::new(),
            drum_modifiers: DrumModifiers::IDENTITY,
            param_cache: Arc::new(ParamValueCache::default()),
        })
    }

    pub(crate) fn set_drum_kit(&mut self, kit: BTreeMap<u8, DrumKind>) {
        self.drum_kit = kit;
    }

    /// MIDI channel this host routes events on.
    #[must_use]
    pub fn channel(&self) -> u8 {
        self.instrument.channel()
    }

    /// Currently loaded preset name.
    #[must_use]
    pub fn preset(&self) -> &str {
        self.instrument.preset()
    }

    fn field_for_id(id: u32) -> Option<PatchField> {
        PatchField::from_id(u16::try_from(id).ok()?)
    }
}

impl PluginHost for BuiltinSynthHost {
    fn activate(
        &mut self,
        sample_rate: f32,
        _max_block_size: usize,
    ) -> Result<(), PluginHostError> {
        self.instrument.activate(sample_rate).map_err(|unknown| {
            PluginHostError::ActivationFailed(format!("unknown synth preset `{unknown}`"))
        })?;
        self.param_cache = Arc::new(ParamValueCache::new(
            self.params().into_iter().map(|p| (p.id, p.value)),
        ));
        Ok(())
    }

    fn process(
        &mut self,
        _input: &[f32],
        output: &mut [f32],
        events: &[PluginEvent],
    ) -> Result<(), PluginHostError> {
        let active = self.instrument.render(output, |synth, patch_channel| {
            for ev in events {
                match *ev {
                    PluginEvent::NoteOn {
                        channel,
                        key,
                        velocity,
                        frame,
                    } => {
                        if channel == DRUM_CHANNEL && velocity > 0 {
                            let kind = self
                                .drum_kit
                                .get(&key)
                                .copied()
                                .unwrap_or_else(|| gm_map(key));
                            synth.note_on_drum_kind(
                                channel,
                                kind,
                                velocity,
                                self.drum_modifiers,
                                frame,
                            );
                        } else {
                            synth.note_on(channel, key, velocity, frame);
                        }
                    }
                    PluginEvent::NoteOff {
                        channel,
                        key,
                        frame,
                    } => {
                        synth.note_off(channel, key, frame);
                    }
                    PluginEvent::Cc {
                        channel,
                        cc,
                        value,
                        frame,
                    } => {
                        synth.cc(channel, cc, value, frame);
                    }
                    PluginEvent::PitchBend {
                        channel,
                        value,
                        frame,
                    } => {
                        synth.pitch_bend(channel, value, frame);
                    }
                    PluginEvent::ChannelPressure { .. } | PluginEvent::PolyAftertouch { .. } => {
                        // The built-in synth does not respond to aftertouch.
                    }
                    PluginEvent::ParamValue { id, value, .. } => {
                        if let Some(field) = Self::field_for_id(id) {
                            synth.set_patch_field(patch_channel, field, value);
                        }
                    }
                }
            }
        });
        // Mirror the synth's live patch fields into the lock-free cache
        // so control-side display reads the last-processed value without
        // the audio-world lock. Plain relaxed atomic stores, no
        // allocation.
        if active {
            for (i, field) in PatchField::ALL.iter().enumerate() {
                self.param_cache
                    .store(i as u32, self.instrument.patch_field(*field));
            }
        }
        Ok(())
    }

    fn set_drum_modifiers(&mut self, modifiers: DrumModifiers) {
        self.drum_modifiers = modifiers;
    }

    fn deactivate(&mut self) {
        self.instrument.deactivate();
        self.param_cache = Arc::new(ParamValueCache::default());
    }

    fn params(&self) -> Vec<PluginParam> {
        PatchField::ALL
            .iter()
            .map(|field| {
                let (min, max) = field.range();
                PluginParam {
                    id: u32::from(field.id()),
                    name: field.canonical_name().to_owned(),
                    min,
                    max,
                    default: self.instrument.preset_value(*field),
                    value: self.instrument.patch_field(*field),
                    flags: PluginParamFlags {
                        is_automatable: true,
                        ..PluginParamFlags::default()
                    },
                }
            })
            .collect()
    }

    fn set_param(&mut self, id: u32, value: f32) -> Result<(), PluginHostError> {
        let Some(field) = Self::field_for_id(id) else {
            return Err(PluginHostError::HostFailure(format!(
                "built-in synth has no parameter with id {id}"
            )));
        };
        self.instrument.set_patch_field(field, value);
        self.param_cache
            .store(id, self.instrument.patch_field(field));
        Ok(())
    }

    fn get_param(&self, id: u32) -> Option<f32> {
        Self::field_for_id(id).map(|field| self.instrument.patch_field(field))
    }

    fn param_value_cache(&self) -> Option<Arc<ParamValueCache>> {
        Some(self.param_cache.clone())
    }

    fn lookup_param_id(&self, name: &str) -> Option<u32> {
        PatchField::from_name(name).map(|field| u32::from(field.id()))
    }

    fn param_range(&self, id: u32) -> Option<(f32, f32)> {
        Self::field_for_id(id).map(PatchField::range)
    }

    fn plugin_name(&self) -> &str {
        self.instrument.preset()
    }

    fn plugin_vendor(&self) -> &'static str {
        "neume-synth"
    }

    fn midi_mapping_summary(&self) -> Option<MidiMappingSummary> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(preset: &str, channel: u8) -> BuiltinSynthHost {
        BuiltinSynthHost::new(preset, channel).expect("preset registered")
    }

    #[test]
    fn unknown_preset_is_rejected_at_construction() {
        match BuiltinSynthHost::new("nonexistent_preset", 0) {
            Ok(_) => panic!("expected unknown preset to be rejected"),
            Err(name) => assert_eq!(name, "nonexistent_preset"),
        }
    }

    #[test]
    fn drums_preset_is_not_admitted() {
        // GM drum dispatch is keyed on `channel == 9`, not on the
        // preset name. The blessed shape is `bus drums @ ch=10 :
        // synth 'default'`.
        assert!(BuiltinSynthHost::new("drums", 9).is_err());
    }

    #[test]
    fn params_advertise_every_patch_field() {
        let mut h = host("default", 0);
        h.activate(48_000.0, 512).unwrap();
        let params = h.params();
        assert_eq!(params.len(), PatchField::ALL.len());
        let cutoff_id = h.lookup_param_id("cutoff").unwrap();
        let listed = params.iter().find(|p| p.id == cutoff_id).unwrap();
        assert_eq!(listed.name, "cutoff");
        assert_eq!((listed.min, listed.max), PatchField::Cutoff.range());
    }

    #[test]
    fn set_param_round_trips_into_synth_patch() {
        let mut h = host("default", 0);
        h.activate(48_000.0, 512).unwrap();
        let id = h.lookup_param_id("cutoff").unwrap();
        h.set_param(id, 2_500.0).unwrap();
        let back = h.get_param(id).unwrap();
        assert!((back - 2_500.0).abs() < 1e-1);
    }

    #[test]
    fn name_aliases_resolve_to_same_param_id() {
        let h = host("default", 0);
        let canonical = h.lookup_param_id("cutoff").unwrap();
        let alias = h.lookup_param_id("Filter Cutoff").unwrap();
        assert_eq!(canonical, alias);
    }

    #[test]
    fn process_renders_a_note_through_default_preset() {
        let mut h = host("default", 0);
        h.activate(48_000.0, 256).unwrap();
        let mut out = vec![0.0f32; 512];
        let events = vec![PluginEvent::NoteOn {
            channel: 0,
            key: 60,
            velocity: 100,
            frame: 0,
        }];
        h.process(&[], &mut out, &events).unwrap();
        let peak = out.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.0, "expected non-zero output on note-on");
    }

    #[test]
    fn param_value_event_inside_process_writes_through() {
        let mut h = host("default", 0);
        h.activate(48_000.0, 256).unwrap();
        let id = h.lookup_param_id("resonance").unwrap();
        let events = vec![PluginEvent::ParamValue {
            id,
            value: 0.75,
            frame: 0,
        }];
        let mut out = vec![0.0f32; 512];
        h.process(&[], &mut out, &events).unwrap();
        let back = h.get_param(id).unwrap();
        assert!((back - 0.75).abs() < 1e-6);
    }
}
