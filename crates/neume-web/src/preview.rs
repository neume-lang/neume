//! Prepare a finite stereo loop using Neume's existing built-in synth engine.

use std::collections::BTreeMap;

use neume_bus::PortKind;
use neume_core::{Event, Ticks};
use neume_dsl::{Program, Schedule, Stmt, desugar_program};
use neume_engine::synth::{SynthProgramAssignment, prepare_default_synth};
use neume_engine::tempo_map::{TempoMap, TempoPoint};
use neume_synth::{
    DRUM_CHANNEL, DrumKind, DrumModifiers, TuningTable, patch::VoiceKindTag, presets,
};
use serde::Serialize;

const BLOCK_FRAMES: usize = 128;
const MAX_SECONDS: f64 = 24.0;
const MAX_NOTES: usize = 8192;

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
) -> Result<RenderedLoop, String> {
    if !(8000..=96000).contains(&sample_rate) {
        return Err(
            "The audio device needs a sample rate from 8 to 96 kHz for this preview.".into(),
        );
    }
    if !score.sections.is_empty()
        || !score.pitch_bends.is_empty()
        || !score.automations.is_empty()
        || !score.modulations.is_empty()
        || !score.cues.is_empty()
        || !score.live_solvers.is_empty()
        || !score.performance_macros.is_empty()
        || score.tempo.iter().any(|point| point.ramp.is_some())
        || program.statements.iter().any(|statement| {
            matches!(
                statement,
                Stmt::SendDecl { .. }
                    | Stmt::SendRoute { .. }
                    | Stmt::RouteDecl { .. }
                    | Stmt::ParamMapping { .. }
                    | Stmt::FxDecl { .. }
                    | Stmt::SceneDecl { .. }
                    | Stmt::LoopDecl { .. }
            )
        })
    {
        return Err("This playback preview supports built-in instruments and note patterns. This score uses an arrangement, effect, or live control route that needs the native runtime.".into());
    }
    if let Some(tuning) = &score.tuning
        && TuningTable::named(tuning).is_none()
    {
        return Err(format!(
            "The playback preview cannot resolve tuning '{tuning}'."
        ));
    }
    let expanded = desugar_program(program);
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

    let mut programs = Vec::new();
    let mut notes = Vec::new();
    let mut melodic = (0..16).filter(|channel| *channel != DRUM_CHANNEL);
    let mut drum = None;
    for (voice, pattern) in &score.voices {
        if pattern.is_empty() {
            continue;
        }
        let bus = routes
            .get(voice.as_str())
            .and_then(|name| score.buses.get(*name));
        if bus.is_some_and(|bus| bus.target.kind != PortKind::Synth || !bus.inserts.is_empty()) {
            return Err(format!(
                "Voice '{voice}' needs a built-in synth bus without inserts for this preview."
            ));
        }
        let preset = bus.map_or("default", |bus| &bus.target.value);
        let percussion = bus.and_then(|bus| bus.channel) == Some(DRUM_CHANNEL)
            || pattern
                .events()
                .iter()
                .all(|event| event.channel() == DRUM_CHANNEL);
        let channel = if percussion {
            if drum.is_some_and(|previous| previous != preset) {
                return Err("The playback preview supports one drum kit per score.".into());
            }
            drum = Some(preset);
            DRUM_CHANNEL
        } else {
            melodic
                .next()
                .ok_or("The playback preview supports up to 15 melodic voices.")?
        };
        programs.push(SynthProgramAssignment {
            track: voice,
            channel,
            preset,
        });
        for event in pattern.events() {
            let start = frame(event.start_tick().max(0));
            let end = frame(event.end_tick()).max(start.saturating_add(1));
            let pitch = event.pitch();
            notes.push(Note {
                frame: start,
                channel,
                pitch,
                velocity: event.velocity(),
                drum: bus.and_then(|bus| bus.drum_kit.get(&pitch).copied()),
            });
            notes.push(Note {
                frame: end,
                channel,
                pitch,
                velocity: 0,
                drum: None,
            });
        }
    }
    // End a held note before starting its rearticulation at the same frame.
    notes.sort_by_key(|note| (note.frame, note.velocity > 0));
    let mut instrument =
        prepare_default_synth(sample_rate as f32, score.tuning.as_deref(), programs)
            .map_err(|error| error.to_string())?;
    let frames = frame(end_tick);
    if frames == 0 {
        return Err("The pattern is shorter than one audio frame.".into());
    }
    let mut audio = vec![0.0; frames * 2];
    let mut notes = notes.into_iter().peekable();
    for (index, block) in audio.chunks_mut(BLOCK_FRAMES * 2).enumerate() {
        let start = index * BLOCK_FRAMES;
        let end = start + block.len() / 2;
        while notes.peek().is_some_and(|note| note.frame < end) {
            let note = notes.next().expect("note lies in the block");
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
        instrument.render_block(block, (block.len() / 2) as u32);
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
    })
}
