//! Voice inserts and send returns shared by the preview renderer and audio worklet.

use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_4;

use neume_dsl::ast::{EffectChain as AuthoredEffect, SendRouteMode};
use neume_dsl::bus_projection::{ResolvedBus, effect_parameter_value};
use neume_dsl::{Program, Stmt};
use neume_dsp::automate::AutomatableKwarg;
use neume_dsp::insert::{EffectKind, effect_kind_from_dsl};
use neume_dsp::{Limiter, LimiterParams};
use neume_engine::db_to_linear;
use neume_engine::effect::{EffectChain, EffectSlot, SendEffectProcessor};
use neume_engine::mix_topology::{
    GroupControls, GroupMembership, PreparedGroupTopology, TrackGroupState,
};
use neume_engine::synth::StereoSynthBuffers;
use serde::{Deserialize, Serialize};

use crate::preview::BLOCK_FRAMES;

mod midi;

const BLOCK_SAMPLES: usize = BLOCK_FRAMES * 2;
const MAX_PROCESSORS: usize = 24;
const SEND_MUTE_FLOOR_DB: f32 = -90.0;

type Block = [f32; BLOCK_SAMPLES];
type StereoGain = (f32, f32);

pub(crate) struct MixInput<'a> {
    pub name: &'a str,
    pub bus: Option<&'a ResolvedBus>,
    /// A bank and MIDI channel, unique to this voice. Rest-only voices have no signal.
    pub channel: Option<(usize, u8)>,
}

#[derive(Serialize, Deserialize)]
struct SendTap {
    target: usize,
    tap: StereoGain,
    gain: f32,
    target_gain: f32,
}

#[derive(Serialize, Deserialize)]
struct MixStage {
    fader: StereoGain,
    pre_enabled: bool,
    sends: Vec<SendTap>,
}

impl MixStage {
    fn new(fader: StereoGain, pre_enabled: bool) -> Self {
        Self {
            fader,
            pre_enabled,
            sends: Vec::new(),
        }
    }

    fn add_send(&mut self, target: usize, db: f32, mode: SendRouteMode) -> usize {
        let tap = match mode {
            _ if !self.pre_enabled => (0.0, 0.0),
            SendRouteMode::Pre => (1.0, 1.0),
            SendRouteMode::Post => self.fader,
        };
        let gain = send_gain(db);
        self.sends.push(SendTap {
            target,
            tap,
            gain,
            target_gain: gain,
        });
        self.sends.len() - 1
    }

    fn process(&mut self, source: &[f32], output: &mut [f32], returns: &mut [Return]) {
        add_stereo(source, output, self.fader);
        for send in &mut self.sends {
            let bus = &mut returns[send.target].input;
            let (left, right) = send.tap;
            if send.gain.to_bits() == send.target_gain.to_bits() {
                add_stereo(source, bus, (left * send.gain, right * send.gain));
                continue;
            }
            // Ramp across the block to avoid a step in the sent waveform.
            let step = (send.target_gain - send.gain) / (source.len() / 2) as f32;
            for (src, dest) in source.chunks_exact(2).zip(bus.chunks_exact_mut(2)) {
                send.gain += step;
                dest[0] += left * send.gain * src[0];
                dest[1] += right * send.gain * src[1];
            }
            send.gain = send.target_gain;
        }
    }
}

fn send_gain(db: f32) -> f32 {
    if db <= SEND_MUTE_FLOOR_DB {
        0.0
    } else {
        db_to_linear(db)
    }
}

#[derive(Serialize, Deserialize)]
struct Track {
    channel: Option<(usize, u8)>,
    slots: Vec<EffectSlot>,
    stage: MixStage,
    group: Option<usize>,
}

#[derive(Serialize, Deserialize)]
struct ReturnSpec {
    name: String,
    kind: String,
    params: Vec<(String, f32)>,
}

struct Return {
    effect: SendEffectProcessor,
    input: Block,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Target {
    Insert { track: usize, slot: usize },
    Return { bus: usize },
    TrackSend { track: usize, tap: usize },
    GroupSend { group: usize, tap: usize },
}

#[derive(Serialize, Deserialize)]
struct Control {
    host: String,
    parameter: String,
    label: String,
    value: f32,
    target: Target,
}

/// Only resolved routing and numeric parameters cross into the worklet.
#[derive(Serialize, Deserialize)]
pub(crate) struct MixPlan {
    tracks: Vec<Track>,
    groups: Vec<MixStage>,
    returns: Vec<ReturnSpec>,
    controls: Vec<Control>,
    midi: midi::MidiPlan,
    solo: bool,
}

pub(crate) struct LoopMixer {
    plan: MixPlan,
    effects: Vec<EffectChain>,
    group_inputs: Vec<Block>,
    returns: Vec<Return>,
    limiter: Limiter,
}

impl LoopMixer {
    pub(crate) fn prepare(
        rate: f32,
        program: &Program,
        inputs: &[MixInput<'_>],
    ) -> Result<Self, String> {
        let mut insert_slots = inputs
            .iter()
            .map(|input| {
                input
                    .bus
                    .into_iter()
                    .flat_map(|bus| bus.inserts.iter().cloned())
                    .map(EffectSlot::new)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let mut processor_count = insert_slots.iter().map(Vec::len).sum::<usize>();
        processor_count += program
            .statements
            .iter()
            .filter(|stmt| matches!(stmt, Stmt::FxDecl { .. } | Stmt::SendDecl { .. }))
            .count();
        if processor_count > MAX_PROCESSORS {
            return Err(format!(
                "This preview supports up to {MAX_PROCESSORS} inserts and send effects per score."
            ));
        }

        let mut live = Vec::new();
        let mut groups = Vec::new();
        let mut memberships = Vec::new();
        let mut controls = Vec::new();
        let mut returns = Vec::new();
        let mut return_ids = BTreeMap::new();
        for statement in &program.statements {
            match statement {
                Stmt::FxDecl { track, chain, .. } => {
                    let index = inputs
                        .iter()
                        .position(|input| input.name == track)
                        .ok_or_else(|| format!("Insert refers to unknown voice '{track}'."))?;
                    let kwargs = parameters(track, chain)?;
                    let kind = effect_kind_from_dsl(&chain.kind, &kwargs)
                        .map_err(|error| format!("Insert on '{track}': {error}"))?;
                    insert_slots[index].push(EffectSlot::new(kind));
                }
                Stmt::SendDecl { name, chain, .. } => {
                    if return_ids.insert(name.as_str(), returns.len()).is_some() {
                        return Err(format!("Send return '{name}' is already declared."));
                    }
                    returns.push(ReturnSpec {
                        name: name.clone(),
                        kind: chain.kind.clone(),
                        params: parameters(name, chain)?
                            .into_iter()
                            .map(|(key, value)| (key.to_owned(), value))
                            .collect(),
                    });
                }
                Stmt::GroupDecl {
                    name,
                    submix,
                    members,
                    volume_db,
                    pan,
                    mute,
                    solo,
                    ..
                } => {
                    memberships.push(GroupMembership {
                        name,
                        members,
                        submix: *submix,
                    });
                    let control = GroupControls {
                        volume_db: volume_db.unwrap_or_default(),
                        pan: pan.unwrap_or_default(),
                        mute: *mute,
                        solo: *solo,
                    };
                    controls.push(control);
                    let enabled = *submix && (!mute || *solo);
                    let gain = fader(control.volume_db, control.pan, enabled);
                    groups.push(MixStage::new(gain, enabled));
                }
                _ => {}
            }
        }

        let names = inputs.iter().map(|input| input.name);
        let topology = PreparedGroupTopology::prepare(&names, &memberships.iter().copied())
            .map_err(|error| error.to_string())?;
        let mut group_states = vec![TrackGroupState::default(); inputs.len()];
        topology.apply_controls(|index| controls[index], &mut group_states);
        let solo = controls.iter().any(|control| control.solo);
        let mut tracks = inputs
            .iter()
            .zip(insert_slots)
            .zip(group_states)
            .enumerate()
            .map(|(track, ((input, slots), state))| {
                for (slot, effect) in slots.iter().enumerate() {
                    if let EffectKind::Delay(params) = &effect.kind {
                        live.push(Control {
                            host: input.name.to_owned(),
                            parameter: format!("feedback.{}", slot + 1),
                            label: format!("{} · Delay {} feedback", input.name, slot + 1),
                            value: params.feedback.min(0.97),
                            target: Target::Insert { track, slot },
                        });
                    }
                }
                let pre_enabled = !solo || state.ancestor_solo;
                let audible = pre_enabled && (!state.ancestor_mute || state.ancestor_solo);
                let gain = fader(state.vca_gain_db, state.vca_pan, audible);
                Track {
                    channel: input.channel,
                    slots,
                    stage: MixStage::new(gain, pre_enabled),
                    group: state.submix_owner,
                }
            })
            .collect::<Vec<_>>();

        for statement in &program.statements {
            let Stmt::SendRoute {
                source,
                return_name,
                amount_db,
                mode,
                ..
            } = statement
            else {
                continue;
            };
            let target = *return_ids
                .get(return_name.as_str())
                .ok_or_else(|| format!("Unknown send return '{return_name}'."))?;
            if !db_to_linear(*amount_db).is_finite() {
                return Err(format!(
                    "Send from '{source}' to '{return_name}' needs a finite gain."
                ));
            }
            let destination = if let Some(track) = names.clone().position(|name| name == source) {
                let tap = tracks[track].stage.add_send(target, *amount_db, *mode);
                Target::TrackSend { track, tap }
            } else if let Some(group) = memberships
                .iter()
                .position(|g| g.name == source && g.submix)
            {
                let tap = groups[group].add_send(target, *amount_db, *mode);
                Target::GroupSend { group, tap }
            } else {
                return Err(format!(
                    "Send source '{source}' needs to be a voice or a submix group."
                ));
            };
            let mode = match mode {
                SendRouteMode::Pre => "pre",
                SendRouteMode::Post => "post",
            };
            live.push(Control {
                host: source.clone(),
                parameter: format!("send.{return_name}"),
                label: format!("{source} → {return_name} · {mode}"),
                value: amount_db.max(SEND_MUTE_FLOOR_DB),
                target: destination,
            });
        }
        let plan = MixPlan {
            tracks,
            groups,
            returns,
            solo,
            controls: live,
            midi: midi::MidiPlan::default(),
        };
        let mut mixer = Self::build(rate, plan)?;
        for (bus, processor) in mixer.returns.iter().enumerate() {
            let spec = &mixer.plan.returns[bus];
            if spec.kind == "delay"
                && let Some(value) = processor.effect.parameters().get_field("feedback")
            {
                mixer.plan.controls.push(Control {
                    host: spec.name.clone(),
                    parameter: "feedback".into(),
                    label: format!("{} · Return feedback", spec.name),
                    value: value.min(0.97),
                    target: Target::Return { bus },
                });
            }
        }
        Ok(mixer)
    }

    pub(crate) fn build(rate: f32, plan: MixPlan) -> Result<Self, String> {
        let effects = plan
            .tracks
            .iter()
            .map(|track| EffectChain::from_slots(rate, &track.slots))
            .collect();
        let mut returns = Vec::new();
        for bus in &plan.returns {
            let kwargs = bus
                .params
                .iter()
                .map(|(key, value)| AutomatableKwarg { key, value: *value })
                .collect::<Vec<_>>();
            let effect = SendEffectProcessor::build(&bus.kind, rate, &kwargs)
                .map_err(|error| format!("Send return '{}': {error}", bus.name))?;
            returns.push(Return {
                effect,
                input: [0.0; BLOCK_SAMPLES],
            });
        }
        let mut limiter = Limiter::new(rate);
        limiter.set_params(LimiterParams {
            ceiling_db: -1.0,
            lookahead_ms: 2.0,
            release_ms: 80.0,
        });
        Ok(Self {
            group_inputs: vec![[0.0; BLOCK_SAMPLES]; plan.groups.len()],
            plan,
            effects,
            returns,
            limiter,
        })
    }

    pub(crate) fn has_effects(&self) -> bool {
        !self.returns.is_empty() || self.effects.iter().any(|chain| !chain.is_empty())
    }

    #[cfg(target_family = "wasm")]
    pub(crate) fn stem_count(&self) -> usize {
        self.plan
            .tracks
            .iter()
            .filter(|track| track.channel.is_some())
            .count()
    }

    pub(crate) fn has_controls(&self) -> bool {
        !self.plan.controls.is_empty()
    }

    pub(crate) fn into_plan(self) -> MixPlan {
        self.plan
    }

    #[cfg(any(target_family = "wasm", test))]
    pub(crate) fn adjust(&mut self, index: usize, value: f32) -> bool {
        let Some(control) = self.plan.controls.get(index) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let feedback = value.clamp(0.0, 0.97);
        let send = match control.target {
            Target::Insert { track, slot } => {
                return self.effects[track].set_delay_feedback(slot, feedback);
            }
            Target::Return { bus } => {
                return self.returns[bus]
                    .effect
                    .parameters_mut()
                    .set_field("feedback", feedback);
            }
            Target::TrackSend { track, tap } => &mut self.plan.tracks[track].stage.sends[tap],
            Target::GroupSend { group, tap } => &mut self.plan.groups[group].sends[tap],
        };
        if value > control.value.max(12.0) {
            return false;
        }
        send.target_gain = send_gain(value);
        true
    }

    pub(crate) fn process(&mut self, banks: &[StereoSynthBuffers], output: &mut [f32]) {
        self.mix(output, |_, (bank, channel)| {
            banks[bank].channel(usize::from(channel))
        });
    }

    #[cfg(any(target_family = "wasm", test))]
    pub(crate) fn process_stems(&mut self, stems: &[Block], output: &mut [f32]) {
        self.mix(output, |index, _| &stems[index]);
    }

    fn mix<'a>(&mut self, output: &mut [f32], source: impl Fn(usize, (usize, u8)) -> &'a [f32]) {
        let len = output.len();
        output.fill(0.0);
        for input in &mut self.group_inputs {
            input[..len].fill(0.0);
        }
        for bus in &mut self.returns {
            bus.input[..len].fill(0.0);
        }
        let mut scratch = [0.0; BLOCK_SAMPLES];
        let work = &mut scratch[..len];
        let mut stem = 0;
        for (track, effects) in self.plan.tracks.iter_mut().zip(&mut self.effects) {
            let Some(channel) = track.channel else {
                continue;
            };
            work.copy_from_slice(&source(stem, channel)[..len]);
            stem += 1;
            effects.process_buffer(work);
            let destination = if let Some(group) = track.group {
                &mut self.group_inputs[group][..len]
            } else {
                &mut *output
            };
            track.stage.process(work, destination, &mut self.returns);
        }
        for (group, input) in self.plan.groups.iter_mut().zip(&self.group_inputs) {
            group.process(&input[..len], output, &mut self.returns);
        }
        if !self.plan.solo {
            for bus in &mut self.returns {
                bus.effect.render(&bus.input[..len], work);
                add_stereo(work, output, fader(0.0, 0.0, true));
            }
        }
        self.limiter.process_buffer(output);
    }
}

fn parameters<'a>(target: &str, chain: &'a AuthoredEffect) -> Result<Vec<(&'a str, f32)>, String> {
    chain
        .kwargs
        .iter()
        .map(|kw| {
            let value = effect_parameter_value(&kw.value).ok_or_else(|| {
                format!(
                    "{} on '{target}' needs a finite numeric value for '{}'.",
                    chain.kind, kw.key
                )
            })?;
            Ok((kw.key.as_str(), value))
        })
        .collect()
}

fn fader(db: f32, pan: f32, enabled: bool) -> StereoGain {
    let gain = if enabled { db_to_linear(db) } else { 0.0 };
    let angle = (1.0 + pan.clamp(-1.0, 1.0)) * FRAC_PI_4;
    (gain * angle.cos(), gain * angle.sin())
}

fn add_stereo(source: &[f32], destination: &mut [f32], (left, right): StereoGain) {
    for (src, dest) in source.chunks_exact(2).zip(destination.chunks_exact_mut(2)) {
        dest[0] += left * src[0];
        dest[1] += right * src[1];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixer(source: &str) -> LoopMixer {
        let program = neume_dsl::parse(source).unwrap();
        let inputs = [MixInput {
            name: "hits",
            channel: Some((0, 9)),
            bus: None,
        }];
        let prepared = LoopMixer::prepare(16000.0, &program, &inputs).unwrap();
        let plan = serde_json::to_vec(&prepared.into_plan()).unwrap();
        LoopMixer::build(16000.0, serde_json::from_slice(&plan).unwrap()).unwrap()
    }

    fn peak(mixer: &mut LoopMixer, hit: bool) -> f32 {
        let mut input = [[0.0; BLOCK_SAMPLES]];
        if hit {
            input[0][0] = 0.25;
        }
        let mut output = [0.0; BLOCK_SAMPLES];
        mixer.process_stems(&input, &mut output);
        output.into_iter().map(f32::abs).fold(0.0, f32::max)
    }

    #[test]
    fn feedback_changes_while_audio_is_in_the_delay_line() {
        for (source, feedback) in [
            (
                "fx hits : delay time_l_s=0.016 time_r_s=0.016 feedback=0 mix=1\n",
                0,
            ),
            (
                "send echo : delay time_l_s=0.016 time_r_s=0.016 feedback=0 mix=1\nsend hits -> echo amount=0\n",
                1,
            ),
        ] {
            let mut live = mixer(source);
            let mut reference = mixer(source);
            for engine in [&mut live, &mut reference] {
                peak(engine, true);
            }
            assert!(live.adjust(feedback, 0.8));
            for _ in 0..3 {
                peak(&mut live, false);
                peak(&mut reference, false);
            }
            assert!(peak(&mut live, false) > 0.01);
            assert!(peak(&mut reference, false) < 1.0e-6);
            assert!(!live.adjust(feedback, f32::NAN));
            assert!(!live.adjust(999, 0.0));
        }
    }

    #[test]
    fn each_send_can_open_from_silence_and_retain_its_tap_point() {
        let source = concat!(
            "group drums submix { hits } volume -24\n",
            "send echo : delay time_l_s=0.016 time_r_s=0.016 mix=1 feedback=0\n",
            "send hits -> echo amount=-90\n",
            "send drums -> echo mode=pre amount=-90\n",
            "send drums -> echo mode=post amount=-90\n",
        );
        let mut live = mixer(source);
        let measure = |live: &mut LoopMixer| {
            peak(live, false);
            peak(live, true);
            peak(live, false);
            peak(live, false)
        };
        assert!(measure(&mut live) < 1.0e-6);
        assert!(live.adjust(0, 0.0));
        let voice = measure(&mut live);
        assert!(voice > 0.01);
        assert!(live.adjust(0, -90.0));
        assert!(live.adjust(1, 0.0));
        let pre = measure(&mut live);
        assert!((pre - voice).abs() < 1.0e-5);
        assert!(live.adjust(1, -90.0));
        assert!(live.adjust(2, 0.0));
        let post = measure(&mut live);
        assert!(post > 0.001 && post < pre / 15.0);
    }
}
