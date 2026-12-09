//! Tracks: rows in the session matrix.

use neume_engine::Destination;
use neume_engine::clip_player::ClipSource;
use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use neume_engine::effect::EffectSlot;

/// Track kinds, mirroring Ableton's MIDI / Audio / Send / Master.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// MIDI track: routes MIDI events to a sink.
    Midi,
    /// Audio track: plays an audio clip through the mixer.
    Audio,
    /// Return / send track: receives audio from per-track sends.
    Send,
    /// Master: final stereo bus.
    Master,
}

/// Where in the per-track signal chain a send taps the signal.
///
/// - `Pre` sends tap *after* the per-track effect chain but *before*
///   the track fader (gain) and pan; muting the source track silences
///   the send because the channel is fully bypassed at mute time.
/// - `Post` sends tap after the fader and pan; a fade on the source
///   track also fades the send level.
///
/// This is the same semantics Ableton applies on its `Pre` / `Post`
/// send mode switch.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SendMode {
    /// Tap post-effects, pre-fader.
    Pre,
    /// Tap post-effects, post-fader. The default in most DAWs.
    #[default]
    Post,
}

/// One send slot on a source track: routes a copy of the track's
/// signal at `amount_db` to the return track at index `target` in
/// `Session.tracks`. The send is silenced when `enabled = false`
/// without losing the stored amount.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendSlot {
    /// Absolute index of the destination track in `Session.tracks`.
    /// The destination must have `TrackKind::Send`; sends to other
    /// kinds are ignored at audio time.
    pub target: usize,
    /// Send level in dB. `f32::NEG_INFINITY` (or any value below
    /// roughly `-90 dB`) is treated as muted at audio time.
    pub amount_db: f32,
    /// Tap point in the source-track signal chain.
    pub mode: SendMode,
    /// `true` to engage the send; `false` bypasses without losing the
    /// stored `amount_db`.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl SendSlot {
    /// Convenience constructor for a fully-on send.
    #[must_use]
    pub fn new(target: usize, amount_db: f32, mode: SendMode) -> Self {
        Self {
            target,
            amount_db,
            mode,
            enabled: true,
        }
    }
}

/// One row in the session matrix. Holds `clip_slots` clip slots
/// (each independently empty or filled), plus mixer state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Display name.
    pub name: String,
    /// MIDI / Audio / Send / Master.
    pub kind: TrackKind,
    /// Clip slots; `None` means the slot is empty.
    pub clip_slots: Vec<Option<Clip>>,
    /// Output destination identifier. For MIDI tracks this names a
    /// MIDI port substring; for audio tracks a sink id.
    pub output: Destination,
    /// MIDI channel `0..=15` (only consulted for MIDI tracks).
    pub midi_channel: u8,
    /// Volume in dB. `0.0` is unity.
    pub volume_db: f32,
    /// Pan, `-1.0` left to `1.0` right.
    pub pan: f32,
    /// `true` if currently muted.
    pub mute: bool,
    /// `true` if currently soloed.
    pub solo: bool,
    /// `true` if armed for recording.
    pub armed: bool,
    /// Send slots in declaration order. Each slot routes a copy of
    /// the track's signal to one return track (`TrackKind::Send`).
    /// A track may have zero, one, or many sends; sends to other
    /// kinds are silently ignored at audio time.
    #[serde(default)]
    pub sends: Vec<SendSlot>,
    /// Pre-fader effect chain. Effects process in slot order; each
    /// reads / writes the same stereo pair.
    #[serde(default)]
    pub effects: Vec<EffectSlot>,
    /// Per-track drum-voice modifiers (tune / brightness / decay /
    /// drive / etc.). Applied at synth trigger time when this track
    /// fires a note on the drum channel. Identity is the default so
    /// tonal tracks ignore the field.
    #[serde(default)]
    pub drum_modifiers: DrumMods,
    /// Authored drum sounds overriding the General MIDI key map.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub drum_kit: std::collections::BTreeMap<u8, neume_synth::DrumKind>,
}

/// Per-track drum modifier values. Type alias for the canonical
/// [`neume_synth::DrumModifiers`] struct - the SAME storage shape
/// used by tonal-channel `VoiceKindTag::Drum` patches via
/// `Patch::drum_mods`. Unified here so the DSL's `param X.tune`
/// pipeline doesn't have to know whether the destination is a
/// drum-channel track (this `Track::drum_modifiers`) or a tonal-
/// Drum-kind track (`Patch::drum_mods`): both spell the same
/// fields the same way and apply identical semantics at trigger
/// time.
pub type DrumMods = neume_synth::DrumModifiers;

impl Track {
    /// Construct an empty MIDI track with the given name and slot count.
    /// Output defaults to the pre-interned track name; channel defaults to 0.
    #[must_use]
    pub fn midi(name: &str, slots: usize) -> Self {
        Self {
            name: name.to_owned(),
            kind: TrackKind::Midi,
            clip_slots: vec![None; slots],
            output: Destination::intern(name),
            midi_channel: 0,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            sends: Vec::new(),
            effects: Vec::new(),
            drum_modifiers: DrumMods::IDENTITY,
            drum_kit: std::collections::BTreeMap::new(),
        }
    }

    /// Construct an empty Audio track.
    #[must_use]
    pub fn audio(name: &str, slots: usize) -> Self {
        Self {
            name: name.to_owned(),
            kind: TrackKind::Audio,
            clip_slots: vec![None; slots],
            output: Destination::intern(name),
            midi_channel: 0,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            sends: Vec::new(),
            effects: Vec::new(),
            drum_modifiers: DrumMods::IDENTITY,
            drum_kit: std::collections::BTreeMap::new(),
        }
    }

    /// Construct an empty Send (return) track. The track has no clip
    /// slots since it is fed by other tracks' sends rather than by
    /// clips of its own. Its `effects` chain runs over the summed
    /// send-bus before its own fader and pan.
    #[must_use]
    pub fn send_return(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            kind: TrackKind::Send,
            clip_slots: Vec::new(),
            output: Destination::EMPTY,
            midi_channel: 0,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            sends: Vec::new(),
            effects: Vec::new(),
            drum_modifiers: DrumMods::IDENTITY,
            drum_kit: std::collections::BTreeMap::new(),
        }
    }

    /// Construct the master bus track. Its `effects` chain runs on the
    /// summed master before the final limiter; its `volume_db` and
    /// `pan` apply at the end of the signal chain.
    #[must_use]
    pub fn master(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            kind: TrackKind::Master,
            clip_slots: Vec::new(),
            output: Destination::EMPTY,
            midi_channel: 0,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            sends: Vec::new(),
            effects: Vec::new(),
            drum_modifiers: DrumMods::IDENTITY,
            drum_kit: std::collections::BTreeMap::new(),
        }
    }

    /// Place `clip` in slot `index`. Replaces any existing clip.
    pub fn set_clip(&mut self, index: usize, clip: Clip) {
        if index < self.clip_slots.len() {
            self.clip_slots[index] = Some(clip);
        }
    }

    /// Clear slot `index`.
    pub fn clear_clip(&mut self, index: usize) {
        if index < self.clip_slots.len() {
            self.clip_slots[index] = None;
        }
    }

    /// `true` if the slot has a clip.
    #[must_use]
    pub fn has_clip(&self, index: usize) -> bool {
        self.clip_slots.get(index).is_some_and(Option::is_some)
    }

    /// Place a recording (typically the result of
    /// `neume_rt::LoopRecorder::stop`) into slot `index` as a fresh
    /// audio clip, write its PCM to the WAV asset at `wav_path`, and
    /// disarm the track. The clip records `wav_path` so a later project
    /// capture references the asset instead of embedding raw samples.
    /// Slot kind must be audio for the clip to be musically meaningful;
    /// the call still writes the slot on a MIDI track but the caller is
    /// responsible for the track-kind contract.
    pub fn commit_recording(
        &mut self,
        index: usize,
        name: impl Into<String>,
        source: &ClipSource,
        wav_path: impl Into<std::path::PathBuf>,
    ) -> std::io::Result<()> {
        let mut clip = Clip::from_audio_source(name, source);
        clip.persist_take(wav_path)?;
        self.set_clip(index, clip);
        self.armed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neume_core::{MidiEvent, Pattern};

    #[test]
    fn midi_track_starts_empty() {
        let t = Track::midi("drums", 8);
        assert_eq!(t.kind, TrackKind::Midi);
        assert_eq!(t.clip_slots.len(), 8);
        assert!(t.clip_slots.iter().all(Option::is_none));
    }

    #[test]
    fn set_clip_inserts_into_slot() {
        let mut t = Track::midi("kick", 4);
        let p = Pattern::from_events([MidiEvent::new(0, 240, 36, 100, 9).unwrap()], "k");
        t.set_clip(
            2,
            Clip::Midi {
                name: "boom".into(),
                pattern: p,
                loop_ticks: Some(1920),
            },
        );
        assert!(t.has_clip(2));
        assert!(!t.has_clip(0));
    }

    #[test]
    fn commit_recording_fills_slot_writes_wav_and_disarms() {
        let dir = std::env::temp_dir().join(format!(
            "neume_commit_rec_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let wav = dir.join("take1.wav");
        let mut t = Track::audio("loop", 4);
        t.armed = true;
        let src = ClipSource::new(vec![0.1, 0.2, 0.3, 0.4], 1, 48_000).unwrap();
        t.commit_recording(1, "take 1", &src, &wav).unwrap();
        assert!(t.has_clip(1));
        assert!(!t.armed);
        assert!(wav.exists(), "commit_recording did not write the WAV");
        match &t.clip_slots[1] {
            Some(Clip::Audio {
                name,
                samples,
                channels,
                sample_rate,
                path,
                ..
            }) => {
                assert_eq!(name, "take 1");
                assert_eq!(samples.len(), 4);
                assert_eq!(*channels, 1);
                assert_eq!(*sample_rate, 48_000);
                assert_eq!(path.as_deref(), Some(wav.as_path()));
            }
            other => panic!("expected audio clip, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_clip_empties_slot() {
        let mut t = Track::audio("loop", 4);
        t.set_clip(
            0,
            Clip::Audio {
                name: "snap".into(),
                samples: vec![0.0; 100],
                channels: 1,
                sample_rate: 48_000,
                warp: false,
                looping: false,
                path: None,
            },
        );
        t.clear_clip(0);
        assert!(!t.has_clip(0));
    }
}
