//! Portable built-in synthesis driven by prepared programs and audio buffers.

use std::sync::Arc;

use neume_synth::patch::PatchField;
use neume_synth::{
    DRUM_CHANNEL, DefaultSynth, DrumKind, DrumModifiers, TuningTable, gm_map, presets,
};

use crate::scheduler::{Destination, DispatchedEvent, SchedEvent};

const MIDI_CHANNELS: usize = 16;

/// A resolved preset assignment to install before starting the renderer.
pub struct SynthProgramAssignment<'a> {
    /// Track label used when reporting an unknown preset.
    pub track: &'a str,
    /// Zero-based MIDI channel targeted by the assignment.
    pub channel: u8,
    /// Registered built-in preset name.
    pub preset: &'a str,
}

/// A prepared track selected an unknown built-in preset.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("track `{track}` selects unknown synth preset `{preset}` on MIDI channel {channel}")]
pub struct SynthProgramPrepareError {
    /// Candidate track carrying the invalid output tag.
    pub track: String,
    /// Zero-based MIDI channel.
    pub channel: u8,
    /// Unknown preset key.
    pub preset: String,
}

/// Construct the multi-channel synth and install its prepared programs and tuning.
pub fn prepare_default_synth<'a>(
    sample_rate: f32,
    tuning: Option<&str>,
    programs: impl IntoIterator<Item = SynthProgramAssignment<'a>>,
) -> Result<DefaultSynth, SynthProgramPrepareError> {
    let mut synth = DefaultSynth::new(sample_rate);
    for program in programs {
        synth
            .set_program(program.channel, program.preset)
            .map_err(|preset| SynthProgramPrepareError {
                track: program.track.to_owned(),
                channel: program.channel,
                preset,
            })?;
    }
    let tuning = tuning.and_then(TuningTable::named).map(Arc::new);
    for channel in 0..MIDI_CHANNELS as u8 {
        synth.set_channel_tuning(channel, tuning.as_ref().map(Arc::clone));
    }
    Ok(synth)
}

/// Deliver one event already routed to the multi-channel synth.
///
/// The caller owns source routing. `drum_modifiers` is sampled only for
/// a positive-velocity drum note and allows independent originating voices
/// to share one drum channel. Parameter and expression events handled by the
/// host-specific instrument path are ignored here.
pub fn dispatch_synth_event(
    synth: &mut DefaultSynth,
    event: &DispatchedEvent,
    drum_modifiers: impl FnOnce(&Destination) -> DrumModifiers,
) {
    dispatch_synth_event_with_kit(synth, event, |destination, key| {
        (gm_map(key), drum_modifiers(destination))
    });
}

/// Deliver one synth event with a prepared per-destination drum selection.
pub fn dispatch_synth_event_with_kit(
    synth: &mut DefaultSynth,
    event: &DispatchedEvent,
    drum: impl FnOnce(&Destination, u8) -> (DrumKind, DrumModifiers),
) {
    let frame = event.frame_offset;
    match &event.event {
        SchedEvent::NoteOn {
            channel,
            key,
            velocity,
            destination,
        } if *channel == DRUM_CHANNEL && *velocity > 0 => {
            let (kind, modifiers) = drum(destination, *key);
            synth.note_on_drum_kind(*channel, kind, *velocity, modifiers, frame);
        }
        SchedEvent::NoteOn {
            channel,
            key,
            velocity,
            ..
        } => synth.note_on(*channel, *key, *velocity, frame),
        SchedEvent::NoteOff { channel, key, .. } => synth.note_off(*channel, *key, frame),
        SchedEvent::Cc {
            channel, cc, value, ..
        } => synth.cc(*channel, *cc, *value, frame),
        SchedEvent::PitchBend { .. }
        | SchedEvent::ChannelPressure { .. }
        | SchedEvent::PolyAftertouch { .. }
        | SchedEvent::ParamValue { .. }
        | SchedEvent::Osc { .. } => {}
    }
}

/// Preallocated interleaved stereo output for each MIDI channel.
pub struct StereoSynthBuffers {
    channels: [Vec<f32>; MIDI_CHANNELS],
}

impl StereoSynthBuffers {
    /// Allocate each channel's stereo buffer before the first render.
    pub fn new(max_frames: usize) -> Self {
        Self {
            channels: std::array::from_fn(|_| vec![0.0; max_frames * 2]),
        }
    }

    /// Render a block into the leading `frames * 2` samples of each channel.
    /// The frame count must fit the prepared capacity.
    pub fn render(&mut self, synth: &mut DefaultSynth, frames: u32) {
        let mut channel_refs = self.channels.each_mut().map(Vec::as_mut_slice);
        synth.render_block_per_channel(&mut channel_refs, frames);
    }

    /// Borrow the prepared samples for a zero-based MIDI channel.
    #[must_use]
    pub fn channel(&self, channel: usize) -> &[f32] {
        &self.channels[channel]
    }

    /// Borrow a MIDI channel's buffer mutably for sources supplied by the caller.
    pub fn channel_mut(&mut self, channel: usize) -> &mut [f32] {
        &mut self.channels[channel]
    }
}

/// One independently routed built-in instrument and its prepared patch.
pub struct TrackSynth {
    synth: Option<DefaultSynth>,
    preset: String,
    channel: u8,
}

impl TrackSynth {
    /// Validate a preset and bind the instrument to its MIDI channel.
    pub fn new(preset: impl Into<String>, channel: u8) -> Result<Self, String> {
        let preset = preset.into();
        if presets::lookup(&preset).is_none() {
            return Err(preset);
        }
        Ok(Self {
            synth: None,
            preset,
            channel: channel.min(15),
        })
    }

    /// MIDI channel on which patch changes are applied.
    #[must_use]
    pub const fn channel(&self) -> u8 {
        self.channel
    }

    /// The registered preset used when the instrument is prepared.
    #[must_use]
    pub fn preset(&self) -> &str {
        &self.preset
    }

    /// Allocate the instrument for the output rate. The enclosing mix owns
    /// the master DSP chain, so this independent voice bypasses it.
    pub fn activate(&mut self, sample_rate: f32) -> Result<(), String> {
        let mut synth = DefaultSynth::new(sample_rate.max(8_000.0));
        synth.set_program(self.channel, &self.preset)?;
        synth.set_bypass_master_chain(true);
        self.synth = Some(synth);
        Ok(())
    }

    /// Discard the prepared instrument between render calls.
    pub fn deactivate(&mut self) {
        self.synth = None;
    }

    /// Return a field's default value from the validated preset.
    #[must_use]
    pub fn preset_value(&self, field: PatchField) -> f32 {
        presets::lookup(&self.preset)
            .expect("preset validated at construction")
            .field(field)
    }

    /// Return the active patch field, falling back to the preset before activation.
    #[must_use]
    pub fn patch_field(&self, field: PatchField) -> f32 {
        self.synth.as_ref().map_or_else(
            || self.preset_value(field),
            |synth| synth.patch_field(self.channel, field),
        )
    }

    /// Set a field on the active patch. Before activation the preset is retained.
    pub fn set_patch_field(&mut self, field: PatchField, value: f32) {
        if let Some(synth) = self.synth.as_mut() {
            synth.set_patch_field(self.channel, field, value);
        }
    }

    /// Apply prepared events before writing a stereo block into the caller's buffer.
    /// Returns whether an instrument was active. An inactive instrument renders silence.
    pub fn render(
        &mut self,
        output: &mut [f32],
        dispatch: impl FnOnce(&mut DefaultSynth, u8),
    ) -> bool {
        output.fill(0.0);
        let Some(synth) = self.synth.as_mut() else {
            return false;
        };
        dispatch(synth, self.channel);
        synth.render_block(output, (output.len() / 2) as u32);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_synth_renders_only_its_channel_at_the_supplied_offset() {
        let mut synth = prepare_default_synth(
            48_000.0,
            None,
            [SynthProgramAssignment {
                track: "lead",
                channel: 2,
                preset: "default",
            }],
        )
        .unwrap();
        dispatch_synth_event(
            &mut synth,
            &DispatchedEvent {
                frame_offset: 64,
                tick: 0,
                event: SchedEvent::NoteOn {
                    channel: 2,
                    key: 60,
                    velocity: 112,
                    destination: Destination::EMPTY,
                },
            },
            |_| panic!("a tonal note should never request drum modifiers"),
        );
        let mut buffers = StereoSynthBuffers::new(512);
        buffers.render(&mut synth, 512);
        assert!(buffers.channel(1).iter().all(|sample| *sample == 0.0));
        assert!(
            buffers.channel(2)[..128]
                .iter()
                .all(|sample| *sample == 0.0)
        );
        assert!(
            buffers.channel(2)[128..]
                .iter()
                .any(|sample| sample.abs() > 1e-6)
        );
    }
}
