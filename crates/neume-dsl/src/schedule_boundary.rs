//! Control-side boundary between typed structure and ordinary scheduling.
//!
//! The scheduler deliberately knows nothing about chord names, transformational
//! systems, tradition packages, voicing rules, or instruments. A caller first
//! elaborates the source against a frozen package registry, then an injected
//! [`StructuralRealizationBoundary`] realizes that typed core and returns
//! validated [`MaterializationPlan`] values. Only their generic MIDI patterns
//! enter the ordinary pattern evaluator. The immutable plans remain attached to
//! the resulting schedule so playback, export, rendering, and highlighting can
//! share the same provenance-complete decision.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use neume_core::{MidiEvent, Pattern, Ticks};
use neume_package::PackageValue;
use neume_realize::MaterializationPlan;

use crate::elaborate::{DslType, ExpandedProgram};
use crate::schedule::ScheduleError;

/// One named, validated structural materialization returned by a realizer.
///
/// A sequence, rather than a map, is intentional: the scheduling boundary can
/// diagnose duplicate binding names instead of silently overwriting one plan.
#[derive(Clone, Debug)]
pub struct NamedMaterialization {
    binding: String,
    segments: Vec<NamedMaterializationSegment>,
}

/// One validated plan placed at a binding-relative tick offset.
#[derive(Clone, Debug)]
pub struct NamedMaterializationSegment {
    offset_ticks: Ticks,
    plan: MaterializationPlan<MidiEvent>,
}

impl NamedMaterializationSegment {
    /// Place an immutable plan at a non-negative binding-relative offset.
    pub fn new(
        offset_ticks: Ticks,
        plan: MaterializationPlan<MidiEvent>,
    ) -> Result<Self, MaterializationSequenceError> {
        if offset_ticks < 0 {
            return Err(MaterializationSequenceError::NegativeOffset { offset_ticks });
        }
        Ok(Self { offset_ticks, plan })
    }

    /// Return the binding-relative tick offset.
    #[must_use]
    pub const fn offset_ticks(&self) -> Ticks {
        self.offset_ticks
    }

    /// Return the validated immutable plan.
    #[must_use]
    pub const fn plan(&self) -> &MaterializationPlan<MidiEvent> {
        &self.plan
    }
}

impl NamedMaterialization {
    /// Pair a source binding with its validated immutable plan.
    #[must_use]
    pub fn new(binding: impl Into<String>, plan: MaterializationPlan<MidiEvent>) -> Self {
        Self {
            binding: binding.into(),
            segments: vec![NamedMaterializationSegment {
                offset_ticks: 0,
                plan,
            }],
        }
    }

    /// Pair one source binding with an ordered progression of validated plans.
    ///
    /// Plans may share an offset for parallel materialization. The pair of
    /// offset and plan identity must be unique; construction sorts both keys so
    /// equivalent input orders produce one canonical schedule.
    pub fn sequence(
        binding: impl Into<String>,
        segments: impl Into<Vec<NamedMaterializationSegment>>,
    ) -> Result<Self, MaterializationSequenceError> {
        let mut segments = segments.into();
        if segments.is_empty() {
            return Err(MaterializationSequenceError::Empty);
        }
        segments.sort_by_key(|segment| (segment.offset_ticks, segment.plan.id()));
        if segments.windows(2).any(|pair| {
            pair[0].offset_ticks == pair[1].offset_ticks && pair[0].plan.id() == pair[1].plan.id()
        }) {
            return Err(MaterializationSequenceError::DuplicateSegment);
        }
        Ok(Self {
            binding: binding.into(),
            segments,
        })
    }

    /// Return the source binding this plan realizes.
    #[must_use]
    pub fn binding(&self) -> &str {
        &self.binding
    }

    /// Return the canonical timed plans.
    #[must_use]
    pub fn segments(&self) -> &[NamedMaterializationSegment] {
        &self.segments
    }
}

/// Invalid timed materialization progression.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MaterializationSequenceError {
    /// No plan was supplied.
    #[error("a materialization sequence must contain at least one plan")]
    Empty,
    /// A plan was placed before its binding origin.
    #[error("materialization offset {offset_ticks} is negative")]
    NegativeOffset {
        /// Invalid relative offset.
        offset_ticks: Ticks,
    },
    /// The same plan was repeated at the same offset.
    #[error("a materialization sequence contains a duplicate offset/plan pair")]
    DuplicateSegment,
}

/// Injected, package-independent realization stage for typed DSL structure.
///
/// Implementations may use any registered theory, transform, candidate,
/// constraint, policy, realizer, and materializer. They receive the entire
/// elaborated program so global realization is possible; the central scheduler
/// never switches on package or operation names.
pub trait StructuralRealizationBoundary {
    /// Realize and materialize the definitions needed by scheduling.
    ///
    /// # Errors
    ///
    /// Return a domain-aware diagnostic when realization or materialization
    /// fails. The scheduler preserves it in [`ScheduleError`].
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>>;
}

impl<F> StructuralRealizationBoundary for F
where
    F: Fn(&ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>>,
{
    fn realize(&self, program: &ExpandedProgram) -> Result<Vec<NamedMaterialization>, Box<str>> {
        self(program)
    }
}

/// One immutable validated plan retained by a materialized schedule.
#[derive(Clone, Debug)]
pub struct ScheduledMaterialization {
    segments: Vec<ScheduledMaterializationSegment>,
    pattern: Pattern<MidiEvent>,
}

/// One shared immutable plan and its binding-relative placement.
#[derive(Clone, Debug)]
pub struct ScheduledMaterializationSegment {
    offset_ticks: Ticks,
    plan: Arc<MaterializationPlan<MidiEvent>>,
}

impl ScheduledMaterialization {
    fn new(segments: Vec<NamedMaterializationSegment>) -> Self {
        let mut pattern = Pattern::empty("materialized-structure");
        let segments = segments
            .into_iter()
            .map(|segment| {
                pattern = pattern.merge(&segment.plan.pattern().shift(segment.offset_ticks));
                ScheduledMaterializationSegment {
                    offset_ticks: segment.offset_ticks,
                    plan: Arc::new(segment.plan),
                }
            })
            .collect();
        Self { segments, pattern }
    }

    /// Return the merged generic pattern consumed by ordinary scheduling.
    #[must_use]
    pub const fn pattern(&self) -> &Pattern<MidiEvent> {
        &self.pattern
    }

    /// Return every immutable plan with its binding-relative placement.
    #[must_use]
    pub fn segments(&self) -> &[ScheduledMaterializationSegment] {
        &self.segments
    }
}

impl ScheduledMaterializationSegment {
    /// Return the binding-relative tick offset.
    #[must_use]
    pub const fn offset_ticks(&self) -> Ticks {
        self.offset_ticks
    }

    /// Return the shared validated plan.
    #[must_use]
    pub fn plan(&self) -> &MaterializationPlan<MidiEvent> {
        self.plan.as_ref()
    }

    /// Clone the shared plan handle without duplicating its event/provenance data.
    #[must_use]
    pub fn shared_plan(&self) -> Arc<MaterializationPlan<MidiEvent>> {
        Arc::clone(&self.plan)
    }
}

impl PartialEq for ScheduledMaterializationSegment {
    fn eq(&self, other: &Self) -> bool {
        self.offset_ticks == other.offset_ticks && self.plan.id() == other.plan.id()
    }
}

impl Eq for ScheduledMaterializationSegment {}

impl PartialEq for ScheduledMaterialization {
    fn eq(&self, other: &Self) -> bool {
        self.segments == other.segments
    }
}

impl Eq for ScheduledMaterialization {}

impl From<NamedMaterialization> for ScheduledMaterialization {
    fn from(materialization: NamedMaterialization) -> Self {
        Self::new(materialization.segments)
    }
}

impl NamedMaterialization {
    fn into_parts(self) -> (String, ScheduledMaterialization) {
        let binding = self.binding.clone();
        (binding, self.into())
    }
}

/// Validated materializations ready for the ordinary pattern scheduler.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PreparedMaterializations {
    bindings: BTreeMap<String, ScheduledMaterialization>,
    selectors: Option<BTreeMap<String, (DslType, PackageValue)>>,
    score_terms: BTreeMap<String, Arc<crate::Expr>>,
    pub(crate) midi_cc_maps: BTreeMap<String, [u8; 128]>,
    pub(crate) midi_cc_transitions: BTreeMap<String, Arc<[u8]>>,
    pub(crate) performance_macros: BTreeMap<String, Arc<crate::PerformanceMacroTable>>,
}

impl PreparedMaterializations {
    pub(crate) fn empty() -> Self {
        Self::default()
    }

    pub(crate) fn prepare(
        expanded: &ExpandedProgram,
        materializations: Vec<NamedMaterialization>,
        providers: &crate::RuntimeProviders,
    ) -> Result<Self, ScheduleError> {
        let definitions = expanded
            .definitions
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<BTreeSet<_>>();
        let required = expanded
            .definitions
            .iter()
            .filter_map(|(name, expression)| {
                matches!(expression.ty, DslType::RealizationRequest { .. }).then_some(name.as_str())
            })
            .collect::<BTreeSet<_>>();

        let mut bindings = BTreeMap::new();
        for materialization in materializations {
            let (binding, scheduled) = materialization.into_parts();
            if !definitions.contains(binding.as_str()) {
                return Err(ScheduleError::UnknownMaterializedBinding { binding });
            }
            if bindings.insert(binding.clone(), scheduled).is_some() {
                return Err(ScheduleError::DuplicateMaterializedBinding { binding });
            }
        }
        if let Some(binding) = required
            .into_iter()
            .find(|binding| !bindings.contains_key(*binding))
        {
            return Err(ScheduleError::MissingMaterialization {
                binding: binding.to_owned(),
            });
        }
        let mut selectors = BTreeMap::new();
        for (name, expression) in &expanded.definitions {
            if !name.starts_with('$')
                && let Some(value) = &expression.value
            {
                collect_selectors(&mut selectors, name, &expression.ty, value);
            }
        }
        let score_terms = crate::elaborate::prepare_score_terms(expanded, providers)
            .map_err(|diagnostic| crate::schedule::elaboration_failure(vec![diagnostic]))?
            .into_iter()
            .map(|(name, term)| (name, term.expr))
            .collect();
        Ok(Self {
            bindings,
            selectors: Some(selectors),
            score_terms,
            midi_cc_maps: crate::elaborate::midi_cc_maps(expanded)
                .map_err(|diagnostic| crate::schedule::elaboration_failure(vec![diagnostic]))?,
            midi_cc_transitions: crate::elaborate::midi_cc_transitions(expanded)
                .map_err(|diagnostic| crate::schedule::elaboration_failure(vec![diagnostic]))?,
            performance_macros: crate::elaborate::prepared_macros(expanded),
        })
    }

    pub(crate) fn bindings(&self) -> &BTreeMap<String, ScheduledMaterialization> {
        &self.bindings
    }

    pub(crate) fn has_elaboration(&self) -> bool {
        self.selectors.is_some()
    }

    pub(crate) fn selector_env(&self) -> crate::eval::Env {
        use crate::eval::Value;
        let inline = self
            .score_terms
            .keys()
            .any(|name| name.starts_with("$score."))
            .then_some(("$score".to_owned(), Value::Bool(true)));
        crate::eval::Env::empty().bind_many(
            self.selectors
                .iter()
                .flatten()
                .filter_map(|(name, (ty, value))| {
                    selector_value(ty, value).map(|value| (name.clone(), value))
                })
                .chain(inline)
                .chain(
                    self.score_terms
                        .iter()
                        .map(|(name, term)| (name.clone(), Value::PreparedScore(Arc::clone(term)))),
                ),
        )
    }
}

fn collect_selectors(
    out: &mut BTreeMap<String, (DslType, PackageValue)>,
    name: &str,
    ty: &DslType,
    value: &PackageValue,
) {
    match (ty, value) {
        (DslType::Record(types), PackageValue::Record(values)) => {
            out.insert(name.to_owned(), (ty.clone(), value.clone()));
            for (label, value) in values {
                if let Some(ty) = types.get(label.as_str()) {
                    collect_selectors(out, &format!("{name}.{label}"), ty, value);
                }
            }
        }
        (
            DslType::Integer
            | DslType::Bool
            | DslType::Text
            | DslType::Symbol
            | DslType::Variant { .. }
            | DslType::Tuple(_),
            _,
        ) => {
            out.insert(name.to_owned(), (ty.clone(), value.clone()));
        }
        _ => {}
    }
}

fn selector_value(ty: &DslType, data: &PackageValue) -> Option<crate::eval::Value> {
    use crate::eval::Value;
    Some(match (ty, data) {
        (DslType::Integer, PackageValue::Integer(value)) => Value::Number(*value as f64),
        (DslType::Bool, PackageValue::Bool(value)) => Value::Bool(*value),
        (DslType::Text, PackageValue::Text(value)) => Value::Str(value.clone()),
        (DslType::Symbol, PackageValue::Text(value)) => Value::Symbol(value.clone()),
        (DslType::Record(types), PackageValue::Record(fields)) => Value::Record {
            name: Vec::new(),
            fields: fields
                .iter()
                .map(|(label, value)| {
                    Some((
                        label.as_str().to_owned(),
                        selector_value(types.get(label.as_str())?, value)?,
                    ))
                })
                .collect::<Option<_>>()?,
        },
        (DslType::Tuple(types), PackageValue::List(items)) if types.len() == items.len() => {
            Value::Tuple(
                types
                    .iter()
                    .zip(items)
                    .map(|(ty, item)| selector_value(ty, item))
                    .collect::<Option<_>>()?,
            )
        }
        (DslType::Variant { alternatives, .. }, PackageValue::Variant { tag, value }) => {
            let ty = alternatives.get(tag.as_str())?;
            let payload = if *ty == DslType::Unit {
                None
            } else {
                Some(Box::new(selector_value(ty, value)?))
            };
            Value::Variant {
                label: tag.as_str().to_owned(),
                payload,
            }
        }
        _ => return None,
    })
}
