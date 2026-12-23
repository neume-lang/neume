//! Portable per-track inserts and prepared transfer of processor state.

use neume_dsp::automate::{
    Automatable, AutomatableKwarg, BuildAutomatableError, build_automatable,
};
use neume_dsp::insert::EffectKind;
use serde::{Deserialize, Serialize};

/// One slot in the per-track effect chain. The `enabled` flag is
/// independent from the effect's own bypass / mix controls so a user
/// can take an entire slot offline without losing its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectSlot {
    /// Display name (defaults to the effect kind's name).
    pub name: String,
    /// `true` if the slot should process audio; `false` skips it.
    pub enabled: bool,
    /// Tagged parameter set.
    pub kind: EffectKind,
}

/// Prepared state for one automatable send effect.
pub struct SendEffectProcessor {
    effect: Box<dyn Automatable>,
    sample_rate: f32,
}

impl SendEffectProcessor {
    /// Build the selected effect and apply its typed parameter settings.
    pub fn build(
        kind: &str,
        sample_rate: f32,
        kwargs: &[AutomatableKwarg<'_>],
    ) -> Result<Self, BuildAutomatableError> {
        let effect = build_automatable(kind, sample_rate.max(8_000.0), kwargs)?;
        Ok(Self {
            effect,
            sample_rate,
        })
    }

    /// Prepare for the selected output rate on the control thread.
    pub fn activate(&mut self, sample_rate: f32) {
        let rate = sample_rate.max(8_000.0);
        if (rate - self.sample_rate).abs() > 1e-3 {
            self.effect.activate(rate);
            self.sample_rate = rate;
        }
    }

    /// Borrow the effect's original parameter interface.
    #[must_use]
    pub fn parameters(&self) -> &dyn Automatable {
        self.effect.as_ref()
    }

    /// Borrow the effect for host-driven parameter changes.
    pub fn parameters_mut(&mut self) -> &mut dyn Automatable {
        self.effect.as_mut()
    }

    /// Copy the interleaved stereo input, zero-pad any remainder, and
    /// process the output buffer without preparing new state.
    pub fn render(&mut self, input: &[f32], output: &mut [f32]) {
        let len = output.len().min(input.len());
        output[..len].copy_from_slice(&input[..len]);
        output[len..].fill(0.0);
        self.effect.process_interleaved(output);
    }
}

impl EffectSlot {
    /// New slot wrapping `kind` with `enabled = true` and a name
    /// derived from the kind tag.
    #[must_use]
    pub fn new(kind: EffectKind) -> Self {
        let name = match &kind {
            EffectKind::Eq(_) => "EQ",
            EffectKind::Compressor(_) => "Compressor",
            EffectKind::Reverb(_) => "Reverb",
            EffectKind::Delay(_) => "Delay",
            EffectKind::Saturator(_) => "Saturator",
            EffectKind::Limiter(_) => "Limiter",
        };
        Self {
            name: name.to_owned(),
            enabled: true,
            kind,
        }
    }
}

/// Runtime processor for one effect chain. Wraps the audio-thread
/// instances; not serialisable.
pub struct EffectChain {
    sample_rate: f32,
    // Slots stay present in normal operation. `Option` supplies a
    // no-allocation move seam for a prepared session replacement: an
    // unchanged node can move to the candidate chain while the fresh
    // candidate node moves into preallocated retirement storage.
    nodes: Vec<Option<EffectNode>>,
}

struct EffectNode {
    enabled: bool,
    instance: EffectInstance,
    /// Display name; populated from [`EffectSlot::name`] for DSP
    /// effects and from the caller for plugin host slots. Read back
    /// through [`EffectChain::names`].
    name: String,
}

type FrameProcessor = Box<dyn FnMut(&mut f32, &mut f32) + Send>;

enum EffectInstance {
    Eq(Box<neume_dsp::EqEight>),
    Compressor(Box<neume_dsp::Compressor>),
    Reverb(Box<neume_dsp::Reverb>),
    Delay(Box<neume_dsp::Delay>),
    Saturator(Box<neume_dsp::Saturator>),
    Limiter(Box<neume_dsp::Limiter>),
    External(FrameProcessor),
}

/// Counts produced by one prepared effect-chain state transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectChainTransferReport {
    /// Runtime nodes whose identity, occurrence, and complete slot
    /// description matched and whose DSP state moved to the candidate.
    pub preserved: usize,
    /// Candidate nodes that retained their fresh state because their
    /// source occurrence was new or changed.
    pub reset: usize,
    /// Source nodes with no compatible candidate occurrence. Their
    /// destruction is deferred in the plan's retirement storage.
    pub dropped: usize,
}

/// A concrete, one-use node transfer prepared from serialised effect
/// slots. All identity matching and allocation happen in
/// [`EffectChainTransferPlan::prepare`].
pub struct EffectChainTransferPlan {
    /// Candidate slot index to compatible source slot index.
    source_for_candidate: Vec<Option<usize>>,
    source_authored_len: usize,
    candidate_authored_len: usize,
    /// Holds every node displaced from the two chains. Its capacity is
    /// fixed during preparation, so applying the plan only moves values.
    retired: Vec<EffectNode>,
    report: EffectChainTransferReport,
}

impl EffectChainTransferPlan {
    /// Match effect slots by `(name, kind, occurrence)`, then require
    /// the complete slot value to agree before preserving runtime
    /// state. A parameter or enabled-state edit therefore resets that
    /// occurrence to the candidate's freshly built node.
    pub fn prepare(source: &[EffectSlot], candidate: &[EffectSlot]) -> Self {
        let mut source_for_candidate = Vec::with_capacity(candidate.len());
        let mut preserved = 0usize;

        for (candidate_index, candidate_slot) in candidate.iter().enumerate() {
            let occurrence = candidate[..candidate_index]
                .iter()
                .filter(|slot| same_effect_identity(slot, candidate_slot))
                .count();
            let source_match = source
                .iter()
                .enumerate()
                .filter(|(_, slot)| same_effect_identity(slot, candidate_slot))
                .nth(occurrence)
                .and_then(|(index, slot)| (slot == candidate_slot).then_some(index));
            preserved += usize::from(source_match.is_some());
            source_for_candidate.push(source_match);
        }

        Self {
            source_for_candidate,
            source_authored_len: source.len(),
            candidate_authored_len: candidate.len(),
            // Each preserved source node displaces one fresh candidate
            // node and every other source node is dropped. The sum is
            // exactly `source.len()`.
            retired: Vec::with_capacity(source.len()),
            report: EffectChainTransferReport {
                preserved,
                reset: candidate.len().saturating_sub(preserved),
                dropped: source.len().saturating_sub(preserved),
            },
        }
    }

    /// Counts fixed by preparation, available before the callback commits.
    #[must_use]
    pub fn report(&self) -> EffectChainTransferReport {
        self.report
    }

    /// Move compatible nodes into `candidate` without allocating,
    /// growing a vector, constructing an effect, or destroying a node.
    /// Displaced and unmatched nodes remain owned by this plan for
    /// teardown after the callback returns. Runtime-only suffix nodes added
    /// with [`EffectChain::push_processor`] are outside
    /// the authored [`EffectSlot`] witness and remain in their original
    /// chain. Their owning plugin runtime transfers them separately.
    pub fn apply(
        &mut self,
        source: &mut EffectChain,
        candidate: &mut EffectChain,
    ) -> EffectChainTransferReport {
        assert!(
            self.retired.is_empty(),
            "an effect transfer plan can only be applied once"
        );
        assert!(source.nodes.len() >= self.source_authored_len);
        assert!(candidate.nodes.len() >= self.candidate_authored_len);

        for (candidate_index, source_index) in self.source_for_candidate.iter().copied().enumerate()
        {
            let Some(source_index) = source_index else {
                continue;
            };
            let fresh = candidate.nodes[candidate_index]
                .take()
                .expect("prepared candidate effect slot is populated");
            let preserved = source.nodes[source_index]
                .take()
                .expect("compatible source effect slot is populated");
            self.retired.push(fresh);
            candidate.nodes[candidate_index] = Some(preserved);
        }
        for node in &mut source.nodes[..self.source_authored_len] {
            if let Some(node) = node.take() {
                self.retired.push(node);
            }
        }

        debug_assert_eq!(self.retired.len(), self.retired.capacity());
        self.report
    }

    #[cfg(test)]
    fn retired_len(&self) -> usize {
        self.retired.len()
    }
}

fn same_effect_identity(left: &EffectSlot, right: &EffectSlot) -> bool {
    left.name == right.name
        && std::mem::discriminant(&left.kind) == std::mem::discriminant(&right.kind)
}

impl EffectChain {
    /// Construct an empty chain at the given sample rate.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            nodes: Vec::new(),
        }
    }

    /// Build a chain from a slice of serialised slots.
    #[must_use]
    pub fn from_slots(sample_rate: f32, slots: &[EffectSlot]) -> Self {
        let mut chain = Self::new(sample_rate);
        for slot in slots {
            chain.push(slot);
        }
        chain
    }

    /// Append a slot to the chain.
    pub fn push(&mut self, slot: &EffectSlot) {
        let instance = match &slot.kind {
            EffectKind::Eq(p) => EffectInstance::Eq(Box::new(neume_dsp::EqEight::from_params(
                self.sample_rate,
                p,
            ))),
            EffectKind::Compressor(p) => {
                let mut c = neume_dsp::Compressor::new(self.sample_rate);
                c.set_params(*p);
                EffectInstance::Compressor(Box::new(c))
            }
            EffectKind::Reverb(p) => {
                let mut r = neume_dsp::Reverb::new(self.sample_rate);
                r.set_params(*p);
                EffectInstance::Reverb(Box::new(r))
            }
            EffectKind::Delay(p) => {
                let mut d = neume_dsp::Delay::new(self.sample_rate);
                d.set_params(*p);
                EffectInstance::Delay(Box::new(d))
            }
            EffectKind::Saturator(p) => {
                let mut s = neume_dsp::Saturator::new();
                s.set_params(*p);
                EffectInstance::Saturator(Box::new(s))
            }
            EffectKind::Limiter(p) => {
                let mut l = neume_dsp::Limiter::new(self.sample_rate);
                l.set_params(*p);
                EffectInstance::Limiter(Box::new(l))
            }
        };
        self.nodes.push(Some(EffectNode {
            enabled: slot.enabled,
            instance,
            name: slot.name.clone(),
        }));
    }

    /// Append a host-supplied stereo frame processor after the authored slots.
    /// Its state stays with this chain during an authored-slot transfer.
    /// Prepare its resources on the control thread. Processing must be
    /// bounded, allocation-free, and suitable for an audio callback.
    pub fn push_processor(
        &mut self,
        name: impl Into<String>,
        process: impl FnMut(&mut f32, &mut f32) + Send + 'static,
    ) {
        self.nodes.push(Some(EffectNode {
            enabled: true,
            instance: EffectInstance::External(Box::new(process)),
            name: name.into(),
        }));
    }

    /// Display names of the effect slots in chain order. DSP slots
    /// carry their [`EffectSlot::name`]; plugin-host slots carry the
    /// name supplied at [`EffectChain::push_processor`].
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.nodes
            .iter()
            .filter_map(|node| node.as_ref().map(|node| node.name.as_str()))
            .collect()
    }

    /// Number of effects in the chain.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// `true` if the chain has no slots.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Set a delay's feedback in place, retaining the audio in its delay lines.
    /// Returns false for an invalid slot, another effect kind, or a nonfinite value.
    pub fn set_delay_feedback(&mut self, slot: usize, feedback: f32) -> bool {
        let Some(Some(node)) = self.nodes.get_mut(slot) else {
            return false;
        };
        let EffectInstance::Delay(delay) = &mut node.instance else {
            return false;
        };
        if !feedback.is_finite() {
            return false;
        }
        let mut params = *delay.params();
        params.feedback = feedback.clamp(0.0, 0.97);
        delay.set_params(params);
        true
    }

    /// Process one stereo frame through the chain in place.
    #[inline]
    pub fn process_frame(&mut self, left: &mut f32, right: &mut f32) {
        for node in self.nodes.iter_mut().filter_map(Option::as_mut) {
            if !node.enabled {
                continue;
            }
            match &mut node.instance {
                EffectInstance::Eq(e) => e.process_frame(left, right),
                EffectInstance::Compressor(c) => c.process_frame(left, right),
                EffectInstance::Reverb(r) => r.process_frame(left, right),
                EffectInstance::Delay(d) => d.process_frame(left, right),
                EffectInstance::Saturator(s) => s.process_frame(left, right),
                EffectInstance::Limiter(l) => l.process_frame(left, right),
                EffectInstance::External(process) => process(left, right),
            }
        }
    }

    /// Process an interleaved stereo buffer through the chain.
    pub fn process_buffer(&mut self, interleaved: &mut [f32]) {
        debug_assert_eq!(interleaved.len() % 2, 0);
        let mut i = 0;
        while i + 1 < interleaved.len() {
            let (mut l, mut r) = (interleaved[i], interleaved[i + 1]);
            self.process_frame(&mut l, &mut r);
            interleaved[i] = l;
            interleaved[i + 1] = r;
            i += 2;
        }
    }

    #[cfg(test)]
    fn instance_addresses(&self) -> Vec<usize> {
        self.nodes
            .iter()
            .filter_map(Option::as_ref)
            .map(|node| match &node.instance {
                EffectInstance::Eq(value) => std::ptr::from_ref(value.as_ref()).addr(),
                EffectInstance::Compressor(value) => std::ptr::from_ref(value.as_ref()).addr(),
                EffectInstance::Reverb(value) => std::ptr::from_ref(value.as_ref()).addr(),
                EffectInstance::Delay(value) => std::ptr::from_ref(value.as_ref()).addr(),
                EffectInstance::Saturator(value) => std::ptr::from_ref(value.as_ref()).addr(),
                EffectInstance::Limiter(value) => std::ptr::from_ref(value.as_ref()).addr(),
                EffectInstance::External(value) => {
                    std::ptr::from_ref(value.as_ref()).cast::<()>().addr()
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neume_dsp::insert::{EffectBuildError, effect_kind_from_dsl};
    use neume_dsp::{
        CompressorParams, DelayParams, EqEightParams, LimiterParams, ReverbParams, SaturatorParams,
    };

    #[test]
    fn slot_name_matches_kind() {
        let slot = EffectSlot::new(EffectKind::Reverb(ReverbParams::default()));
        assert_eq!(slot.name, "Reverb");
        assert!(slot.enabled);
    }

    #[test]
    fn empty_chain_is_transparent() {
        let mut chain = EffectChain::new(48_000.0);
        assert!(chain.is_empty());
        let mut l = 0.5_f32;
        let mut r = -0.3_f32;
        chain.process_frame(&mut l, &mut r);
        assert!((l - 0.5).abs() < 1e-6);
        assert!((r + 0.3).abs() < 1e-6);
    }

    #[test]
    fn from_slots_round_trips() {
        let slots = vec![
            EffectSlot::new(EffectKind::Eq(EqEightParams::default())),
            EffectSlot::new(EffectKind::Compressor(CompressorParams::default())),
            EffectSlot::new(EffectKind::Saturator(SaturatorParams::default())),
        ];
        let chain = EffectChain::from_slots(48_000.0, &slots);
        assert_eq!(chain.len(), 3);
    }

    #[test]
    fn disabled_slot_is_skipped() {
        let mut slot = EffectSlot::new(EffectKind::Saturator(SaturatorParams {
            curve: neume_dsp::Curve::Hard,
            drive_db: 30.0,
            output_db: 0.0,
            oversample: false,
            mix: 1.0,
        }));
        slot.enabled = false;
        let mut chain = EffectChain::from_slots(48_000.0, &[slot]);
        let mut l = 0.7_f32;
        let mut r = 0.7_f32;
        chain.process_frame(&mut l, &mut r);
        // Disabled saturator does not engage the hard clip.
        assert!((l - 0.7).abs() < 1e-6);
    }

    #[test]
    fn prepared_transfer_moves_unchanged_tail_and_resets_changed_occurrence() {
        let mut echo = EffectSlot::new(EffectKind::Delay(DelayParams {
            time_l_s: 0.002,
            time_r_s: 0.002,
            feedback: 0.8,
            cross_feed: 0.0,
            lp_hz: 18_000.0,
            hp_hz: 20.0,
            mix: 1.0,
        }));
        echo.name = "echo".into();
        let mut room = EffectSlot::new(EffectKind::Reverb(ReverbParams::default()));
        room.name = "room".into();
        let mut changed_room = room.clone();
        if let EffectKind::Reverb(params) = &mut changed_room.kind {
            params.decay_s += 1.0;
        }

        let source_slots = vec![echo.clone(), room];
        // Reordering is permitted. The exact echo occurrence moves;
        // the edited room occurrence remains the fresh candidate node.
        let candidate_slots = vec![changed_room, echo];
        let mut source = EffectChain::from_slots(1_000.0, &source_slots);
        let mut candidate = EffectChain::from_slots(1_000.0, &candidate_slots);
        let source_addresses = source.instance_addresses();
        let candidate_addresses = candidate.instance_addresses();

        let mut impulse = [1.0, 1.0];
        source.process_buffer(&mut impulse);

        let mut transfer = EffectChainTransferPlan::prepare(&source_slots, &candidate_slots);
        let retired_capacity = transfer.retired.capacity();
        let report = transfer.apply(&mut source, &mut candidate);

        assert_eq!(
            report,
            EffectChainTransferReport {
                preserved: 1,
                reset: 1,
                dropped: 1,
            }
        );
        assert_eq!(candidate.instance_addresses()[0], candidate_addresses[0]);
        assert_eq!(candidate.instance_addresses()[1], source_addresses[0]);
        assert_eq!(transfer.retired_len(), 2);
        assert_eq!(transfer.retired.capacity(), retired_capacity);

        let mut tail = [0.0; 32];
        candidate.process_buffer(&mut tail);
        assert!(
            tail.iter().any(|sample| sample.abs() > 1.0e-6),
            "the preserved delay state must still emit its tail"
        );

        let mut fresh = EffectChain::from_slots(1_000.0, &candidate_slots);
        let mut silence = [0.0; 32];
        fresh.process_buffer(&mut silence);
        assert!(silence.iter().all(|sample| sample.abs() <= 1.0e-9));
    }

    #[test]
    fn duplicate_effect_identity_is_matched_by_occurrence() {
        let mut first = EffectSlot::new(EffectKind::Saturator(SaturatorParams::default()));
        first.name = "color".into();
        let mut second = first.clone();
        if let EffectKind::Saturator(params) = &mut second.kind {
            params.drive_db = 9.0;
        }
        let source_slots = vec![first.clone(), second.clone()];
        let candidate_slots = vec![first, second];
        let mut source = EffectChain::from_slots(48_000.0, &source_slots);
        let source_addresses = source.instance_addresses();
        let mut candidate = EffectChain::from_slots(48_000.0, &candidate_slots);
        let mut transfer = EffectChainTransferPlan::prepare(&source_slots, &candidate_slots);
        let report = transfer.apply(&mut source, &mut candidate);
        assert_eq!(report.preserved, 2);
        assert_eq!(candidate.instance_addresses(), source_addresses);
    }

    #[test]
    fn external_processors_stay_outside_authored_slot_transfer() {
        let slot = EffectSlot::new(EffectKind::Saturator(SaturatorParams::default()));
        let slots = vec![slot];
        let mut source = EffectChain::from_slots(48_000.0, &slots);
        source.push_processor("source processor", |left, _| *left += 0.25);
        let source_addresses = source.instance_addresses();

        let mut candidate = EffectChain::from_slots(48_000.0, &slots);
        candidate.push_processor("candidate processor", |left, _| *left += 0.5);
        let candidate_addresses = candidate.instance_addresses();

        let mut transfer = EffectChainTransferPlan::prepare(&slots, &slots);
        let retired_capacity = transfer.retired.capacity();
        let report = transfer.apply(&mut source, &mut candidate);

        assert_eq!(report.preserved, 1, "only the authored node is witnessed");
        assert_eq!(source.instance_addresses(), vec![source_addresses[1]]);
        assert_eq!(
            candidate.instance_addresses(),
            vec![source_addresses[0], candidate_addresses[1]]
        );
        assert_eq!(transfer.retired_len(), 1);
        assert_eq!(transfer.retired.capacity(), retired_capacity);
        let mut source_frame = [0.0; 2];
        source.process_buffer(&mut source_frame);
        assert_eq!(source_frame.map(f32::to_bits), [0.25_f32.to_bits(), 0]);
        let mut candidate_frame = [0.0; 2];
        candidate.process_buffer(&mut candidate_frame);
        assert_eq!(candidate_frame.map(f32::to_bits), [0.5_f32.to_bits(), 0]);
    }

    #[test]
    fn slot_serializes_round_trip() {
        let slot = EffectSlot::new(EffectKind::Limiter(LimiterParams::default()));
        let json = serde_json::to_string(&slot).unwrap();
        let back: EffectSlot = serde_json::from_str(&json).unwrap();
        assert_eq!(slot, back);
    }

    #[test]
    fn effect_kind_from_dsl_applies_kwargs_and_aliases() {
        // `decay` aliases the reverb decay field; the converter must
        // resolve it and carry the value into the typed params.
        let kind = effect_kind_from_dsl("reverb", &[("decay", 3.5), ("mix", 0.8)]).unwrap();
        match kind {
            EffectKind::Reverb(p) => {
                assert!((p.decay_s - 3.5).abs() < 1e-6);
                assert!((p.mix - 0.8).abs() < 1e-6);
            }
            other => panic!("expected reverb, got {other:?}"),
        }
    }

    #[test]
    fn effect_kind_from_dsl_saturator_preserves_non_automatable_fields() {
        // `curve` and `oversample` are not automatable kwargs; the
        // converter must fall back to the saturator defaults for them
        // while honouring the drive kwarg.
        let kind = effect_kind_from_dsl("saturator", &[("drive", 18.0)]).unwrap();
        match kind {
            EffectKind::Saturator(p) => {
                assert!((p.drive_db - 18.0).abs() < 1e-6);
                assert_eq!(p.curve, SaturatorParams::default().curve);
                assert_eq!(p.oversample, SaturatorParams::default().oversample);
            }
            other => panic!("expected saturator, got {other:?}"),
        }
    }

    #[test]
    fn effect_kind_from_dsl_rejects_send_only_and_unknown_kinds() {
        // `bit_crush` is a valid send-return effect but has no typed
        // insert `EffectKind`, so the insert path rejects it.
        assert!(matches!(
            effect_kind_from_dsl("bit_crush", &[]),
            Err(EffectBuildError::UnknownKind(_))
        ));
        assert!(matches!(
            effect_kind_from_dsl("nonsense", &[]),
            Err(EffectBuildError::UnknownKind(_))
        ));
    }

    #[test]
    fn effect_kind_from_dsl_rejects_unknown_param() {
        match effect_kind_from_dsl("reverb", &[("wobble", 1.0)]) {
            Err(EffectBuildError::UnknownParam { kind, param }) => {
                assert_eq!(kind, "reverb");
                assert_eq!(param, "wobble");
            }
            other => panic!("expected UnknownParam, got {other:?}"),
        }
    }
}
