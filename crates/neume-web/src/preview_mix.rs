//! Static voice inserts and send returns for the browser's bounded loop render.

use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_4;

use neume_dsl::ast::{EffectChain as AuthoredEffect, SendRouteMode};
use neume_dsl::bus_projection::{ResolvedBus, effect_parameter_value};
use neume_dsl::{Program, Stmt};
use neume_dsp::automate::AutomatableKwarg;
use neume_dsp::insert::effect_kind_from_dsl;
use neume_dsp::{Limiter, LimiterParams};
use neume_engine::db_to_linear;
use neume_engine::effect::{EffectChain, EffectSlot, SendEffectProcessor};
use neume_engine::mix_topology::{
    GroupControls, GroupMembership, PreparedGroupTopology, TrackGroupState,
};
use neume_engine::synth::StereoSynthBuffers;

use crate::preview::BLOCK_FRAMES;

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

struct SendTap {
    target: usize,
    gain: StereoGain,
}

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

    fn add_send(&mut self, target: usize, db: f32, mode: SendRouteMode) {
        if db <= SEND_MUTE_FLOOR_DB || !self.pre_enabled {
            return;
        }
        let gain = db_to_linear(db);
        let (left, right) = match mode {
            SendRouteMode::Pre => (1.0, 1.0),
            SendRouteMode::Post => self.fader,
        };
        self.sends.push(SendTap {
            target,
            gain: (left * gain, right * gain),
        });
    }

    fn process(&self, source: &[f32], output: &mut [f32], returns: &mut [Return]) {
        add_stereo(source, output, self.fader);
        for send in &self.sends {
            add_stereo(source, &mut returns[send.target].input, send.gain);
        }
    }
}

struct Track {
    channel: Option<(usize, u8)>,
    effects: EffectChain,
    stage: MixStage,
    group: Option<usize>,
}

struct Group {
    stage: MixStage,
    input: Block,
}

struct Return {
    effect: SendEffectProcessor,
    input: Block,
}

pub(crate) struct LoopMixer {
    tracks: Vec<Track>,
    groups: Vec<Group>,
    returns: Vec<Return>,
    limiter: Limiter,
    has_effects: bool,
    solo: bool,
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
                    let kwargs = parameters(name, chain)?
                        .into_iter()
                        .map(|(key, value)| AutomatableKwarg { key, value })
                        .collect::<Vec<_>>();
                    let effect = SendEffectProcessor::build(&chain.kind, rate, &kwargs)
                        .map_err(|error| format!("Send return '{name}': {error}"))?;
                    returns.push(Return {
                        effect,
                        input: [0.0; BLOCK_SAMPLES],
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
                    groups.push(Group {
                        stage: MixStage::new(gain, enabled),
                        input: [0.0; BLOCK_SAMPLES],
                    });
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
            .map(|((input, slots), state)| {
                let pre_enabled = !solo || state.ancestor_solo;
                let audible = pre_enabled && (!state.ancestor_mute || state.ancestor_solo);
                let gain = fader(state.vca_gain_db, state.vca_pan, audible);
                Track {
                    channel: input.channel,
                    effects: EffectChain::from_slots(rate, &slots),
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
            let stage = if let Some(index) = names.clone().position(|name| name == source) {
                &mut tracks[index].stage
            } else if let Some(index) = memberships
                .iter()
                .position(|group| group.name == source && group.submix)
            {
                &mut groups[index].stage
            } else {
                return Err(format!(
                    "Send source '{source}' needs to be a voice or a submix group."
                ));
            };
            if !db_to_linear(*amount_db).is_finite() {
                return Err(format!(
                    "Send from '{source}' to '{return_name}' needs a finite gain."
                ));
            }
            stage.add_send(target, *amount_db, *mode);
        }
        let mut limiter = Limiter::new(rate);
        limiter.set_params(LimiterParams {
            ceiling_db: -1.0,
            lookahead_ms: 2.0,
            release_ms: 80.0,
        });
        Ok(Self {
            tracks,
            groups,
            returns,
            limiter,
            has_effects: processor_count > 0,
            solo,
        })
    }

    pub(crate) fn has_effects(&self) -> bool {
        self.has_effects
    }

    pub(crate) fn process(&mut self, banks: &[StereoSynthBuffers], output: &mut [f32]) {
        let len = output.len();
        output.fill(0.0);
        for group in &mut self.groups {
            group.input[..len].fill(0.0);
        }
        for bus in &mut self.returns {
            bus.input[..len].fill(0.0);
        }
        let mut scratch = [0.0; BLOCK_SAMPLES];
        let work = &mut scratch[..len];
        for track in &mut self.tracks {
            let Some((bank, channel)) = track.channel else {
                continue;
            };
            work.copy_from_slice(&banks[bank].channel(usize::from(channel))[..len]);
            track.effects.process_buffer(work);
            let destination = if let Some(group) = track.group {
                &mut self.groups[group].input[..len]
            } else {
                &mut *output
            };
            track.stage.process(work, destination, &mut self.returns);
        }
        for group in &self.groups {
            group
                .stage
                .process(&group.input[..len], output, &mut self.returns);
        }
        if !self.solo {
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
