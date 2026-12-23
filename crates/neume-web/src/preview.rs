//! Prepare a finite stereo loop using Neume's existing built-in synth engine.

use std::collections::BTreeMap;

use neume_bus::PortKind;
use neume_core::{Event, Ticks};
use neume_dsl::{Program, Schedule, Stmt, desugar_program};
use neume_engine::synth::StereoSynthBuffers;
use neume_engine::synth::{SynthProgramAssignment, prepare_default_synth};
use neume_engine::tempo_map::{TempoMap, TempoPoint};
use neume_synth::{
    DRUM_CHANNEL, DefaultSynth, DrumKind, DrumModifiers, TuningTable, patch::VoiceKindTag, presets,
};
use serde::Serialize;

use crate::preview_mix::{LoopMixer, MixInput, MixPlan};

pub(crate) const BLOCK_FRAMES: usize = 128;
const MAX_SECONDS: f64 = 24.0;
const MAX_NOTES: usize = 8192;
const MAX_STEM_SAMPLES: usize = 32 * 1024 * 1024;
const MAX_SYNTH_BANKS: usize = 8;
const FX_PREROLL_SECONDS: usize = 4;
const MAX_PREROLL_CYCLES: usize = 16;

pub(crate) fn preset_summary(name: &str) -> &'static str {
    match name {
        "soft_lead" => "Give a melody a soft attack and a rounded lead sound.",
        "micro_pluck" => "Use a short pluck that leaves space between pitches.",
        "ambient_drone" => "Sustain a slowly evolving layer under the other voices.",
        "kick909_bus" => "Play a TR-909 kick.",
        "kick808_bus" => "Play a TR-808 kick.",
        "kick_acoustic_bus" => "Play a synthesized acoustic kick.",
        "snare909_bus" => "Play a TR-909 snare.",
        "snare_acoustic_bus" => "Play a synthesized acoustic snare.",
        "clap909_bus" => "Play a TR-909 clap.",
        "hat_closed_808_bus" => "Play a closed TR-808 hi-hat.",
        "hat_open_808_bus" => "Play an open TR-808 hi-hat.",
        _ => match presets::lookup(name).map(|patch| patch.params.voice_kind) {
            Some(VoiceKindTag::Fm) => "Shape the voice with six frequency-modulated operators.",
            Some(VoiceKindTag::Wavetable) => {
                "Move through a wavetable to change the voice's color."
            }
            Some(VoiceKindTag::Sample) => "Play a built-in sampled instrument.",
            Some(VoiceKindTag::Drum) => "Play a single percussion sound on this voice.",
            _ => "Shape the built-in synth with oscillators, a filter, and envelopes.",
        },
    }
}

#[derive(Clone, Copy)]
struct Note {
    frame: usize,
    channel: u8,
    pitch: u8,
    velocity: u8,
    drum: Option<DrumKind>,
}

pub(crate) struct RenderedLoop {
    pub samples: Vec<f32>,
    pub grid: LaunchGrid,
    pub frames: usize,
    pub mix: Option<MixPlan>,
    pub mix_notice: Option<&'static str>,
}

#[derive(Serialize)]
pub(crate) struct LaunchGrid {
    beat_ticks: Ticks,
    bar_ticks: Ticks,
    end_tick: Ticks,
    tempo: Vec<LaunchTempo>,
}

#[derive(Serialize)]
struct LaunchTempo {
    tick: Ticks,
    frame: f64,
    frames_per_tick: f64,
}

pub(crate) fn render(
    program: &Program,
    score: &Schedule,
    sample_rate: u32,
    live: bool,
) -> Result<RenderedLoop, String> {
    if !(8000..=96000).contains(&sample_rate) {
        return Err(
            "The audio device needs a sample rate from 8 to 96 kHz for this preview.".into(),
        );
    }
    let expanded = desugar_program(program);
    if !score.sections.is_empty()
        || !score.pitch_bends.is_empty()
        || !score.automations.is_empty()
        || !score.modulations.is_empty()
        || !score.cues.is_empty()
        || !score.live_solvers.is_empty()
        || score.tempo.iter().any(|point| point.ramp.is_some())
        || expanded.statements.iter().any(|statement| {
            matches!(
                statement,
                Stmt::ParamMapping { .. } | Stmt::SceneDecl { .. } | Stmt::LoopDecl { .. }
            )
        })
    {
        return Err("This playback preview supports built-in instruments and note patterns. This score uses an arrangement or live control route that needs the native runtime.".into());
    }
    if let Some(tuning) = &score.tuning
        && TuningTable::named(tuning).is_none()
    {
        return Err(format!(
            "The playback preview cannot resolve tuning '{tuning}'."
        ));
    }
    let routes = expanded
        .statements
        .iter()
        .filter_map(|statement| {
            if let Stmt::VoiceDecl { name, bus, .. } = statement {
                Some((name.as_str(), bus.as_str()))
            } else {
                None
            }
        })
        .collect::<BTreeMap<_, _>>();
    let tempo = TempoMap::new(
        score.ppq,
        score
            .tempo
            .iter()
            .map(|point| TempoPoint::constant(point.at_tick, point.bpm))
            .collect(),
    );
    let exact_frame = |tick| tempo.seconds_for_ticks(0, tick) * f64::from(sample_rate);
    let frame = |tick| exact_frame(tick).round() as usize;
    let last_tick = score
        .voices
        .values()
        .map(neume_core::Pattern::duration_ticks)
        .max()
        .unwrap_or(0);
    if last_tick <= 0 {
        return Err("This score has no sounding notes.".into());
    }
    let cycle = score.cycle.cycle_ticks();
    let end_tick = (last_tick.saturating_add(cycle - 1) / cycle).saturating_mul(cycle);
    let seconds = tempo.seconds_for_ticks(0, end_tick);
    if !seconds.is_finite() || seconds > MAX_SECONDS {
        return Err(format!(
            "This preview can loop up to {MAX_SECONDS} seconds. Check a shorter passage."
        ));
    }
    if score
        .voices
        .values()
        .try_fold(0usize, |sum, pattern| sum.checked_add(pattern.len()))
        .is_none_or(|count| count > MAX_NOTES)
    {
        return Err(format!(
            "This preview can play up to {MAX_NOTES} notes per loop."
        ));
    }

    let has_routing = expanded.statements.iter().any(|statement| {
        matches!(
            statement,
            Stmt::PerformanceRouteDecl { .. }
                | Stmt::RouteDecl { .. }
                | Stmt::FxDecl { .. }
                | Stmt::SendDecl { .. }
                | Stmt::SendRoute { .. }
                | Stmt::GroupDecl { .. }
        )
    }) || routes.values().any(|name| {
        score
            .buses
            .get(*name)
            .is_some_and(|bus| !bus.inserts.is_empty())
    });
    let mut banks = vec![SynthBank::default()];
    let mut inputs = Vec::new();
    let mut melodic = (0..16).filter(|channel| *channel != DRUM_CHANNEL);
    let mut drum = None;
    for (voice, pattern) in &score.voices {
        let bus = routes
            .get(voice.as_str())
            .and_then(|name| score.buses.get(*name));
        if pattern.is_empty() {
            inputs.push(MixInput {
                name: voice,
                bus,
                channel: None,
            });
            continue;
        }
        if bus.is_some_and(|bus| bus.target.kind != PortKind::Synth) {
            return Err(format!(
                "Voice '{voice}' needs a built-in synth bus for this preview."
            ));
        }
        let preset = bus.map_or("default", |bus| &bus.target.value);
        let percussion = bus.and_then(|bus| bus.channel) == Some(DRUM_CHANNEL)
            || pattern
                .events()
                .iter()
                .all(|event| event.channel() == DRUM_CHANNEL);
        let (bank, channel) = if percussion {
            let bank = match drum {
                Some(_) if has_routing => {
                    if banks.len() == MAX_SYNTH_BANKS {
                        return Err(format!(
                            "This mixer preview supports up to {MAX_SYNTH_BANKS} percussion voices."
                        ));
                    }
                    banks.push(SynthBank::default());
                    banks.len() - 1
                }
                Some(previous) if previous != preset => {
                    return Err("The playback preview supports one drum kit per score.".into());
                }
                _ => 0,
            };
            drum = Some(preset);
            (bank, DRUM_CHANNEL)
        } else {
            (
                0,
                melodic
                    .next()
                    .ok_or("The playback preview supports up to 15 melodic voices.")?,
            )
        };
        inputs.push(MixInput {
            name: voice,
            bus,
            channel: Some((bank, channel)),
        });
        banks[bank].programs.push(SynthProgramAssignment {
            track: voice,
            channel,
            preset,
        });
        for event in pattern.events() {
            let start = frame(event.start_tick().max(0));
            let end = frame(event.end_tick()).max(start.saturating_add(1));
            let pitch = event.pitch();
            banks[bank].notes.push(Note {
                frame: start,
                channel,
                pitch,
                velocity: event.velocity(),
                drum: bus.and_then(|bus| bus.drum_kit.get(&pitch).copied()),
            });
            banks[bank].notes.push(Note {
                frame: end,
                channel,
                pitch,
                velocity: 0,
                drum: None,
            });
        }
    }
    let mut instruments = banks
        .iter_mut()
        .map(|bank| {
            // End a held note before starting its rearticulation at the same frame.
            bank.notes
                .sort_by_key(|note| (note.frame, note.velocity > 0));
            prepare_default_synth(
                sample_rate as f32,
                score.tuning.as_deref(),
                bank.programs.drain(..),
            )
            .map_err(|error| error.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let frames = frame(end_tick);
    if frames == 0 {
        return Err("The pattern is shorter than one audio frame.".into());
    }
    let mut audio = vec![0.0; frames * 2];
    let mut mix = None;
    let mut mix_notice = None;
    if has_routing {
        let mut mixer = LoopMixer::prepare(sample_rate as f32, &expanded, &inputs)?;
        mixer.bind_midi(&expanded, score)?;
        let channels = inputs
            .iter()
            .filter_map(|input| input.channel)
            .collect::<Vec<_>>();
        let samples = frames * 2 * channels.len();
        let stream = if !mixer.has_controls() || channels.is_empty() {
            false
        } else if !live {
            mix_notice = Some("Live mix requires AudioWorklet on HTTPS or localhost.");
            false
        } else if samples > MAX_STEM_SAMPLES {
            mix_notice = Some(
                "Playing a fixed mix. Shorten the loop or use fewer voices for live controls (128 MiB limit).",
            );
            false
        } else {
            // One contiguous stereo loop per sounding input. The worker transfers
            // this allocation once. Subsequent moves carry a control ID and value.
            audio.resize(samples, 0.0);
            true
        };
        let mut buffers = banks
            .iter()
            .map(|_| StereoSynthBuffers::new(BLOCK_FRAMES))
            .collect::<Vec<_>>();
        let mut pending = Vec::with_capacity(banks.len());
        // A looping AudioBuffer repeats captured samples. Prime processor state
        // with the preceding cycles so the buffer starts with their tails.
        let preroll = if stream {
            // Warm the instruments. The worklet owns the live delay lines.
            1
        } else if mixer.has_effects() {
            (FX_PREROLL_SECONDS * sample_rate as usize)
                .div_ceil(frames)
                .min(MAX_PREROLL_CYCLES)
        } else {
            0
        };
        let mut scratch = [0.0; BLOCK_FRAMES * 2];
        for pass in 0..=preroll {
            pending.clear();
            pending.extend(banks.iter().map(|bank| bank.notes.as_slice()));
            for start in (0..frames).step_by(BLOCK_FRAMES) {
                let end = (start + BLOCK_FRAMES).min(frames);
                // Deliver releases exactly at the end of the cycle before its next onset.
                let limit = end + usize::from(end == frames);
                for ((instrument, notes), buffer) in
                    instruments.iter_mut().zip(&mut pending).zip(&mut buffers)
                {
                    dispatch_notes(instrument, notes, start, limit);
                    buffer.render(instrument, (end - start) as u32);
                }
                let len = 2 * (end - start);
                if stream {
                    if pass == preroll {
                        for (stem, &(bank, channel)) in
                            audio.chunks_exact_mut(frames * 2).zip(&channels)
                        {
                            stem[start * 2..end * 2].copy_from_slice(
                                &buffers[bank].channel(usize::from(channel))[..len],
                            );
                        }
                    }
                } else {
                    let output = if pass == preroll {
                        &mut audio[start * 2..end * 2]
                    } else {
                        &mut scratch[..len]
                    };
                    mixer.process(&buffers, output);
                }
            }
        }
        if stream {
            mix = Some(mixer.into_plan());
        }
    } else {
        let instrument = &mut instruments[0];
        let mut notes = banks[0].notes.as_slice();
        for (index, block) in audio.chunks_mut(BLOCK_FRAMES * 2).enumerate() {
            let start = index * BLOCK_FRAMES;
            let frames = block.len() / 2;
            dispatch_notes(instrument, &mut notes, start, start + frames);
            instrument.render_block(block, frames as u32);
        }
    }
    // The browser schedules launches in the rendered loop's sample grid,
    // including the tempo changes and sample rounding used for its notes.
    let grid = LaunchGrid {
        beat_ticks: score.cycle.pulse_ticks(),
        bar_ticks: cycle,
        end_tick,
        tempo: tempo
            .points()
            .take_while(|point| point.tick < end_tick)
            .map(|point| LaunchTempo {
                tick: point.tick,
                frame: exact_frame(point.tick),
                frames_per_tick: f64::from(sample_rate) * 60.0
                    / (point.bpm * f64::from(tempo.ppq())),
            })
            .collect(),
    };
    Ok(RenderedLoop {
        samples: audio,
        grid,
        frames,
        mix,
        mix_notice,
    })
}

#[derive(Default)]
struct SynthBank<'a> {
    programs: Vec<SynthProgramAssignment<'a>>,
    notes: Vec<Note>,
}

fn dispatch_notes(instrument: &mut DefaultSynth, notes: &mut &[Note], start: usize, limit: usize) {
    while let Some((note, rest)) = notes.split_first() {
        if note.frame >= limit {
            break;
        }
        *notes = rest;
        let offset = (note.frame - start) as u32;
        if note.velocity == 0 {
            instrument.note_off(note.channel, note.pitch, offset);
        } else if let Some(kind) = note.drum {
            instrument.note_on_drum_kind(
                note.channel,
                kind,
                note.velocity,
                DrumModifiers::IDENTITY,
                offset,
            );
        } else {
            instrument.note_on(note.channel, note.pitch, note.velocity, offset);
        }
    }
}
