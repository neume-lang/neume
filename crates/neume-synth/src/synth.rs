//! [`DefaultSynth`] - the polyphonic multi-timbral instrument the live
//! runtime hands to the audio thread.
//!
//! Lifecycle on the audio thread:
//!
//! 1. The runtime calls [`note_on`] / [`note_off`] / [`cc`] /
//!    [`pitch_bend`] for every dispatched event in the block,
//!    tagging each with its sub-block frame offset. These calls
//!    enqueue into a preallocated ring; they do not touch voices yet.
//! 2. [`render_block`] drains the ring, applying events at their
//!    frame offsets, and runs every active voice + drum voice +
//!    global FX, mixing into the supplied interleaved stereo buffer.
//!
//! All buffers, voices, and FX state are preallocated at
//! construction; the audio path performs no heap allocation.

use std::sync::Arc;

use crate::drums::{DrumKind, DrumModifiers, DrumVoice, gm_map};
use crate::patch::Patch;
use crate::presets;
use crate::sample::SampleRegistry;
use crate::tuning::TuningTable;
use crate::voice::{Voice, note_to_hz};
use crate::wavetable::WavetableRegistry;

/// Total polyphonic voice budget for tonal voices.
pub const VOICE_COUNT: usize = 24;
/// Voice budget for the drum kit (channel 10).
pub const DRUM_VOICE_COUNT: usize = 12;
/// Pending-event ring depth.
pub const EVENT_QUEUE_LEN: usize = 256;
/// Drum-channel MIDI channel index (channel 10 in 1-based MIDI).
pub const DRUM_CHANNEL: u8 = 9;

/// Invalid built-in synth pitch-bend capability.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PitchBendRangeError {
    /// MIDI channels are limited to `0..=15`.
    InvalidChannel(u8),
    /// The range must be finite, positive, and MIDI representable.
    InvalidRange(f32),
}

impl std::fmt::Display for PitchBendRangeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidChannel(channel) => {
                write!(formatter, "MIDI channel {channel} is outside 0..=15")
            }
            Self::InvalidRange(range) => write!(
                formatter,
                "pitch-bend range {range} must be finite and in 0..=127.99 semitones"
            ),
        }
    }
}

impl std::error::Error for PitchBendRangeError {}

#[derive(Copy, Clone, Debug, PartialEq)]
enum PendingKind {
    NoteOn {
        channel: u8,
        key: u8,
        vel: u8,
    },
    /// Note-on for the drum channel carrying per-trigger modifier
    /// overrides (tune, brightness, decay, etc.) sourced from the
    /// originating track. The runtime emits this variant for drum
    /// voices that have non-identity modifiers; the synth applies
    /// them on top of the recipe.
    NoteOnDrum {
        channel: u8,
        kind: DrumKind,
        vel: u8,
        mods: DrumModifiers,
    },
    NoteOff {
        channel: u8,
        key: u8,
    },
    Cc {
        channel: u8,
        num: u8,
        val: u8,
    },
    PitchBend {
        channel: u8,
        value: i16,
    },
    AllNotesOff {
        channel: u8,
    },
}

#[derive(Copy, Clone, Debug)]
struct PendingEvent {
    frame_offset: u32,
    kind: PendingKind,
}

#[derive(Clone, Debug)]
struct ChannelState {
    preset: Patch,
    volume: f32,
    pan: f32,
    mod_wheel: f32,
    pitch_bend_semi: f32,
    pitch_bend_normalized: f32,
    pitch_bend_range_semitones: f32,
    sustain: bool,
    reverb_send: f32,
}

impl ChannelState {
    fn new(preset: Patch) -> Self {
        let reverb_send = preset.reverb_send;
        let pan = preset.pan;
        Self {
            preset,
            volume: 0.8,
            pan,
            mod_wheel: 0.0,
            pitch_bend_semi: 0.0,
            pitch_bend_normalized: 0.0,
            pitch_bend_range_semitones: 2.0,
            sustain: false,
            reverb_send,
        }
    }
}

/// The default polyphonic multi-timbral built-in synth.
pub struct DefaultSynth {
    sample_rate: f32,
    voices: Vec<Voice>,
    drums: Vec<DrumVoice>,
    channels: [ChannelState; 16],
    channel_tunings: [Option<Arc<TuningTable>>; 16],
    events: Vec<PendingEvent>,
    voice_clock: u64,
    scratch: Vec<f32>,
    reverb: neume_dsp::Reverb,
    limiter: neume_dsp::Limiter,
    peak_l: f32,
    peak_r: f32,
    wavetables: WavetableRegistry,
    samples: SampleRegistry,
    /// When `true`, [`Self::render_block`] omits the synth's internal
    /// reverb and master limiter so the caller can apply their own.
    /// The central-synth path keeps the chain on; per-track
    /// hosts (one DefaultSynth per bus) set it off so the engine's
    /// master / send-bus chain stays singular.
    bypass_master_chain: bool,
}

impl DefaultSynth {
    /// Build a fresh synth at `sample_rate`. Allocates all voices,
    /// FX, and scratch buffers up-front.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let voices = (0..VOICE_COUNT).map(|_| Voice::new(sr)).collect();
        let drums = (0..DRUM_VOICE_COUNT).map(|_| DrumVoice::new(sr)).collect();
        // `default` and `synth` are both shipped presets; unwrap is
        // load-time correct (the engine's own preset registry).
        let default_patch =
            presets::lookup("default").expect("`default` preset is always registered");
        let drum_meta_patch =
            presets::lookup("synth").expect("`synth` preset is always registered");
        let channels: [ChannelState; 16] = std::array::from_fn(|i| {
            if i as u8 == DRUM_CHANNEL {
                // Drum channel preset is metadata only: the audio path
                // routes through `crate::drums`, not the tonal voicing.
                ChannelState::new(drum_meta_patch.clone())
            } else {
                ChannelState::new(default_patch.clone())
            }
        });
        let mut reverb = neume_dsp::Reverb::new(sr);
        reverb.set_params(neume_dsp::ReverbParams {
            predelay_ms: 12.0,
            size: 0.65,
            decay_s: 1.8,
            damping: 0.45,
            width: 1.0,
            mix: 1.0,
        });
        let mut limiter = neume_dsp::Limiter::new(sr);
        limiter.set_params(neume_dsp::LimiterParams {
            ceiling_db: -1.0,
            release_ms: 80.0,
            lookahead_ms: 2.0,
        });
        Self {
            sample_rate: sr,
            voices,
            drums,
            channels,
            channel_tunings: std::array::from_fn(|_| None),
            events: Vec::with_capacity(EVENT_QUEUE_LEN),
            voice_clock: 0,
            scratch: Vec::new(),
            reverb,
            limiter,
            peak_l: 0.0,
            peak_r: 0.0,
            wavetables: WavetableRegistry::default_set(),
            samples: SampleRegistry::default_set(),
            bypass_master_chain: false,
        }
    }

    /// When `true`, [`Self::render_block`] skips the synth's internal
    /// reverb send and master limiter so the caller can apply their
    /// own. Per-track hosts that embed a `DefaultSynth` inside a
    /// larger signal chain set this on; the standalone audio engine
    /// leaves it off.
    pub fn set_bypass_master_chain(&mut self, bypass: bool) {
        self.bypass_master_chain = bypass;
    }

    /// Read the current bypass flag (see [`Self::set_bypass_master_chain`]).
    #[must_use]
    pub fn bypass_master_chain(&self) -> bool {
        self.bypass_master_chain
    }

    /// Borrow the wavetable registry (read-only).
    #[must_use]
    pub fn wavetables(&self) -> &WavetableRegistry {
        &self.wavetables
    }

    /// Borrow the sample registry (read-only).
    #[must_use]
    pub fn samples(&self) -> &SampleRegistry {
        &self.samples
    }

    /// Mutable handle to the wavetable registry. Intended for setup
    /// before any note plays; not real-time-safe to mutate mid-render.
    pub fn wavetables_mut(&mut self) -> &mut WavetableRegistry {
        &mut self.wavetables
    }

    /// Mutable handle to the sample registry. Intended for setup
    /// before any note plays.
    pub fn samples_mut(&mut self) -> &mut SampleRegistry {
        &mut self.samples
    }

    /// Configured sample rate.
    #[must_use]
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Assign a preset to a MIDI channel (0-based). Returns `Err`
    /// with the unknown name when the preset is not in the
    /// registered set; the caller is responsible for surfacing a
    /// user-facing diagnostic.
    ///
    /// # Errors
    ///
    /// Returns the unknown preset name. The available preset names
    /// are exposed by [`presets::names`].
    pub fn set_program(&mut self, channel: u8, preset_name: &str) -> Result<(), String> {
        let idx = channel.min(15) as usize;
        if let Some(p) = presets::lookup(preset_name) {
            self.channels[idx] = ChannelState::new(p);
            Ok(())
        } else {
            // Unknown preset name -> fall back to the `default`
            // preset so the channel keeps producing audible output.
            let default_patch =
                presets::lookup("default").expect("`default` preset is always registered");
            self.channels[idx] = ChannelState::new(default_patch);
            Err(preset_name.to_owned())
        }
    }

    /// Current preset name on channel `channel` (0-based).
    #[must_use]
    pub fn program_name(&self, channel: u8) -> &str {
        let idx = channel.min(15) as usize;
        &self.channels[idx].preset.name
    }

    /// Set the resolved tuning table for a MIDI channel.
    ///
    /// Callers prepare and share the table at setup or tuning-change time.
    /// Note-on processing only reads the stored `Arc`; rendering performs no
    /// table allocation or locking. `None` restores ordinary 12-EDO MIDI
    /// note conversion.
    pub fn set_channel_tuning(&mut self, channel: u8, tuning: Option<Arc<TuningTable>>) {
        self.channel_tunings[channel.min(15) as usize] = tuning;
    }

    /// Borrow the tuning table currently assigned to a MIDI channel.
    #[must_use]
    pub fn channel_tuning(&self, channel: u8) -> Option<&Arc<TuningTable>> {
        self.channel_tunings[channel.min(15) as usize].as_ref()
    }

    /// Write a single patch field on channel `channel` (0-based) to
    /// `value`. The value is clamped to the field's natural range
    /// (see [`crate::patch::PatchField::range`]). Use this for
    /// real-time parameter automation. Cutoff updates already sounding
    /// subtractive voices without re-initialising their envelopes or LFOs.
    pub fn set_patch_field(&mut self, channel: u8, field: crate::patch::PatchField, value: f32) {
        let idx = channel.min(15) as usize;
        self.channels[idx].preset.set_field(field, value);
        match field {
            crate::patch::PatchField::ReverbSend => {
                self.channels[idx].reverb_send = self.channels[idx].preset.reverb_send;
            }
            crate::patch::PatchField::Pan => {
                self.channels[idx].pan = self.channels[idx].preset.pan;
            }
            crate::patch::PatchField::Cutoff => {
                let cutoff = self.channels[idx].preset.params.cutoff_hz;
                for voice in &mut self.voices {
                    if usize::from(voice.channel()) == idx && voice.is_active() {
                        voice.set_live_cutoff(cutoff);
                    }
                }
            }
            _ => {}
        }
    }

    /// Read a single patch field on channel `channel`. Mirror of
    /// [`Self::set_patch_field`].
    #[must_use]
    pub fn patch_field(&self, channel: u8, field: crate::patch::PatchField) -> f32 {
        let idx = channel.min(15) as usize;
        self.channels[idx].preset.field(field)
    }

    /// Queue a note-on for the next `render_block` to apply at
    /// `frame_offset` within the block.
    /// Schedule a drum-channel note-on with explicit per-trigger
    /// modifiers. Routes through [`gm_map`] to pick a [`DrumKind`].
    /// Use this from per-voice hosts that want to tune, brighten, or
    /// re-envelope a drum independent of other tracks sharing the
    /// same MIDI channel.
    pub fn note_on_drum(
        &mut self,
        channel: u8,
        key: u8,
        vel: u8,
        mods: DrumModifiers,
        frame_offset: u32,
    ) {
        self.note_on_drum_kind(channel, gm_map(key), vel, mods, frame_offset);
    }

    /// Queue a drum note using the sound selected by the prepared kit.
    pub fn note_on_drum_kind(
        &mut self,
        channel: u8,
        kind: DrumKind,
        vel: u8,
        mods: DrumModifiers,
        frame_offset: u32,
    ) {
        self.push_event(PendingEvent {
            frame_offset,
            kind: PendingKind::NoteOnDrum {
                channel,
                kind,
                vel,
                mods,
            },
        });
    }

    /// Schedule a note-on (one frame's worth) for `channel`, `key`,
    /// `vel`. `frame_offset` places the event inside the next call
    /// to [`Self::render_block`].
    pub fn note_on(&mut self, channel: u8, key: u8, vel: u8, frame_offset: u32) {
        if vel == 0 {
            self.note_off(channel, key, frame_offset);
            return;
        }
        self.push_event(PendingEvent {
            frame_offset,
            kind: PendingKind::NoteOn { channel, key, vel },
        });
    }

    /// Queue a note-off for the next block.
    pub fn note_off(&mut self, channel: u8, key: u8, frame_offset: u32) {
        self.push_event(PendingEvent {
            frame_offset,
            kind: PendingKind::NoteOff { channel, key },
        });
    }

    /// Queue a CC.
    pub fn cc(&mut self, channel: u8, num: u8, val: u8, frame_offset: u32) {
        self.push_event(PendingEvent {
            frame_offset,
            kind: PendingKind::Cc { channel, num, val },
        });
    }

    /// Queue a 14-bit pitch-bend value (-8192..=8191).
    pub fn pitch_bend(&mut self, channel: u8, value: i16, frame_offset: u32) {
        self.push_event(PendingEvent {
            frame_offset,
            kind: PendingKind::PitchBend { channel, value },
        });
    }

    /// Configure one channel's symmetric pitch-bend range in semitones.
    ///
    /// Existing bend state is recalculated immediately, so changing the range
    /// cannot leave held voices using stale pitch displacement.
    ///
    /// # Errors
    ///
    /// Returns [`PitchBendRangeError`] when the channel is outside `0..=15`
    /// or the range is not finite and in `0..=127.99`.
    pub fn set_pitch_bend_range(
        &mut self,
        channel: u8,
        semitones: f32,
    ) -> Result<(), PitchBendRangeError> {
        if channel > 15 {
            return Err(PitchBendRangeError::InvalidChannel(channel));
        }
        if !semitones.is_finite() || semitones <= 0.0 || semitones > 127.99 {
            return Err(PitchBendRangeError::InvalidRange(semitones));
        }
        let state = &mut self.channels[usize::from(channel)];
        state.pitch_bend_range_semitones = semitones;
        state.pitch_bend_semi = state.pitch_bend_normalized * semitones;
        Ok(())
    }

    /// Read one channel's configured symmetric bend range.
    #[must_use]
    pub fn pitch_bend_range(&self, channel: u8) -> Option<f32> {
        self.channels
            .get(usize::from(channel))
            .map(|state| state.pitch_bend_range_semitones)
    }

    /// Force-release every voice on every channel.
    pub fn all_notes_off(&mut self) {
        for ch in 0..16u8 {
            self.push_event(PendingEvent {
                frame_offset: 0,
                kind: PendingKind::AllNotesOff { channel: ch },
            });
        }
    }

    fn push_event(&mut self, ev: PendingEvent) {
        if self.events.len() == EVENT_QUEUE_LEN {
            // Drop oldest; queue is intentionally bounded and audio-rate
            // is irrecoverable if we block.
            self.events.remove(0);
        }
        self.events.push(ev);
    }

    /// Render one audio block of `frames` interleaved stereo frames
    /// into `out`. `out` must hold at least `2 * frames` samples; it
    /// is mix-overwritten (the caller provides a fresh zeroed buffer
    /// each block).
    pub fn render_block(&mut self, out: &mut [f32], frames: u32) {
        let frames = frames as usize;
        let stereo_len = frames * 2;
        debug_assert!(out.len() >= stereo_len);
        for s in out.iter_mut().take(stereo_len) {
            *s = 0.0;
        }
        // Scratch holds [voice_buf | send_buf], each `stereo_len`.
        let needed = stereo_len * 2;
        if self.scratch.len() < needed {
            self.scratch.resize(needed, 0.0);
        }
        let (voice_buf, send_buf) = self.scratch[..needed].split_at_mut(stereo_len);
        for s in voice_buf.iter_mut() {
            *s = 0.0;
        }
        for s in send_buf.iter_mut() {
            *s = 0.0;
        }

        // Sort events by frame_offset (insertion sort; bounded N).
        let count = self.events.len();
        for i in 1..count {
            let mut j = i;
            while j > 0 && self.events[j - 1].frame_offset > self.events[j].frame_offset {
                self.events.swap(j - 1, j);
                j -= 1;
            }
        }

        // Segment-splitting render loop: walk the block in segments
        // delimited by each distinct event frame offset. Render every
        // active voice/drum for a segment, then apply the events at the
        // segment boundary, so note-ons/offs land on their own sample
        // rather than being quantized to the block start.
        let mut cursor = 0usize;
        let mut ev_idx = 0usize;
        while ev_idx < count {
            let boundary = (self.events[ev_idx].frame_offset as usize).min(frames);
            if boundary > cursor {
                Self::render_segment_master(
                    &mut self.voices,
                    &mut self.drums,
                    &self.channels,
                    voice_buf,
                    out,
                    send_buf,
                    cursor,
                    boundary,
                );
                cursor = boundary;
            }
            while ev_idx < count
                && (self.events[ev_idx].frame_offset as usize).min(frames) == boundary
            {
                apply_event(
                    EventTargets {
                        voices: &mut self.voices,
                        drums: &mut self.drums,
                        channels: &mut self.channels,
                        channel_tunings: &self.channel_tunings,
                        clock: &mut self.voice_clock,
                        wavetables: &self.wavetables,
                        samples: &self.samples,
                    },
                    self.events[ev_idx],
                );
                ev_idx += 1;
            }
        }
        if cursor < frames {
            Self::render_segment_master(
                &mut self.voices,
                &mut self.drums,
                &self.channels,
                voice_buf,
                out,
                send_buf,
                cursor,
                frames,
            );
        }
        self.events.clear();

        if !self.bypass_master_chain {
            // Reverb the send bus and mix back to the master.
            let mut i = 0;
            while i + 1 < stereo_len {
                let mut l = send_buf[i];
                let mut r = send_buf[i + 1];
                self.reverb.process_frame(&mut l, &mut r);
                out[i] += l;
                out[i + 1] += r;
                i += 2;
            }
            // Master limiter.
            self.limiter.process_buffer(&mut out[..stereo_len]);
        }

        // Peak meters.
        let mut pl = 0.0_f32;
        let mut pr = 0.0_f32;
        let mut i = 0;
        while i + 1 < stereo_len {
            pl = pl.max(out[i].abs());
            pr = pr.max(out[i + 1].abs());
            i += 2;
        }
        self.peak_l = pl;
        self.peak_r = pr;
    }

    /// Render one audio block as a *bank of per-MIDI-channel stereo
    /// buffers*. `channel_outs` must be a 16-element slice of mutable
    /// stereo-interleaved buffers, each at least `2 * frames` samples
    /// long; on entry every buffer is zeroed by this method.
    ///
    /// Unlike [`render_block`], this entry point does **not** apply
    /// the internal global reverb send or master limiter. The
    /// expectation is that the caller mixes the per-channel buffers
    /// through a per-track effect chain, fader, pan, and send-routing
    /// pipeline of its own (the live runtime's job).
    ///
    /// The drum kit channel ([`DRUM_CHANNEL`]) renders into
    /// `channel_outs[DRUM_CHANNEL]`, preserving its per-drum-voice
    /// pan applied at trigger time. Per-channel CC#7 (volume) is
    /// still honored inside the voice; per-channel CC#10 (pan) is
    /// likewise applied per voice (the live runtime stacks its own
    /// `Track.pan` on top, exactly as Ableton's channel strip stacks
    /// on top of any built-in instrument panning).
    pub fn render_block_per_channel(&mut self, channel_outs: &mut [&mut [f32]], frames: u32) {
        let frames = frames as usize;
        let stereo_len = frames * 2;
        debug_assert!(channel_outs.len() >= 16);
        for buf in channel_outs.iter_mut() {
            debug_assert!(buf.len() >= stereo_len);
            for s in buf.iter_mut().take(stereo_len) {
                *s = 0.0;
            }
        }
        // Scratch holds a single voice's stereo output.
        if self.scratch.len() < stereo_len {
            self.scratch.resize(stereo_len, 0.0);
        }
        let voice_buf = &mut self.scratch[..stereo_len];

        // Sort events by frame_offset (insertion sort; bounded N).
        let count = self.events.len();
        for i in 1..count {
            let mut j = i;
            while j > 0 && self.events[j - 1].frame_offset > self.events[j].frame_offset {
                self.events.swap(j - 1, j);
                j -= 1;
            }
        }

        // Segment-splitting render loop: identical structure to
        // `render_block`, routing each segment's per-voice output into
        // that voice's channel bin so events land on their own sample.
        let mut cursor = 0usize;
        let mut ev_idx = 0usize;
        while ev_idx < count {
            let boundary = (self.events[ev_idx].frame_offset as usize).min(frames);
            if boundary > cursor {
                Self::render_segment_per_channel(
                    &mut self.voices,
                    &mut self.drums,
                    &self.channels,
                    voice_buf,
                    channel_outs,
                    cursor,
                    boundary,
                );
                cursor = boundary;
            }
            while ev_idx < count
                && (self.events[ev_idx].frame_offset as usize).min(frames) == boundary
            {
                apply_event(
                    EventTargets {
                        voices: &mut self.voices,
                        drums: &mut self.drums,
                        channels: &mut self.channels,
                        channel_tunings: &self.channel_tunings,
                        clock: &mut self.voice_clock,
                        wavetables: &self.wavetables,
                        samples: &self.samples,
                    },
                    self.events[ev_idx],
                );
                ev_idx += 1;
            }
        }
        if cursor < frames {
            Self::render_segment_per_channel(
                &mut self.voices,
                &mut self.drums,
                &self.channels,
                voice_buf,
                channel_outs,
                cursor,
                frames,
            );
        }
        self.events.clear();

        // Peak meters across all channel bins.
        let mut pl = 0.0_f32;
        let mut pr = 0.0_f32;
        for buf in channel_outs.iter() {
            let mut i = 0;
            while i + 1 < stereo_len {
                pl = pl.max(buf[i].abs());
                pr = pr.max(buf[i + 1].abs());
                i += 2;
            }
        }
        self.peak_l = pl;
        self.peak_r = pr;
    }

    /// Number of voices currently active (tonal + drum).
    #[must_use]
    pub fn voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.is_active()).count()
            + self.drums.iter().filter(|d| d.is_active()).count()
    }

    /// Most-recent peak level on the left output `[0.0, ∞)`.
    #[must_use]
    pub fn peak_left(&self) -> f32 {
        self.peak_l
    }

    /// Most-recent peak level on the right output.
    #[must_use]
    pub fn peak_right(&self) -> f32 {
        self.peak_r
    }

    /// Render one segment `[start, end)` of the block for every active
    /// tonal and drum voice, mixing into the master `out` and the
    /// reverb `send_buf` at the matching sub-slice. `voice_buf` is the
    /// per-voice scratch (its first `2 * (end - start)` samples are
    /// used). No allocation occurs: every buffer is caller-owned.
    #[allow(clippy::too_many_arguments)]
    fn render_segment_master(
        voices: &mut [Voice],
        drums: &mut [DrumVoice],
        channels: &[ChannelState; 16],
        voice_buf: &mut [f32],
        out: &mut [f32],
        send_buf: &mut [f32],
        start: usize,
        end: usize,
    ) {
        let seg_frames = end - start;
        let seg_len = seg_frames * 2;
        let scratch = &mut voice_buf[..seg_len];
        let out_seg = &mut out[start * 2..end * 2];
        let send_seg = &mut send_buf[start * 2..end * 2];

        for v in voices.iter_mut() {
            if !v.is_active() {
                continue;
            }
            let ch_idx = v.channel as usize & 0x0F;
            let ch = &channels[ch_idx];
            let send = ch.reverb_send * v.reverb_send();
            for s in scratch.iter_mut() {
                *s = 0.0;
            }
            v.process_block(
                scratch,
                seg_frames,
                ch.pitch_bend_semi,
                ch.mod_wheel,
                ch.volume,
                ch.pan,
            );
            mix_into(out_seg, scratch, 1.0);
            if send > 0.0 {
                mix_into(send_seg, scratch, send);
            }
        }

        let drum_vol = channels[DRUM_CHANNEL as usize].volume;
        let drum_send = channels[DRUM_CHANNEL as usize].reverb_send;
        for d in drums.iter_mut() {
            if !d.is_active() {
                continue;
            }
            for s in scratch.iter_mut() {
                *s = 0.0;
            }
            d.process_block(scratch, seg_frames, drum_vol);
            mix_into(out_seg, scratch, 1.0);
            if drum_send > 0.0 {
                mix_into(send_seg, scratch, drum_send);
            }
        }
    }

    /// Render one segment `[start, end)` of the block for every active
    /// tonal and drum voice, routing each voice into its own MIDI
    /// channel bin in `channel_outs`. `voice_buf` is the per-voice
    /// scratch; no allocation occurs.
    fn render_segment_per_channel(
        voices: &mut [Voice],
        drums: &mut [DrumVoice],
        channels: &[ChannelState; 16],
        voice_buf: &mut [f32],
        channel_outs: &mut [&mut [f32]],
        start: usize,
        end: usize,
    ) {
        let seg_frames = end - start;
        let seg_len = seg_frames * 2;
        let scratch = &mut voice_buf[..seg_len];

        for v in voices.iter_mut() {
            if !v.is_active() {
                continue;
            }
            let ch_idx = v.channel as usize & 0x0F;
            let ch = &channels[ch_idx];
            for s in scratch.iter_mut() {
                *s = 0.0;
            }
            v.process_block(
                scratch,
                seg_frames,
                ch.pitch_bend_semi,
                ch.mod_wheel,
                ch.volume,
                ch.pan,
            );
            let dst = &mut channel_outs[ch_idx][start * 2..end * 2];
            for (d, s) in dst.iter_mut().zip(scratch.iter()) {
                *d += *s;
            }
        }

        let drum_idx = DRUM_CHANNEL as usize;
        let drum_vol = channels[drum_idx].volume;
        for d in drums.iter_mut() {
            if !d.is_active() {
                continue;
            }
            for s in scratch.iter_mut() {
                *s = 0.0;
            }
            d.process_block(scratch, seg_frames, drum_vol);
            let dst = &mut channel_outs[drum_idx][start * 2..end * 2];
            for (out_s, in_s) in dst.iter_mut().zip(scratch.iter()) {
                *out_s += *in_s;
            }
        }
    }
}

struct EventTargets<'a> {
    voices: &'a mut [Voice],
    drums: &'a mut [DrumVoice],
    channels: &'a mut [ChannelState; 16],
    channel_tunings: &'a [Option<Arc<TuningTable>>; 16],
    clock: &'a mut u64,
    wavetables: &'a WavetableRegistry,
    samples: &'a SampleRegistry,
}

fn apply_event(targets: EventTargets<'_>, ev: PendingEvent) {
    let EventTargets {
        voices,
        drums,
        channels,
        channel_tunings,
        clock,
        wavetables,
        samples,
    } = targets;
    *clock += 1;
    let age = *clock;
    match ev.kind {
        PendingKind::NoteOn { channel, key, vel } => {
            if channel == DRUM_CHANNEL {
                let kind = gm_map(key);
                let idx = pick_drum_voice(drums);
                drums[idx].trigger(
                    kind,
                    vel,
                    channels[channel as usize & 0x0F].pan,
                    age,
                    DrumModifiers::IDENTITY,
                );
            } else {
                let idx = pick_voice(voices);
                let channel_index = channel as usize & 0x0F;
                let ch = &channels[channel_index];
                let frequency_hz = channel_tunings[channel_index]
                    .as_deref()
                    .map_or_else(|| note_to_hz(key), |tuning| tuning.key_to_hz(key));
                voices[idx].note_on_at_frequency(
                    channel,
                    key,
                    vel,
                    frequency_hz,
                    &ch.preset,
                    age,
                    wavetables,
                    samples,
                );
            }
        }
        PendingKind::NoteOnDrum {
            channel,
            kind,
            vel,
            mods,
        } => {
            let idx = pick_drum_voice(drums);
            drums[idx].trigger(kind, vel, channels[channel as usize & 0x0F].pan, age, mods);
        }
        PendingKind::NoteOff { channel, key } => {
            if channel == DRUM_CHANNEL {
                // Drums are one-shot; ignore note-off.
                return;
            }
            let sustain = channels[channel as usize & 0x0F].sustain;
            for v in &mut *voices {
                if v.is_active() && v.channel == channel && v.note == key && v.is_held() {
                    if sustain {
                        // Pedal down: hold the note and defer its
                        // release until CC64 lifts.
                        v.sustained = true;
                    } else {
                        v.note_off();
                    }
                }
            }
        }
        PendingKind::Cc { channel, num, val } => {
            let ch = &mut channels[channel as usize & 0x0F];
            match num {
                1 => ch.mod_wheel = f32::from(val) / 127.0,
                7 => ch.volume = (f32::from(val) / 127.0).clamp(0.0, 1.5),
                10 => ch.pan = (f32::from(val) - 64.0) / 64.0,
                64 => {
                    let down = val >= 64;
                    ch.sustain = down;
                    if !down {
                        // Pedal up: release every voice on this channel
                        // that was held only by the pedal.
                        for v in &mut *voices {
                            if v.is_active() && v.channel == channel && v.sustained {
                                v.sustained = false;
                                v.note_off();
                            }
                        }
                    }
                }
                91 => ch.reverb_send = f32::from(val) / 127.0,
                120 | 123 => {
                    // Force-release overrides the pedal: clear the hold
                    // and release unconditionally.
                    for v in &mut *voices {
                        if v.is_active() && v.channel == channel {
                            v.sustained = false;
                            v.note_off();
                        }
                    }
                }
                _ => {}
            }
        }
        PendingKind::PitchBend { channel, value } => {
            let ch = &mut channels[channel as usize & 0x0F];
            let n = f32::from(value) / 8_192.0;
            ch.pitch_bend_normalized = n;
            ch.pitch_bend_semi = n * ch.pitch_bend_range_semitones;
        }
        PendingKind::AllNotesOff { channel } => {
            for v in &mut *voices {
                if v.is_active() && v.channel == channel {
                    v.sustained = false;
                    v.note_off();
                }
            }
        }
    }
}

fn pick_voice(voices: &mut [Voice]) -> usize {
    // First idle voice, else oldest released, else oldest held.
    let mut idle = None;
    let mut oldest_released = None;
    let mut oldest_released_age = u64::MAX;
    let mut oldest_held = 0_usize;
    let mut oldest_held_age = u64::MAX;
    for (i, v) in voices.iter().enumerate() {
        if !v.is_active() {
            idle = Some(i);
            break;
        }
        if !v.is_held() && v.age < oldest_released_age {
            oldest_released_age = v.age;
            oldest_released = Some(i);
        }
        if v.age < oldest_held_age {
            oldest_held_age = v.age;
            oldest_held = i;
        }
    }
    idle.or(oldest_released).unwrap_or(oldest_held)
}

fn pick_drum_voice(drums: &mut [DrumVoice]) -> usize {
    let mut idle = None;
    let mut oldest = 0_usize;
    let mut oldest_age = u64::MAX;
    for (i, d) in drums.iter().enumerate() {
        if !d.is_active() {
            idle = Some(i);
            break;
        }
        if d.age < oldest_age {
            oldest_age = d.age;
            oldest = i;
        }
    }
    idle.unwrap_or(oldest)
}

#[inline]
fn mix_into(dst: &mut [f32], src: &[f32], gain: f32) {
    let n = dst.len().min(src.len());
    for i in 0..n {
        dst[i] += src[i] * gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_render_is_silent() {
        let mut synth = DefaultSynth::new(48_000.0);
        let mut buf = vec![0.0_f32; 512];
        synth.render_block(&mut buf, 256);
        assert!(buf.iter().all(|s| s.abs() < 1e-3));
    }

    #[test]
    fn note_on_produces_audio() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth
            .set_program(0, "default")
            .expect("default preset must be registered");
        synth.note_on(0, 60, 100, 0);
        let mut buf = vec![0.0_f32; 4 * 1024];
        synth.render_block(&mut buf, 2 * 1024);
        let energy: f32 = buf.iter().map(|s| s * s).sum();
        assert!(energy > 0.0, "synth produced no audio after note-on");
    }

    #[test]
    fn channel_tuning_reaches_the_voice_trigger_without_silencing_it() {
        let mut synth = DefaultSynth::new(48_000.0);
        let mut patch = Patch::default();
        patch.params.osc1_wave = crate::Waveform::Sine;
        patch.params.osc1_level = 1.0;
        patch.params.osc2_level = 0.0;
        patch.params.sub_level = 0.0;
        patch.params.noise_level = 0.0;
        patch.params.cutoff_hz = 18_000.0;
        patch.params.resonance = 0.0;
        patch.params.filt_env_amount = 0.0;
        patch.params.key_track = 0.0;
        patch.params.amp_env.attack = 0.001;
        patch.params.amp_env.decay = 0.0;
        patch.params.amp_env.sustain = 1.0;
        patch.params.lfo_to_pitch = 0.0;
        patch.params.voice_drift = 0.0;
        synth.channels[3].preset = patch;
        synth.set_bypass_master_chain(true);
        let tuning = Arc::new(TuningTable::edo(24));
        let expected_hz = tuning.key_to_hz(70);
        synth.set_channel_tuning(3, Some(tuning));
        synth.note_on(3, 70, 100, 0);

        let mut warmup = vec![0.0_f32; 2 * 1024];
        synth.render_block(&mut warmup, 1024);
        let mut buf = vec![0.0_f32; 2 * 9_600];
        synth.render_block(&mut buf, 9_600);

        let voice = synth
            .voices
            .iter()
            .find(|voice| voice.channel() == 3 && voice.note() == 70)
            .expect("tuned note should claim a voice");
        assert!((voice.frequency_hz() - expected_hz).abs() < 0.000_1);
        assert!((voice.frequency_hz() - note_to_hz(70)).abs() > 1.0);
        assert!(buf.iter().any(|sample| sample.abs() > 1e-4));

        let left: Vec<_> = buf.chunks_exact(2).map(|frame| frame[0]).collect();
        let crossings = left
            .windows(2)
            .filter(|pair| (pair[0] <= 0.0 && pair[1] > 0.0) || (pair[0] >= 0.0 && pair[1] < 0.0))
            .count();
        let estimated_hz = crossings as f32 / 2.0 * 48_000.0 / left.len() as f32;
        assert!(
            (estimated_hz - expected_hz).abs() < 3.0,
            "expected tuned render near {expected_hz} Hz, got {estimated_hz}"
        );
    }

    #[test]
    fn clearing_channel_tuning_restores_midi_frequency() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.set_channel_tuning(0, Some(Arc::new(TuningTable::edo(24))));
        synth.set_channel_tuning(0, None);
        synth.note_on(0, 70, 100, 0);
        let mut buf = vec![0.0_f32; 64];
        synth.render_block(&mut buf, 32);

        let voice = synth
            .voices
            .iter()
            .find(|voice| voice.channel() == 0 && voice.note() == 70)
            .expect("note should claim a voice");
        assert!((voice.frequency_hz() - note_to_hz(70)).abs() < f32::EPSILON);
    }

    #[test]
    fn sub_block_late_note_on_is_silent_before_offset() {
        // A note scheduled at a mid-block frame offset must not sound
        // before that offset: the segment-splitting render loop leaves
        // the pre-offset samples untouched (exactly zero) and only the
        // post-offset segment renders the freshly triggered voice.
        let frames = 512u32;
        let half = (frames / 2) as usize;
        let mut synth = DefaultSynth::new(48_000.0);
        synth.set_program(0, "default").unwrap();
        synth.note_on(0, 60, 100, frames / 2);
        let mut buf = vec![0.0_f32; (frames * 2) as usize];
        synth.render_block(&mut buf, frames);

        let first_half = &buf[..half * 2];
        assert!(
            first_half.iter().all(|s| *s == 0.0),
            "note sounded before its frame offset"
        );
        let second_energy: f32 = buf[half * 2..].iter().map(|s| s * s).sum();
        assert!(
            second_energy > 0.0,
            "note did not sound after its frame offset"
        );
    }

    #[test]
    fn sub_block_note_ons_land_at_their_frame_offsets() {
        // Two identical note-ons at different offsets must produce their
        // first non-zero sample at exactly that offset (interleaved), so
        // onsets are sample-accurate rather than quantized to frame 0.
        let frames = 512u32;

        let mut early = DefaultSynth::new(48_000.0);
        early.set_program(0, "default").unwrap();
        early.note_on(0, 60, 100, 0);
        let mut buf_early = vec![0.0_f32; (frames * 2) as usize];
        early.render_block(&mut buf_early, frames);

        let off = frames * 3 / 4;
        let mut late = DefaultSynth::new(48_000.0);
        late.set_program(0, "default").unwrap();
        late.note_on(0, 60, 100, off);
        let mut buf_late = vec![0.0_f32; (frames * 2) as usize];
        late.render_block(&mut buf_late, frames);

        // The two renders are identical voices; the only difference is
        // the trigger offset. The late render's first non-zero sample
        // must therefore be shifted by exactly `off` interleaved frames
        // (2 samples per frame) relative to the early one.
        let first_early = buf_early.iter().position(|s| *s != 0.0).unwrap();
        let first_late = buf_late.iter().position(|s| *s != 0.0).unwrap();
        assert_eq!(
            first_late,
            first_early + off as usize * 2,
            "late onset should be shifted by exactly its frame offset"
        );
    }

    #[test]
    fn sub_block_note_off_lands_at_its_frame_offset() {
        // A note-on at frame 0 with a note-off at frames/2 must sustain
        // through the first half, carrying far more energy there than if
        // the note-off had been applied at the block start (which would
        // release the voice immediately). This distinguishes segment
        // splitting from block-boundary event application.
        let frames = 512u32;
        let half = (frames / 2) as usize;

        let mut released_early = DefaultSynth::new(48_000.0);
        released_early.set_program(0, "default").unwrap();
        released_early.note_on(0, 60, 100, 0);
        released_early.note_off(0, 60, 0);
        let mut buf_early = vec![0.0_f32; (frames * 2) as usize];
        released_early.render_block(&mut buf_early, frames);
        let early_first_half: f32 = buf_early[..half * 2].iter().map(|s| s * s).sum();

        let mut released_mid = DefaultSynth::new(48_000.0);
        released_mid.set_program(0, "default").unwrap();
        released_mid.note_on(0, 60, 100, 0);
        released_mid.note_off(0, 60, frames / 2);
        let mut buf_mid = vec![0.0_f32; (frames * 2) as usize];
        released_mid.render_block(&mut buf_mid, frames);
        let mid_first_half: f32 = buf_mid[..half * 2].iter().map(|s| s * s).sum();

        assert!(
            mid_first_half > early_first_half * 2.0,
            "note-off at frames/2 should leave far more first-half energy \
             ({mid_first_half}) than note-off at frame 0 ({early_first_half})"
        );
    }

    #[test]
    fn drum_channel_routes_to_kit() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.note_on(DRUM_CHANNEL, 36, 110, 0); // kick
        let mut buf = vec![0.0_f32; 4 * 1024];
        synth.render_block(&mut buf, 2 * 1024);
        let energy: f32 = buf.iter().map(|s| s * s).sum();
        assert!(energy > 0.0, "kick produced no audio");
    }

    #[test]
    fn voice_count_tracks_active_voices() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.note_on(0, 60, 100, 0);
        synth.note_on(0, 64, 100, 0);
        synth.note_on(0, 67, 100, 0);
        let mut buf = vec![0.0_f32; 1024];
        synth.render_block(&mut buf, 256);
        assert_eq!(synth.voice_count(), 3);
    }

    #[test]
    fn pitch_bend_persists_on_channel() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.set_pitch_bend_range(0, 12.0).unwrap();
        synth.pitch_bend(0, 4_096, 0);
        let mut buf = vec![0.0_f32; 512];
        synth.render_block(&mut buf, 128);
        assert_eq!(synth.pitch_bend_range(0), Some(12.0));
        assert!((synth.channels[0].pitch_bend_semi - 6.0).abs() < f32::EPSILON);
    }

    #[test]
    fn pitch_bend_range_rejects_invalid_capabilities() {
        let mut synth = DefaultSynth::new(48_000.0);
        assert!(matches!(
            synth.set_pitch_bend_range(16, 2.0),
            Err(PitchBendRangeError::InvalidChannel(16))
        ));
        assert!(matches!(
            synth.set_pitch_bend_range(0, f32::NAN),
            Err(PitchBendRangeError::InvalidRange(_))
        ));
    }

    #[test]
    fn all_notes_off_releases_voices() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.note_on(0, 60, 100, 0);
        synth.note_on(0, 64, 100, 0);
        synth.all_notes_off();
        let mut buf = vec![0.0_f32; 4 * 1024];
        for _ in 0..32 {
            synth.render_block(&mut buf, 2 * 1024);
        }
        assert_eq!(synth.voice_count(), 0);
    }

    #[test]
    fn polyphony_fills_voice_budget() {
        let mut synth = DefaultSynth::new(48_000.0);
        for i in 0..VOICE_COUNT as u8 {
            synth.note_on(0, 36 + i, 100, 0);
        }
        let mut buf = vec![0.0_f32; 1024];
        synth.render_block(&mut buf, 256);
        assert_eq!(synth.voice_count(), VOICE_COUNT);
    }

    #[test]
    fn voice_stealing_replaces_oldest_released() {
        let mut synth = DefaultSynth::new(48_000.0);
        // Fill the voice budget.
        for i in 0..VOICE_COUNT as u8 {
            synth.note_on(0, 36 + i, 100, 0);
        }
        let mut buf = vec![0.0_f32; 1024];
        synth.render_block(&mut buf, 256);
        // Release the first one (key 36).
        synth.note_off(0, 36, 0);
        synth.render_block(&mut buf, 256);
        // Trigger one more (key 90); it should land in a slot, and the
        // released-key-36 slot is the prime candidate.
        synth.note_on(0, 90, 100, 0);
        synth.render_block(&mut buf, 256);
        // The 25th note must be active on some voice.
        let found = synth.voices.iter().any(|v| v.is_active() && v.note == 90);
        assert!(found, "stolen voice slot should now play note 90");
        // And no voice still holds released key 36 in a held state.
        let still_held_36 = synth
            .voices
            .iter()
            .any(|v| v.is_active() && v.note == 36 && v.is_held());
        assert!(!still_held_36);
    }

    #[test]
    fn note_off_releases_matching_voice() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.note_on(0, 60, 100, 0);
        let mut buf = vec![0.0_f32; 1024];
        synth.render_block(&mut buf, 256);
        assert_eq!(synth.voice_count(), 1);
        synth.note_off(0, 60, 0);
        // Drain release tail.
        let mut buf = vec![0.0_f32; 4 * 1024];
        for _ in 0..64 {
            synth.render_block(&mut buf, 2 * 1024);
        }
        assert_eq!(synth.voice_count(), 0);
    }

    #[test]
    fn cc64_sustain_holds_note_until_pedal_up() {
        let mut synth = DefaultSynth::new(48_000.0);
        // Pedal down, play a note, then release the key while held.
        synth.cc(0, 64, 127, 0);
        synth.note_on(0, 60, 100, 0);
        let mut buf = vec![0.0_f32; 4 * 1024];
        synth.render_block(&mut buf, 256);
        assert_eq!(synth.voice_count(), 1);
        synth.note_off(0, 60, 0);
        // Drain many blocks: with the pedal down the note must keep
        // ringing (its gate stays held).
        for _ in 0..64 {
            synth.render_block(&mut buf, 2 * 1024);
        }
        assert_eq!(
            synth.voice_count(),
            1,
            "sustained note released despite pedal down"
        );
        assert!(
            synth
                .voices
                .iter()
                .any(|v| v.is_active() && v.note == 60 && v.is_held()),
            "sustained voice should still be gate-held"
        );
        // Lift the pedal: the note now releases and decays to silence.
        synth.cc(0, 64, 0, 0);
        for _ in 0..64 {
            synth.render_block(&mut buf, 2 * 1024);
        }
        assert_eq!(synth.voice_count(), 0, "pedal-up did not release the note");
    }

    #[test]
    fn cc120_force_release_overrides_sustain() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.cc(0, 64, 127, 0); // pedal down
        synth.note_on(0, 60, 100, 0);
        let mut buf = vec![0.0_f32; 4 * 1024];
        synth.render_block(&mut buf, 256);
        synth.note_off(0, 60, 0); // deferred by the pedal
        synth.render_block(&mut buf, 256);
        assert_eq!(synth.voice_count(), 1);
        // CC120 (all sound off) force-releases even with the pedal down.
        synth.cc(0, 120, 0, 0);
        for _ in 0..64 {
            synth.render_block(&mut buf, 2 * 1024);
        }
        assert_eq!(
            synth.voice_count(),
            0,
            "force-release did not override sustain"
        );
    }

    #[test]
    fn all_notes_off_across_channels() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.note_on(0, 60, 100, 0);
        synth.note_on(1, 62, 100, 0);
        synth.note_on(2, 64, 100, 0);
        let mut buf = vec![0.0_f32; 4 * 1024];
        synth.render_block(&mut buf, 256);
        assert!(synth.voice_count() >= 3);
        synth.all_notes_off();
        for _ in 0..64 {
            synth.render_block(&mut buf, 2 * 1024);
        }
        assert_eq!(synth.voice_count(), 0);
    }

    #[test]
    fn cc7_volume_scales_output() {
        let frames: u32 = 2_048;
        let buf_len = (frames as usize) * 2;
        // Baseline at CC#7 = 100 (default volume is 0.8 initially, set
        // it to a known value first).
        let mut synth = DefaultSynth::new(48_000.0);
        synth.cc(0, 7, 100, 0);
        synth.note_on(0, 60, 127, 0);
        let mut buf = vec![0.0_f32; buf_len];
        synth.render_block(&mut buf, frames);
        let peak1 = buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));

        let mut synth = DefaultSynth::new(48_000.0);
        synth.cc(0, 7, 50, 0);
        synth.note_on(0, 60, 127, 0);
        let mut buf = vec![0.0_f32; buf_len];
        synth.render_block(&mut buf, frames);
        let peak2 = buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));

        assert!(peak1 > 0.0 && peak2 > 0.0);
        assert!(
            peak2 < peak1,
            "lower CC#7 should yield smaller peak: peak1={peak1} peak2={peak2}"
        );
    }

    #[test]
    fn cc10_pan_routes_left() {
        // CC#10 on the drum channel affects drum-voice pan at trigger.
        let mut synth = DefaultSynth::new(48_000.0);
        synth.cc(DRUM_CHANNEL, 10, 0, 0); // hard left on drum channel
        synth.note_on(DRUM_CHANNEL, 36, 120, 0);
        let frames: u32 = 2_048;
        let mut buf = vec![0.0_f32; (frames as usize) * 2];
        synth.render_block(&mut buf, frames);
        let mut pl = 0.0_f32;
        let mut pr = 0.0_f32;
        let mut i = 0;
        while i + 1 < buf.len() {
            pl = pl.max(buf[i].abs());
            pr = pr.max(buf[i + 1].abs());
            i += 2;
        }
        assert!(pl > pr, "hard-left pan: left peak {pl} > right peak {pr}");
        // Confirm the channel state actually tracked the CC.
        assert!(synth.channels[DRUM_CHANNEL as usize].pan < -0.9);
    }

    #[test]
    fn cc91_reverb_send_changes_channel_state() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.cc(0, 91, 0, 0);
        let mut buf = vec![0.0_f32; 512];
        synth.render_block(&mut buf, 128);
        let low = synth.channels[0].reverb_send;
        synth.cc(0, 91, 127, 0);
        synth.render_block(&mut buf, 128);
        let high = synth.channels[0].reverb_send;
        assert!(
            low < high,
            "CC#91 should update reverb_send: {low} -> {high}"
        );
        assert!((low - 0.0).abs() < 1e-6);
        assert!((high - 1.0).abs() < 1e-6);
    }

    #[test]
    fn set_program_updates_preset() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth
            .set_program(0, "piano")
            .expect("piano preset must be registered");
        assert_eq!(synth.program_name(0), "piano");
        synth
            .set_program(0, "bass")
            .expect("bass preset must be registered");
        assert_eq!(synth.program_name(0), "bass");
        // Unknown name -> default.
        assert_eq!(
            synth.set_program(0, "nonexistent"),
            Err("nonexistent".to_owned())
        );
        assert_eq!(synth.program_name(0), "default");
    }

    #[test]
    fn render_block_per_channel_routes_voices() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.note_on(5, 60, 120, 0);
        synth.note_on(DRUM_CHANNEL, 36, 120, 0);
        let frames: u32 = 1_024;
        let stereo = (frames as usize) * 2;
        let mut bins: Vec<Vec<f32>> = (0..16).map(|_| vec![0.0_f32; stereo]).collect();
        {
            let mut refs: Vec<&mut [f32]> =
                bins.iter_mut().map(std::vec::Vec::as_mut_slice).collect();
            synth.render_block_per_channel(&mut refs, frames);
        }
        let energy = |b: &[f32]| -> f32 { b.iter().map(|s| s * s).sum() };
        assert!(energy(&bins[5]) > 0.0, "channel 5 should have voice signal");
        assert!(
            energy(&bins[DRUM_CHANNEL as usize]) > 0.0,
            "drum channel should have kit signal"
        );
        for (ch, b) in bins.iter().enumerate() {
            if ch == 5 || ch == DRUM_CHANNEL as usize {
                continue;
            }
            assert!(
                energy(b) == 0.0,
                "channel {ch} should be silent, got energy {}",
                energy(b)
            );
        }
    }

    #[test]
    fn polyphony_across_voice_kinds() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth
            .set_program(0, "default")
            .expect("default preset must be registered"); // subtractive
        synth
            .set_program(1, "sawtooth_pad")
            .expect("sawtooth pad preset must be registered"); // wavetable
        synth
            .set_program(2, "piano_hit")
            .expect("piano hit preset must be registered"); // sample
        synth.note_on(0, 60, 110, 0);
        synth.note_on(1, 62, 110, 0);
        synth.note_on(2, 64, 110, 0);
        let mut buf = vec![0.0_f32; 4 * 1024];
        synth.render_block(&mut buf, 2 * 1024);
        let energy: f32 = buf.iter().map(|s| s * s).sum();
        assert!(energy > 0.0, "mixed-kind render produced no audio");
        let active = synth.voice_count();
        assert!(
            active >= 2,
            "expected at least the long-tailed voices to remain active, got {active}"
        );
    }

    #[test]
    fn voice_stealing_across_kinds() {
        let mut synth = DefaultSynth::new(48_000.0);
        // Fill the voice budget with a mix of subtractive + wavetable.
        for i in 0..(VOICE_COUNT as u8) {
            let ch = i % 2;
            if ch == 0 {
                synth
                    .set_program(ch, "default")
                    .expect("default preset must be registered");
            } else {
                synth
                    .set_program(ch, "sawtooth_pad")
                    .expect("sawtooth pad preset must be registered");
            }
            synth.note_on(ch, 36 + i, 100, 0);
        }
        let mut buf = vec![0.0_f32; 1024];
        synth.render_block(&mut buf, 256);
        assert_eq!(synth.voice_count(), VOICE_COUNT);
        // Release the oldest one and trigger one more on a third channel
        // with a third voice kind (sample). The new note must land in a
        // slot, demonstrating the stealing path works across kinds.
        synth.note_off(0, 36, 0);
        synth.render_block(&mut buf, 256);
        synth
            .set_program(2, "piano_hit")
            .expect("piano hit preset must be registered");
        synth.note_on(2, 70, 110, 0);
        // Render a very short block so the short sample clip has not yet
        // exhausted; the slot must now hold the sample-kind note.
        synth.render_block(&mut buf, 8);
        let found = synth.voices.iter().any(|v| v.note == 70 && v.channel == 2);
        assert!(found, "stolen slot should now hold the sample-kind note");
    }

    #[test]
    fn peak_meters_update() {
        let mut synth = DefaultSynth::new(48_000.0);
        synth.note_on(0, 60, 127, 0);
        let mut buf = vec![0.0_f32; 4 * 1024];
        synth.render_block(&mut buf, 2 * 1024);
        assert!(synth.peak_left() > 0.0);
        assert!(synth.peak_right() > 0.0);
    }
}
